// Koushin watch party relay.
//
// A tiny message relay for Koushin's watch parties. The host's Koushin sends
// what it is playing; the relay forwards it to everyone in the same room.
// Everyone connects *out* to this relay, so nobody needs port forwarding.
//
// Each room is one Durable Object, named after its room code. Rooms use the
// WebSocket Hibernation API, so an idle room costs nothing.

import { DurableObject } from "cloudflare:workers";
import { BLOB } from "./blob";

export interface Env {
  ROOMS: DurableObjectNamespace<Room>;
  // Optional per-IP rate limiters (see wrangler.jsonc). If a binding is
  // missing, that limit is simply skipped.
  CREATE_LIMITER?: RateLimit;
  CONNECT_LIMITER?: RateLimit;
  DOWNLOAD_URL?: string;
}

/** Most people (host included) allowed in one room. */
const MAX_PEOPLE = 100;
/** How long a room survives without its host, so they can reconnect after a blip. */
const HOST_AWAY_TTL_MS = 10 * 60 * 1000;
/** Largest message the relay accepts from a host. */
const MAX_MESSAGE_BYTES = 4096;

// Room codes look like "TIDE-4821" but use letters and digits that can't be
// confused with each other (no 0/O, 1/I/L).
const CODE_ALPHABET = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const CODE_RE = /^[A-HJKMNP-Z2-9]{4}-[A-HJKMNP-Z2-9]{4}$/;

// ---------------------------------------------------------------------------
// Worker: routes HTTP requests and hands WebSockets to the room.
// ---------------------------------------------------------------------------

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    const ip = request.headers.get("CF-Connecting-IP") ?? "unknown";

    if (url.pathname === "/") {
      return text("Koushin watch party relay is running.\n");
    }

    // POST /api/rooms -> { code, hostToken }
    if (url.pathname === "/api/rooms" && request.method === "POST") {
      if (!(await allowed(env.CREATE_LIMITER, ip))) {
        return json({ error: "Too many rooms created. Try again in a minute." }, 429);
      }
      return createRoom(env);
    }

    // GET /api/rooms/:code/ws?role=host|viewer  (WebSocket upgrade)
    const ws = url.pathname.match(/^\/api\/rooms\/([^/]+)\/ws$/);
    if (ws) {
      const code = normalizeCode(ws[1]);
      if (!code) return json({ error: "Invalid room code." }, 400);
      if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") {
        return json({ error: "Expected a WebSocket upgrade." }, 426);
      }
      if (!(await allowed(env.CONNECT_LIMITER, ip))) {
        return json({ error: "Too many connection attempts. Try again in a minute." }, 429);
      }
      return env.ROOMS.get(env.ROOMS.idFromName(code)).fetch(request);
    }

    // GET /join/:code -> invite page that opens Koushin
    const join = url.pathname.match(/^\/join\/([^/]+)\/?$/);
    if (join) {
      const code = normalizeCode(join[1]);
      if (!code) return html(invitePage(null, env), 404);
      return html(invitePage(code, env));
    }

    return json({ error: "Not found." }, 404);
  },
} satisfies ExportedHandler<Env>;

async function createRoom(env: Env): Promise<Response> {
  const hostToken = randomToken();
  const hash = await sha256(hostToken);
  // A clash is astronomically unlikely, but retry just in case.
  for (let i = 0; i < 5; i++) {
    const code = randomCode();
    const room = env.ROOMS.get(env.ROOMS.idFromName(code));
    if (await room.init(hash)) {
      return json({ code, hostToken }, 201);
    }
  }
  return json({ error: "Could not create a room. Try again." }, 503);
}

// ---------------------------------------------------------------------------
// Room: one Durable Object per room code.
// ---------------------------------------------------------------------------

type Role = "host" | "viewer";

/** The AniList account a participant chose to share (for their statistics). */
type Person = { id: number; name: string };

/** Accepts only a plausible AniList user ID and name. */
function cleanPerson(d: unknown): Person | null {
  if (!d || typeof d !== "object") return null;
  const { id, name } = d as { id?: unknown; name?: unknown };
  if (typeof id !== "number" || !Number.isInteger(id) || id <= 0 || id > 2 ** 31) return null;
  if (typeof name !== "string") return null;
  const clean = name.replace(/[^\p{L}\p{N}_.-]/gu, "").slice(0, 40);
  return clean ? { id, name: clean } : null;
}

