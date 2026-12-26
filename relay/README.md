# Koushin watch party relay

A tiny message relay that lets Koushin users watch together without port forwarding. The host's Koushin sends what it's playing to the relay, and the relay forwards it to everyone in the same room. It runs on Cloudflare Workers + Durable Objects, on the **free plan**.

## Deploy (one time, about 10 minutes)

1. **Install [Node.js](https://nodejs.org/)** (the LTS version).
2. **Create a free [Cloudflare account](https://dash.cloudflare.com/sign-up).** No credit card needed. Open **Workers & Pages** once in the dashboard and pick your `workers.dev` subdomain when asked (for example `hyuzi`).
3. **Deploy the relay.** In this `relay` folder, run:

   ```bash
   npm install
   npx wrangler login
   npx wrangler deploy
   ```

   `wrangler login` opens your browser to sign in. `deploy` prints the relay's address, something like:

   ```
   https://koushin-relay.hyuzi.workers.dev
   ```

4. **Check it:** open that address in a browser. It should say *Koushin watch party relay is running.*
5. **Point Koushin at it:** in `internal/config/config.go`, set `defaultRelayURL` to that address, then rebuild Koushin.

To update the relay later, run `npx wrangler deploy` again from this folder. Rooms in progress keep working.

## How it works

- `POST /api/rooms` creates a room and returns its code (like `TKDE-4829`) and a secret host token.
- `GET /api/rooms/<code>/ws?role=host|viewer` is the WebSocket for a room. Only the holder of the host token can send updates.
- Anyone in a room may send `{"t":"me","d":{"id":<AniList user ID>,"name":"<AniList name>"}}` if they chose to share their AniList account. The relay keeps it only on that open connection (never in storage) and sends everyone the current list as `{"t":"people","d":[…]}`.
- `GET /join/<code>` is the invite page. It opens `koushin://join/<code>`, which Koushin registers on Windows.

Each room is one Durable Object. Rooms hibernate when idle, so they cost nothing while waiting.

## Limits and safety

- Up to **100 people** per room (`MAX_PEOPLE` in `src/index.ts`).
- A room ends **10 minutes after the host disconnects**, unless they come back (`HOST_AWAY_TTL_MS`).
- Per-IP rate limits: 10 new rooms and 60 connections a minute (`wrangler.jsonc`).
- Room codes use 31 unambiguous characters (no 0/O or 1/I/L), so there are about 850 billion possible codes.

On the free plan, Durable Objects include 100,000 requests a day. If that is ever used up, watch parties stop working until the daily reset (00:00 UTC). There is never a bill.

## Useful commands

```bash
npx wrangler dev      # run locally at http://127.0.0.1:8787 (set KOUSHIN_RELAY_URL to test Koushin against it)
npx wrangler tail     # live logs from the deployed relay
```