export class Room extends DurableObject<Env> {
  constructor(ctx: DurableObjectState, env: Env) {
    super(ctx, env);
    // Keep-alive pings are answered without waking the room up.
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
  }

  /** Claims this room for a new host. Returns false if the code is taken. */
  async init(hostTokenHash: string): Promise<boolean> {
    if (await this.ctx.storage.get("host")) return false;
    await this.ctx.storage.put({ host: hostTokenHash, created: Date.now() });
    // If the host never connects, the room is cleaned up after the usual delay.
    await this.ctx.storage.setAlarm(Date.now() + HOST_AWAY_TTL_MS);
    return true;
  }

  async fetch(request: Request): Promise<Response> {
    const hostHash = await this.ctx.storage.get<string>("host");
    if (!hostHash) {
      return json({ error: "This watch party doesn't exist or has ended." }, 404);
    }

    const role = new URL(request.url).searchParams.get("role");
    if (role !== "host" && role !== "viewer") {
      return json({ error: "Unknown role." }, 400);
    }

    const open = this.ctx.getWebSockets();
    if (role === "host") {
      const token = (request.headers.get("Authorization") ?? "").replace(/^Bearer\s+/i, "");
      if (!token || (await sha256(token)) !== hostHash) {
        return json({ error: "Not the host of this room." }, 403);
      }
    } else if (open.length >= MAX_PEOPLE) {
      return json({ error: "This watch party is full." }, 403);
    }

    const pair = new WebSocketPair();
    const [client, server] = [pair[0], pair[1]];
    this.ctx.acceptWebSocket(server, [role]);

    if (role === "host") {
      // Only one host connection at a time; a reconnect replaces the old one.
      for (const old of this.ctx.getWebSockets("host")) {
        if (old !== server) old.close(4000, "Replaced by a newer host connection");
      }
      server.send(msg({ t: "hello", role, viewers: this.viewers().length }));
      this.broadcastViewers({ t: "host", online: true });
    } else {
      const state = await this.ctx.storage.get("state");
      const hostOnline = this.ctx.getWebSockets("host").length > 0;
      server.send(msg({ t: "hello", role, hostOnline, state: hostOnline ? state ?? null : null }));
    }
    this.sendCount();
    server.send(msg({ t: "people", d: this.people() }));

    return new Response(null, { status: 101, webSocket: client });
  }

  async webSocketMessage(ws: WebSocket, message: string | ArrayBuffer): Promise<void> {
    if (typeof message !== "string" || message.length > MAX_MESSAGE_BYTES) return;

    let m: { t?: string; d?: unknown };
    try {
      m = JSON.parse(message);
    } catch {
      return;
    }

    // Anyone may say which AniList account they are (if they chose to share
    // it). It's kept only on the open connection, never stored, and shared
    // with the people in the room.
    if (m.t === "me") {
      const p = cleanPerson(m.d);
      const old = ws.deserializeAttachment() as Person | null;
      if (p && (!old || old.id !== p.id || old.name !== p.name)) {
        ws.serializeAttachment(p);
        this.broadcastPeople();
      }
      return;
    }

    // Everything else is the host's.
    if (this.roleOf(ws) !== "host") return;

    switch (m.t) {
      case "state":
        await this.ctx.storage.put("state", m.d ?? null);
        this.broadcastViewers({ t: "state", d: m.d ?? null });
        break;
      case "sync":
        this.broadcastViewers({ t: "sync", d: m.d ?? null });
        break;
      case "end":
        await this.endRoom();
        break;
    }
  }

  async webSocketClose(ws: WebSocket, code: number): Promise<void> {
    try {
      ws.close(code === 1005 ? 1000 : code, "Bye");
    } catch {
      // already closed
    }
    await this.afterLeave(ws);
  }

  async webSocketError(ws: WebSocket): Promise<void> {
    await this.afterLeave(ws);
  }

  /** Ends the room if the host has been gone for HOST_AWAY_TTL_MS. */
  async alarm(): Promise<void> {
    if (this.ctx.getWebSockets("host").length === 0) {
      await this.endRoom();
    }
  }

  /** Tells everyone the party is over, disconnects them and forgets the room. */
  private async endRoom(): Promise<void> {
    this.broadcastViewers({ t: "ended" });
    for (const s of this.ctx.getWebSockets()) {
      try {
        s.close(4001, "Watch party ended");
      } catch {
        // already closed
      }
    }
    await this.ctx.storage.deleteAlarm();
    await this.ctx.storage.deleteAll();
  }

  private async afterLeave(ws: WebSocket): Promise<void> {
    if (ws.deserializeAttachment()) this.broadcastPeople(ws);
    if (this.roleOf(ws) === "host") {
      const hostLeft = !this.ctx.getWebSockets("host").some((s) => s !== ws);
      if (hostLeft && (await this.ctx.storage.get("host"))) {
        await this.ctx.storage.setAlarm(Date.now() + HOST_AWAY_TTL_MS);
        this.broadcastViewers({ t: "host", online: false });
      }
      return;
    }
    this.sendCount(ws);
  }

  private roleOf(ws: WebSocket): Role | undefined {
    return this.ctx.getTags(ws)[0] as Role | undefined;
  }

  private viewers(except?: WebSocket): WebSocket[] {
    return this.ctx.getWebSockets("viewer").filter((s) => s !== except);
  }

  private broadcastViewers(data: unknown): void {
    const payload = msg(data);
    for (const s of this.viewers()) {
      try {
        s.send(payload);
      } catch {
        // the socket is closing; webSocketClose will clean up
      }
    }
  }

  /** The AniList accounts shared by the people connected right now. */
  private people(except?: WebSocket): (Person & { host?: boolean })[] {
    const out: (Person & { host?: boolean })[] = [];
    for (const s of this.ctx.getWebSockets()) {
      if (s === except) continue;
      const p = s.deserializeAttachment() as Person | null;
      if (p) out.push(this.roleOf(s) === "host" ? { ...p, host: true } : p);
    }
    return out;
  }

  /** Sends everyone the list of shared AniList accounts. */
  private broadcastPeople(except?: WebSocket): void {
    const payload = msg({ t: "people", d: this.people(except) });
    for (const s of this.ctx.getWebSockets()) {
      if (s === except) continue;
      try {
        s.send(payload);
      } catch {
        // closing
      }
    }
  }

  /** Tells the host how many viewers are connected. */
  private sendCount(except?: WebSocket): void {
    const payload = msg({ t: "count", viewers: this.viewers(except).length });
    for (const h of this.ctx.getWebSockets("host")) {
      if (h === except) continue;
      try {
        h.send(payload);
      } catch {
        // ignore
      }
    }
  }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

function normalizeCode(raw: string): string | null {
  let s = decodeURIComponent(raw).toUpperCase().replace(/[^A-Z0-9]/g, "");
  if (s.length !== 8) return null;
  s = `${s.slice(0, 4)}-${s.slice(4)}`;
  return CODE_RE.test(s) ? s : null;
}

function randomCode(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(8));
  let out = "";
  for (let i = 0; i < 8; i++) {
    // 248 is the largest multiple of 31 below 256; re-roll above it to avoid bias.
    let b = bytes[i];
    while (b >= 248) b = crypto.getRandomValues(new Uint8Array(1))[0];
    out += CODE_ALPHABET[b % CODE_ALPHABET.length];
    if (i === 3) out += "-";
  }
  return out;
}

function randomToken(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(32));
  return btoa(String.fromCharCode(...bytes)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

async function sha256(s: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(s));
  return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, "0")).join("");
}

async function allowed(limiter: RateLimit | undefined, ip: string): Promise<boolean> {
  if (!limiter) return true;
  try {
    const { success } = await limiter.limit({ key: ip });
    return success;
  } catch {
    return true; // never block people because the limiter itself failed
  }
}

function msg(data: unknown): string {
  return JSON.stringify(data);
}

function json(data: unknown, status = 200): Response {
  return new Response(JSON.stringify(data), {
    status,
    headers: { "Content-Type": "application/json", "Cache-Control": "no-store" },
  });
}

function text(body: string): Response {
  return new Response(body, { headers: { "Content-Type": "text/plain; charset=utf-8" } });
}

function html(body: string, status = 200): Response {
  return new Response(body, {
    status,
    headers: { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store" },
  });
}

/** The page an invite link opens. It hands the room code to Koushin. */
function invitePage(code: string | null, env: Env): string {
  const download = env.DOWNLOAD_URL ?? "https://github.com/hyuzipt/Koushin/releases/latest";
  const deepLink = code ? `koushin://join/${code}` : "";
  const body = code
    ? `<h1><span class="chrome">You're invited to a watch party</span></h1>
       <div class="label">Room code</div>
       <div class="code">${code}</div>
       <a class="btn" id="open" href="${deepLink}">Open in Koushin</a>
       <p class="hint">Nothing happened? In Koushin's tray menu choose <b>Watch party → Join a watch party…</b> and enter the code above.</p>
       <p class="hint">Don't have Koushin? <a href="${download}">Download it here</a>.</p>`
    : `<h1><span class="chrome">This invite link isn't valid</span></h1>
       <p class="hint">Ask your friend for a new link, or <a href="${download}">download Koushin</a>.</p>`;
  // Same look as Koushin's own pages (web/pages.css).
  return `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>Koushin watch party${code ? " · " + code : ""}</title>
<meta property="og:title" content="Join my Koushin watch party">
<meta property="og:description" content="${code ? "Room " + code + " · Opens in Koushin" : "Koushin watch party"}">
<style>
  :root { color-scheme: dark; --wide: Bahnschrift, "Arial Narrow", "Segoe UI", system-ui, sans-serif; }
  * { box-sizing: border-box; }
  body { margin:0; min-height:100vh; overflow-x:hidden; display:grid; place-items:center; padding:48px 20px; isolation:isolate; color:#eef2f6;
         background:#07080b radial-gradient(60vw 60vw at 85% 0, #10151c, transparent) no-repeat;
         font:15px/1.5 "Segoe UI Variable Text","Segoe UI",system-ui,-apple-system,sans-serif; }
  main { position:relative; width:100%; max-width:480px; padding:44px 32px; text-align:center; border:1px solid rgba(255,255,255,.13); border-radius:20px;
         background:linear-gradient(160deg,rgba(27,31,38,.95),rgba(10,12,16,.96)); box-shadow:0 24px 64px rgba(0,0,0,.5); }
  main::before { content:""; position:absolute; z-index:-1; top:-170px; right:-160px; width:500px; height:500px; background:url(${BLOB}) center/contain no-repeat; pointer-events:none; }
  .brand, .label { font-family:var(--wide); font-weight:600; font-size:12px; letter-spacing:.24em; text-transform:uppercase; color:#a3adb9; }
  h1 { font:700 clamp(38px,9vw,52px)/1 var(--wide); font-stretch:condensed; letter-spacing:-.015em; text-wrap:balance; margin:14px 0 28px; }
  .chrome { background:linear-gradient(180deg,#fff 0%,#dfe6ee 26%,#8e99a6 45%,#4a5461 51%,#a3aebb 60%,#f3f7fb 80%,#c3ccd6 100%);
            -webkit-background-clip:text; background-clip:text; color:transparent; -webkit-box-decoration-break:clone; box-decoration-break:clone; }
  .code { font:600 34px/1.2 var(--wide); letter-spacing:.14em; text-indent:.14em; padding:14px; margin:10px 0 24px; border:1px solid rgba(255,255,255,.2); border-radius:12px; background:rgba(0,0,0,.4); user-select:all; }
  .btn { display:block; border-radius:99px; padding:13px 28px; background:linear-gradient(180deg,#fff,#e2e8ef 45%,#b9c3ce); color:#0b0e12; text-decoration:none; font-weight:700; font-size:16px; box-shadow:inset 0 1px 0 #fff,0 8px 24px rgba(0,0,0,.4); }
  .btn:hover { filter:brightness(1.06); }
  .hint { color:#a3adb9; font-size:14px; margin:18px 0 0; }
  .hint a { color:#eef2f6; }
  :focus-visible { outline:2px solid #b8f3ff; outline-offset:2px; }
  @media (max-width:960px) { main { padding:36px 20px; } main::before { top:-108px; right:-120px; width:310px; height:310px; } }
  @media (forced-colors:active) { .chrome { background:none; color:CanvasText; } }
</style></head>
<body><main><div class="brand">Koushin</div>${body}</main>
${code ? `<script>setTimeout(function(){ location.href = ${JSON.stringify(deepLink)}; }, 300);</script>` : ""}
</body></html>`;
}
