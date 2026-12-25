/* Koushin Wrapped 2026 · Liquid Chrome.
 *
 * Reads the frozen data model from Koushin (/api/data), loads its images
 * (/api/img/<key>) as same-origin blob URLs, builds the pages that have
 * enough data and starts the player. Nothing here calls AniList or any
 * other site: everything was fetched and frozen by Koushin beforehand.
 *
 * Text from AniList (titles, names) is only ever set with textContent.
 */
(() => {
  "use strict";
  const doc = document;
  const $ = (s, r = doc) => r.querySelector(s);

  // Games can be switched off one by one here.
  const GAMES = { hours: true, month: true, top: true, order: true, rated: true, higherLower: true, chapters: true, voice: true, opening: true };

  // ---------------------------------------------------------------- data
  const tok = (() => {
    const m = /[#&]t=([\w-]+)/.exec(location.hash);
    if (m) { sessionStorage.setItem("kw", m[1]); history.replaceState(null, "", location.pathname + location.search); }
    return sessionStorage.getItem("kw") || "";
  })();
  // Each page load has its own ID, so Koushin knows which page closed.
  const pageID = Math.random().toString(36).slice(2) + Date.now().toString(36);
  const api = (p, o = {}) => fetch(p, { ...o, cache: "no-store", headers: { ...(o.headers || {}), "X-Koushin-Token": tok, "X-Koushin-Page": pageID } });
  const ev = (name) => api("/api/event", { method: "POST", keepalive: true, headers: { "Content-Type": "application/json" }, body: JSON.stringify({ name }) }).catch(() => {});
  // Closing (or leaving) the tab lets Koushin stop the page server right
  // away. sendBeacon is what browsers deliver reliably from a closing page.
  addEventListener("pagehide", () => {
    const body = JSON.stringify({ name: "closed", t: tok, page: pageID });
    if (!(navigator.sendBeacon && navigator.sendBeacon("/api/event", new Blob([body], { type: "text/plain" })))) ev("closed");
  });

  const IMG = {};
  async function loadImg(k) {
    if (!k || k in IMG) return;
    IMG[k] = null;
    try {
      const r = await api("/api/img/" + encodeURIComponent(k));
      if (!r.ok) return;
      const blob = await r.blob();
      const u = URL.createObjectURL(blob);
      const im = new Image();
      im.src = u;
      await im.decode();
      IMG[k] = { u, im, blob };
    } catch (_) { /* a broken image falls back to a drawn cover */ }
  }

  // ------------------------------------------------------------- helpers
  const h = (t, a, ...kids) => {
    const e = doc.createElement(t);
    if (a) for (const [n, v] of Object.entries(a)) {
      if (v == null || v === false) continue;
      if (n === "class") e.className = v;
      else if (n === "style") e.style.cssText = v;
      else if (n.startsWith("on")) e[n] = v;
      else e.setAttribute(n, v === true ? "" : v);
    }
    for (const k of kids.flat(9)) if (k != null && k !== false) e.append(k.nodeType ? k : String(k));
    return e;
  };
  const fmt = (v, dec = 0) => (+v).toLocaleString("en-US", { minimumFractionDigits: dec, maximumFractionDigits: dec });
  const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
  const day = (s) => { const [, m, d] = s.split("-").map(Number); return `${d} ${MONTHS[m - 1].slice(0, 3)}`; };
  const hrs = (v) => v >= 10 ? fmt(Math.round(v)) : fmt(v, 1);
  const plural = (n, one, many) => `${fmt(n)} ${n === 1 ? one : many || one + "s"}`;
  const hour = (x) => String(x).padStart(2, "0") + ":00";
  const count = (v, a = {}) => h("span", { "data-count": v, "data-dec": a.dec, "data-ms": a.ms }, fmt(v, a.dec || 0));
  // Roughly how wide a big number is, in em of its own font.
  const bigW = (s, approx) => Math.max(1.35, [...s].reduce((w, ch) => w + (ch === "," || ch === "." ? 0.22 : 0.45), 0) + (approx ? 0.38 : 0));
  const hash = (s) => { let x = 7; for (const c of s) x = (x * 31 + c.charCodeAt(0)) >>> 0; return x; };
  // A small plain-language note on where a page's numbers come from.
  const foot = (...lines) => { const t = lines.filter(Boolean); return t.length ? h("p", { class: "foot" }, t.join(" ")) : null; };
  const FROM_ANILIST = "Counted from your AniList activity.";
  const FROM_KOUSHIN = "Measured by Koushin on this device.";

  let D, M, MODE = "full";

  // Scores, in the format the user picked on AniList. Data is 0-100.
  const scoreTxt = (it) => it.shown || String(it.score);
  const SF = () => D.scoreFormat || "POINT_100";
  function avgTxt(v) {
    switch (SF()) {
      case "POINT_10_DECIMAL": case "POINT_10": return fmt(v / 10, 1);
      case "POINT_5": return fmt(Math.min(5, (v + 10) / 20), 1) + "★";
      default: return fmt(v);
    }
  }
  // A difference of two 0-100 scores, in the user's units.
  function deltaTxt(d) {
    switch (SF()) {
      case "POINT_10_DECIMAL": case "POINT_10": return { v: fmt(Math.abs(d) / 10, 1), unit: "points" };
      case "POINT_5": return { v: fmt(Math.abs(d) / 20, 1), unit: "stars" };
      case "POINT_3": return null;
      default: return { v: fmt(Math.abs(d), Math.abs(d) < 10 ? 1 : 0), unit: "points" };
    }
  }
  const media = (k) => (M && M[k]) || { title: "Unknown" };
  const shareable = (k) => { const m = media(k); return !m.adult && !m.private; };

  // A drawn cover (when AniList had no image): colours from AniList's cover
  // colour, or from the title.
  function palette(m) {
    let hue = hash(m.title || "") % 360;
    const c = /^#([0-9a-f]{6})$/i.exec(m.color || "");
    if (c) {
      const n = parseInt(c[1], 16), r = (n >> 16) / 255, g = ((n >> 8) & 255) / 255, b = (n & 255) / 255;
      const mx = Math.max(r, g, b), mn = Math.min(r, g, b), d = mx - mn;
      if (d > 0.04) hue = Math.round(60 * (mx === r ? ((g - b) / d) % 6 : mx === g ? (b - r) / d + 2 : (r - g) / d + 4) + 360) % 360;
    }
    return { a: `hsl(${hue} 70% 86%)`, b: `hsl(${(hue + 340) % 360} 62% 62%)`, c: `hsl(${(hue + 30) % 360} 42% 20%)`, x: 30 + (hash(m.title || "x") % 45) + "%", t: m.title || "" };
  }
  function cover(k, title = true) {
    const m = media(k), im = IMG[m.cover];
    const el = h("span", { class: "cv", role: "img", "aria-label": "Cover of " + m.title });
    if (im) { el.classList.add("img"); el.append(h("img", { src: im.u, alt: "" })); return el; }
    const p = palette(m);
    el.style.cssText = `--a:${p.a};--b:${p.b};--c:${p.c};--x:${p.x}`;
    if (title) el.append(h("em", null, m.title));
    return el;
  }
  const framed = (k, cls) => h("span", { class: "fr " + (cls || "") }, cover(k));

  // Roughly how long a page takes to read, in seconds: time to appear, a
  // quarter second per word (less for small print and words repeated down a
  // list), a moment per picture and for a chart. On a game only the answer
  // counts: its timer starts there.
  function readTime(root, base) {
    let s = base;
    const seen = new Set();
    const it = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    while (it.nextNode()) {
      const el = it.currentNode.parentElement;
      if (el.closest(".cv,.mchart,.clockwrap,.cal,.snd")) continue;
      for (const w of it.currentNode.data.toLowerCase().split(/\s+/)) {
        if (!/[\p{L}\p{N}]/u.test(w)) continue;
        s += seen.has(w) ? 0.1 : el.closest(".foot") ? 0.125 : 0.25;
        seen.add(w);
      }
    }
    return s + Math.min(6, root.querySelectorAll(".cv,.photo,.av").length * 0.4) + root.querySelectorAll(".mchart,.clockwrap,.cal").length * 2.5;
  }

  // A page: two columns (the second may be empty). d is its shortest time on
  // screen in seconds; pages with more to read get more, up to 14.
  function pg(cls, d, name, blob, left, right, extra = {}) {
    let i = 0;
    const rv = (list) => (list || []).filter(Boolean).map((el) => { el.classList.add("rv"); el.style.setProperty("--i", i++); return el; });
    const L = rv(left), R = rv(right);
    const cols = h("div", { class: "cols" + (R.length ? "" : " single") }, h("div", null, L), R.length ? h("div", null, R) : null);
    const t = extra["data-game"] ? readTime(cols.querySelector(".reveal"), 3) : readTime(cols, 2);
    d = Math.round(Math.max(d * 0.85, Math.min(14, t * 0.8)) * 2) / 2;
    return h("section", { class: "pg " + cls, "data-d": d, "data-name": name, "data-blob": blob, ...extra }, cols);
  }

  // ---------------------------------------------------------------- games
  const Y = () => String(D.year);
  const resets = [];
  const GAME_EYEBROW = "Quick game · play to continue";

  // A game whose answer is one of several buttons.
  function choiceGame(name, blob, question, buttons, isRight, reveal, layout = "opts") {
    const page = pg("p-game", 6, name, blob, [
      h("p", { class: "eyebrow" }, GAME_EYEBROW),
      h("h2", { class: "lead ask" }, question),
      reveal,
    ], [h("div", { class: layout, style: layout === "opts" ? `grid-template-columns:repeat(${buttons.length},1fr)` : null }, buttons)], { "data-game": 1 });
    buttons.forEach((b) => {
      b.onclick = () => {
        if (page.dataset.done) return;
        buttons.forEach((x) => { x.disabled = true; x.classList.add(isRight(x) ? "right" : "wrong"); });
        b.classList.add("picked");
        page.dataset.correct = isRight(b) ? 1 : "";
        page.dispatchEvent(new CustomEvent("answer", { detail: isRight(b) }));
        P.answered(page);
      };
    });
    resets.push(() => buttons.forEach((o) => { o.disabled = false; o.classList.remove("right", "wrong", "picked"); }));
    return page;
  }
  const coverButton = (k, ok) => h("button", { class: "opt", type: "button", "data-ok": ok ? 1 : null }, framed(k), media(k).title);
  const verdictText = (right, yes, no) => right ? yes : no;

  // A slider game: guess a number.
  function sliderGame(name, question, g, unit, revealLine) {
    const step = g.max > 2000 ? 50 : g.max > 400 ? 10 : g.max > 100 ? 5 : 1;
    const out = h("output", { class: "wide chrome" }, "0", h("small", null, " " + unit));
    const input = h("input", { type: "range", min: 0, max: g.max, step, value: Math.round(g.max / 2 / step) * step, "aria-label": `Your guess in ${unit}` });
    const show = () => { out.firstChild.textContent = fmt(+input.value); };
    input.oninput = show; show();
    const verdict = h("span", { class: "muted" });
    const lock = h("button", { class: "pill", type: "button" }, "Lock it in");
    const page = pg("p-game", 7, name, ".97 -.02 .16", [
      h("p", { class: "eyebrow" }, GAME_EYEBROW),
      h("h2", { class: "lead ask" }, question),
      h("div", { class: "reveal glass" }, h("b", { class: "chrome" }, (g.estimate ? "≈ " : "") + fmt(g.answer) + " " + unit), verdict, h("br"), h("span", { class: "tiny" }, revealLine)),
    ], [h("div", { class: "slide" }, out, input, lock)], { "data-game": 1 });
    lock.onclick = () => {
      const off = Math.abs(+input.value - g.answer);
      verdict.textContent = off <= Math.max(2, g.answer * 0.05) ? " Spot on." : ` You were off by ${fmt(off)} ${unit}.`;
      P.answered(page);
    };
    resets.push(() => { verdict.textContent = ""; });
    return page;
  }

  function gHours() {
    const g = D.games.guessHours;
    if (!g || !GAMES.hours) return null;
    return sliderGame("Guess your hours", `How many hours of anime did you watch in ${Y()}?`, g, "h",
      g.estimate ? "Estimated from the episodes you logged and their length." : "Measured by Koushin on this device.");
  }

  function gChapters() {
    const g = D.games.guessChapters;
    if (!g || !GAMES.chapters) return null;
    return sliderGame("Guess your chapters", `How many manga chapters did you read in ${Y()}?`, g, "ch", "Counted from your AniList activity.");
  }

  function gMonth() {
    const m = D.months;
    if (!m || !GAMES.month) return null;
    const order = m.values.map((v, i) => i).filter((i) => m.values[i] > 0).sort((a, b) => m.values[b] - m.values[a]);
    if (order.length < 4 || m.values[order[0]] <= m.values[order[1]]) return null;
    const pick = [order[0], order[1], order[Math.floor(order.length / 2)], order[order.length - 1]];
    const opts = [...new Set(pick)].sort((a, b) => a - b);
    if (opts.length < 4) return null;
    const reveal = h("div", { class: "reveal glass" }, h("b", null, MONTHS[m.best]), ` · ${plural(m.values[m.best], "episode")}`);
    const buttons = opts.map((i) => h("button", { class: "mopt glass", type: "button", "data-ok": i === m.best ? 1 : null }, MONTHS[i]));
    return choiceGame("Guess your month", ".97 -.02 .16", "Which month did you watch the most anime?", buttons, (b) => !!b.dataset.ok, reveal, "mopts");
  }

  function gTop() {
    const g = D.games.guessTop, t = D.top;
    if (!g || !t || !GAMES.top) return null;
    const it = t.items[0];
    const reveal = h("div", { class: "reveal glass" }, h("b", null, media(it.media).title), ` · ≈ ${hrs(it.hours)} h`, h("br"), h("span", { class: "muted" }, plural(it.episodes, "episode") + (it.rewatch ? " · a rewatch" : "")));
    return choiceGame("Guess your most watched", ".97 -.02 .16", "Which one did you watch the most?", g.options.map((k) => coverButton(k, k === g.answer)), (b) => !!b.dataset.ok, reveal);
  }

  function gRated() {
    const g = D.games.guessRated, r = D.rated;
    if (!g || !r || !GAMES.rated) return null;
    const it = r.items[0];
    const reveal = h("div", { class: "reveal glass" }, h("b", null, media(it.media).title), ` · you gave it ${scoreTxt(it)}`);
    return choiceGame("Guess your favourite", ".02 .02 .16", "Which one did you score the highest?", g.options.map((k) => coverButton(k, k === g.answer)), (b) => !!b.dataset.ok, reveal);
  }

  function gHigherLower() {
    const t = D.taste;
    if (!t || !t.hotTakes || !t.hotTakes.length || !GAMES.higherLower) return null;
    const x = t.hotTakes[0], higher = x.score > x.average, dt = deltaTxt(x.score - x.average);
    const verdict = h("span", { class: "muted" });
    const reveal = h("div", { class: "reveal glass" }, h("b", { class: "chrome" }, `You gave it ${scoreTxt(x)}`), verdict, h("br"),
      h("span", { class: "tiny" }, dt ? `${dt.v} ${dt.unit} ${higher ? "above" : "below"} AniList's average of ${avgTxt(x.average)}.` : `AniList's average is ${avgTxt(x.average)}.`));
    const buttons = [h("button", { class: "pill", type: "button", "data-ok": higher ? 1 : null }, "▲ Higher"), h("button", { class: "pill", type: "button", "data-ok": higher ? null : 1 }, "▼ Lower")];
    const page = choiceGame("Higher or lower", ".02 .02 .16", [`Did you score `, h("b", null, media(x.media).title), ` higher or lower than AniList's average of ${avgTxt(x.average)}?`], buttons, (b) => !!b.dataset.ok, reveal, "hl");
    page.querySelector(".hl").prepend(framed(x.media, "tilt hlcv"));
    page.addEventListener("answer", (e) => { verdict.textContent = verdictText(e.detail, " · called it.", " · not quite."); });
    resets.push(() => { verdict.textContent = ""; });
    return page;
  }

  // Put these shows in the order you started them: tap them one by one.
  function gOrder() {
    const items = D.games.watchOrder;
    if (!items || items.length < 3 || !GAMES.order) return null;
    const n = items.length, perm = n === 3 ? [2, 0, 1] : [2, 0, 3, 1];
    const verdict = h("b", { class: "chrome" });
    const reveal = h("div", { class: "reveal glass" }, verdict, h("br"),
      h("span", { class: "muted" }, items.map((it, i) => `${i + 1}. ${media(it.media).title} (${day(it.date)})`).join(" · ")));
    let next = 1;
    const buttons = perm.map((i) => {
      const b = h("button", { class: "opt", type: "button", "data-i": i }, h("span", { class: "fr" }, cover(items[i].media), h("i", { class: "badge" })), media(items[i].media).title);
      return b;
    });
    const page = pg("p-game", 7, "Put them in order", ".5 1.06 .2", [
      h("p", { class: "eyebrow" }, GAME_EYEBROW),
      h("h2", { class: "lead ask" }, "Tap these in the order you started watching them."),
      reveal,
    ], [h("div", { class: "opts", style: `grid-template-columns:repeat(${n},1fr)` }, buttons)], { "data-game": 1 });
    buttons.forEach((b) => {
      b.onclick = () => {
        if (page.dataset.done || b.dataset.pos) return;
        b.dataset.pos = next;
        b.querySelector(".badge").textContent = next++;
        if (next <= n) return;
        let right = 0;
        buttons.forEach((x) => { const ok = +x.dataset.pos === +x.dataset.i + 1; right += ok; x.disabled = true; x.classList.add(ok ? "right" : "wrong"); x.querySelector(".badge").textContent = +x.dataset.i + 1; });
        verdict.textContent = right === n ? "Perfect order." : `${right} of ${n} in the right place.`;
        P.answered(page);
      };
    });
    resets.push(() => { next = 1; buttons.forEach((b) => { delete b.dataset.pos; b.disabled = false; b.classList.remove("right", "wrong"); b.querySelector(".badge").textContent = ""; }); });
    return page;
  }

  // ---------------------------------------------------------------- pages
  function pIntro(mode) {
    if (mode === "prologue") {
      return pg("p-intro", 5, "Intro", ".76 .52 .36", [
        h("p", { class: "eyebrow" }, "Koushin Wrapped"),
        h("p", { class: "yr2 wide chrome shine" }, Y()),
        h("p", { class: "lead" }, "is the prologue.", h("br"), h("span", { class: "muted" }, "Koushin only just started counting.")),
      ]);
    }
    return pg("p-intro", 5, "Intro", ".76 .52 .36", [
      h("p", { class: "eyebrow" }, D.user ? `For ${D.user.name}` : "One year of watching"),
      h("p", { class: "yr2 wide chrome shine" }, Y() + ","),
      h("p", { class: "lead" }, "rewound.", h("br"), h("span", { class: "muted" }, "Your year in anime, with Koushin.")),
    ]);
  }

  function pNumbers() {
    const n = D.numbers;
    if (!n || !n.episodes || n.episodes.value < 1) return null;
    const stats = [];
    if (n.anime) stats.push([n.anime.value, "anime"]);
    if (n.chapters && n.chapters.value > 0 && !(D.games.guessChapters && GAMES.chapters)) stats.push([n.chapters.value, "manga chapters"]);
    if (n.manga && n.manga.value > 0 && stats.length < 3) stats.push([n.manga.value, "manga"]);
    const g = D.games.guessHours && GAMES.hours;
    if (!g && n.hours) stats.push([n.hours.value, "hours (estimated)"]);
    return pg("p-hours", 8, "Your year in numbers", ".98 1.04 .2", [
      h("p", { class: "eyebrow" }, `In ${Y()} you logged`),
      h("p", { class: "big wide chrome shine", style: `--w:${bigW(fmt(n.episodes.value), n.episodes.atLeast)}`, "aria-label": `${n.episodes.atLeast ? "at least " : ""}${fmt(n.episodes.value)} episodes` },
        n.episodes.atLeast ? h("span", { class: "approx" }, "≥") : null, count(n.episodes.value, { ms: 2200 })),
      h("p", { class: "unit" }, "episodes"),
    ], [
      h("p", { class: "lead" }, g ? ["How many hours is that? ", h("span", { class: "chrome" }, "Guess next.")] : "That's a lot of episodes."),
      h("div", { class: "stats3" + (stats.length === 2 ? " n2" : "") }, stats.map(([v, l]) => h("div", null, h("b", null, count(v)), h("span", null, l)))),
      foot(FROM_ANILIST),
    ]);
  }

  // Compared with other AniList users (rough steps, see wrapped_rank.go).
  function pRank() {
    const r = D.rank;
    if (!r) return null;
    const byHours = r.hours && (!r.shows || r.hours <= r.shows), top = byHours ? r.hours : r.shows;
    if (!top) return null;
    const rows = [["Anime hours", r.hours], ["Shows", r.shows], ["Manga chapters", r.chapters]].filter((x) => x[1]);
    return pg("p-rank", 8, "Top anime fans", ".98 1.04 .2", [
      h("p", { class: "eyebrow" }, `You in ${Y()}`),
      h("p", { class: "big2 wide chrome shine" }, `TOP ${top}%`),
      h("p", { class: "lead" }, "of anime fans.", h("br"), h("span", { class: "muted" }, `You watched more ${byHours ? "anime" : "shows"} than ${100 - top}% of them.`)),
    ], [
      h("div", { class: "gl" }, rows.map(([name, v]) => h("div", null, h("b", null, name), h("i", null, h("u", { style: `--v:${1 - v / 100}` })), h("span", null, `Top ${v}%`)))),
    ]);
  }

  function pMonths() {
    const m = D.months;
    if (!m) return null;
    const max = Math.max(...m.values, 1), best = m.best;
    return pg("p-months", 8, "Month by month", ".02 1.0 .18", [
      h("p", { class: "eyebrow" }, "Month by month"),
      h("p", { class: "big2 wide chrome shine" }, MONTHS[best].toUpperCase()),
      h("p", { class: "lead" }, `was your biggest month: ${plural(m.values[best], "episode")}.`),
    ], [
      mchart(m.values, best, "Episodes"),
      foot(FROM_ANILIST),
    ]);
  }
  function mchart(values, best, what, small) {
    const max = Math.max(...values, 1);
    return h("div", { class: "mchart" + (small ? " small" : ""), role: "img", "aria-label": `${what} per month: ` + values.map((v, i) => `${MONTHS[i]} ${v}`).join(", ") },
      values.map((v, i) => h("div", { class: i === best ? "best" : "", style: `--v:${v / max};--k:${i}` }, i === best ? h("b", null, fmt(v)) : null, h("i"), h("span", null, MONTHS[i][0]))));
  }

  function topLine(it, est) {
    const bits = [`${est ? "≈ " : ""}${hrs(it.hours)} h`, plural(it.episodes, "episode")];
    if (it.rewatch) bits.push("rewatch");
    return bits.join(" · ");
  }
  function topPage(cls, name, eyebrow, items, est, note) {
    if (!items || !items.length) return null;
    const [first, ...rest] = items;
    return pg(cls, 10, name, ".02 .02 .15", [
      h("p", { class: "eyebrow" }, eyebrow),
      h("div", { class: "hero" }, framed(first.media, "tilt"), h("div", null, h("p", { class: "n wide chrome" }, "01"), h("h3", null, media(first.media).title), h("p", { class: "muted" }, topLine(first, est)))),
    ], [
      rest.length ? h("ol", { class: "list" }, rest.map((it, i) => h("li", null, h("span", { class: "k wide chrome" }, String(i + 2)), cover(it.media, false), h("div", null, h("b", null, media(it.media).title), h("span", null, topLine(it, est)))))) : null,
      foot(...note),
    ]);
  }
  const pMostWatched = () => D.top && topPage("p-top", "Most watched", `What you watched most in ${Y()}`, D.top.items, D.top.estimate,
    [FROM_ANILIST, D.top.estimate ? "Hours are estimated from episode lengths." : ""]);

  // A top list by your own scores (anime or manga).
  function ratedPage(name, eyebrow, r, unit) {
    if (!r || !r.items.length) return null;
    const line = (it) => unit === "ch" ? plural(it.episodes, "chapter") + " this year" : (it.hours ? `${hrs(it.hours)} h · ` : "") + plural(it.episodes, "episode");
    const [first, ...rest] = r.items;
    const anyTie = r.items.some((it) => it.tied);
    const last = r.items[r.items.length - 1];
    return pg("p-rated", 10, name, ".98 .02 .15", [
      h("p", { class: "eyebrow" }, eyebrow),
      h("div", { class: "hero" }, framed(first.media, "tilt"), h("div", null, h("p", { class: "n wide chrome" }, "01"), h("h3", null, media(first.media).title),
        h("p", { class: "muted" }, `You gave it ${scoreTxt(first)}.`, h("br"), line(first)))),
    ], [
      rest.length ? h("ol", { class: "takes" }, rest.map((it, i) => h("li", null, h("span", { class: "k wide chrome" }, String(i + 2)), cover(it.media, false),
        h("div", null, h("b", null, media(it.media).title), h("span", null, line(it))), h("q", { class: "chrome" }, scoreTxt(it))))) : null,
      foot(r.moreAtLast ? `${plural(r.moreAtLast, "more title", "more titles")} you also gave ${scoreTxt(last)}.` : "",
        anyTie ? "Shows with the same score are ordered by what you finished this year, then by how much you watched them." : ""),
    ]);
  }
  const pRated = () => ratedPage("Your top 5", `Your top ${Math.min(5, D.rated ? D.rated.items.length : 0)} of ${Y()}`, D.rated, "eps");

  function pGenres() {
    const g = D.genres;
    if (!g) return null;
    const [top] = g.items;
    const max = Math.max(...g.items.map((x) => x.share));
    return pg("p-genres", 8, "Most-watched genres", ".98 1.02 .2", [
      h("p", { class: "eyebrow" }, "The genre you watched most"),
      h("p", { class: "big2 wide chrome shine" }, top.name.toUpperCase()),
      h("p", { class: "lead" }, `${Math.round(top.share * 100)}% of your hours had some ${top.name} in them.`),
    ], [
      h("div", { class: "gl" }, g.items.map((x) => {
        const d = x.allTime ? Math.round((x.share - x.allTime) * 100) : null;
        return [h("div", null, h("b", null, x.name), h("i", null, h("u", { style: `--v:${x.share / max}` })), h("span", null, Math.round(x.share * 100) + "%")),
          d != null && Math.abs(d) >= 3 ? h("div", null, h("small", null, `${d > 0 ? "+" : "-"}${Math.abs(d)} points compared with all your years on AniList`)) : null];
      })),
      foot("Share of your hours. A show can have several genres, so these add up to more than 100%."),
    ]);
  }

  function pFavGenre() {
    const f = D.favGenre;
    if (!f) return null;
    const most = D.genres && D.genres.items[0].name;
    return pg("p-fav", 8, "Favourite genre", ".02 1.0 .2", [
      h("p", { class: "eyebrow" }, "The genre you loved most"),
      h("p", { class: "big2 wide chrome shine" }, f.name.toUpperCase()),
      h("p", { class: "lead" }, `You gave ${f.name} shows ${avgTxt(f.score)} on average, across ${plural(f.count, "show")}.`,
        most ? h("span", { class: "muted" }, most === f.name ? " It's also the genre you watched most." : ` Even though you watched more ${most}.`) : null),
    ], [
      f.media.length ? h("div", { class: "row" }, f.media.map((k) => framed(k))) : null,
      foot("Based on your AniList scores. Genres you only watched a few of don't count, so one lucky show can't win it."),
    ]);
  }

  function pPeople() {
    const p = D.people;
    if (!p) return null;
    const s = p.studio, v = p.voiceActor;
    const studio = s && [
      h("p", { class: "eyebrow" }, "Your studio"),
      h("p", { class: "name wide chrome" }, s.name),
      h("p", { class: "lead muted" }, `animated ${plural(s.count, "of your shows", "of your shows")}.`),
      h("div", { class: "row" }, s.media.map((k) => framed(k))),
    ];
    let voice = null;
    if (v) {
      const photo = IMG[v.image];
      voice = [
        h("p", { class: "eyebrow" }, "The voice you heard most"),
        h("div", { class: "who" }, photo ? h("span", { class: "photo" }, h("img", { src: photo.u, alt: v.name })) : null,
          h("div", null, h("p", { class: "name wide chrome" }, v.name), h("p", { class: "lead muted" }, `in ${plural(v.shows, "of your shows", "of your shows")}`))),
        h("div", { class: "chars" }, v.characters.map((c) => {
          const im = IMG[c.image];
          return h("div", null, im ? h("img", { class: "av", src: im.u, alt: "" }) : null, h("div", null, h("b", null, c.name), h("span", null, media(c.media).title)));
        })),
      ];
    }
    if (studio && voice) return pg("p-people", 10, "Studio and voice actor", ".5 1.06 .22", studio, voice);
    return pg("p-people", 8, s ? "Your studio" : "Voice actor", ".5 1.06 .22", studio || voice, null);
  }

  function pSeasons() {
    const s = D.seasons;
    if (!s) return null;
    return pg("p-seasons", 8, "Seasons", ".97 .03 .17", s.season ? [
      h("p", { class: "eyebrow" }, "You lived in"),
      h("p", { class: "big2 wide chrome shine" }, `${s.season} ${Y()}`),
      h("p", { class: "lead" }, `${plural(s.count, "show")} from that one season.`),
    ] : [
      h("p", { class: "eyebrow" }, "New or old?"),
      h("p", { class: "big2 wide chrome shine" }, s.seasonal >= s.older ? "BRAND NEW" : "CATCHING UP"),
    ], [
      s.media && s.media.length ? h("div", { class: "row" }, s.media.map((k) => framed(k))) : null,
      h("div", { class: "stats3 n2" }, h("div", null, h("b", null, count(s.seasonal)), h("span", null, `aired in ${Y()}`)), h("div", null, h("b", null, count(s.older)), h("span", null, "from earlier years"))),
    ]);
  }

  function pTaste() {
    const t = D.taste;
    if (!t) return null;
    const d = t.meanDelta, near = Math.abs(d) < 3, dt = deltaTxt(d);
    const label = near ? "Right on the average." : d > 0 ? "Kinder than AniList." : "Tougher than AniList.";
    return pg("p-taste", 9, "Your taste", ".02 .02 .16", [
      h("p", { class: "eyebrow" }, "Your scores vs. everyone's"),
      dt ? h("p", { class: "delta wide chrome shine" }, (!parseFloat(dt.v) ? "" : d > 0 ? "+" : "-") + dt.v) : h("p", { class: "big2 wide chrome shine" }, near ? "SPOT ON" : d > 0 ? "KIND" : "TOUGH"),
      h("p", { class: "lead" }, label, h("br"), h("span", { class: "muted" }, dt && !parseFloat(dt.v) ? `Exactly the AniList average, across ${plural(t.scored, "scored show")}.` : dt ? `${dt.unit[0].toUpperCase() + dt.unit.slice(1)} ${d >= 0 ? "above" : "below"} the AniList average, across ${plural(t.scored, "scored show")}.` : `Compared with the AniList average, across ${plural(t.scored, "scored show")}.`)),
    ], t.hotTakes && t.hotTakes.length ? [
      h("p", { class: "eyebrow" }, "Hot takes"),
      h("ol", { class: "takes" }, t.hotTakes.map((x) => h("li", null, cover(x.media, false), h("div", null, h("b", null, media(x.media).title), h("span", null, `AniList average ${avgTxt(x.average)}`)), h("q", { class: "chrome" }, scoreTxt(x))))),
    ] : null);
  }

  function pFinished() {
    const f = D.finished;
    if (!f) return null;
    return pg("p-finished", 8, "Finished and dropped", ".98 1.04 .2", [
      h("p", { class: "eyebrow" }, "Seen through to the end"),
      h("p", { class: "big2 wide chrome shine" }, count(f.completed.value)),
      h("p", { class: "lead" }, `${f.completed.value === 1 ? "show" : "shows"} finished in ${Y()}.`),
      f.media && f.media.length ? h("div", { class: "row" }, f.media.map((k) => framed(k))) : null,
    ], [
      h("div", { class: "stats3 n2" },
        h("div", null, h("b", null, (f.dropped.estimate ? "≈" : ""), count(f.dropped.value)), h("span", null, "dropped")),
        h("div", null, h("b", null, count(f.quickDrops)), h("span", null, "within 3 episodes"))),
      h("p", { class: "lead muted" }, f.quickDrops >= 3 ? "The three-episode rule is real." : f.dropped.value === 0 ? "You didn't drop a single show." : "Not everything earns a finish."),
      foot(f.dropped.estimate ? "Some drop dates are estimated." : ""),
    ]);
  }

  // Manga.
  function pManga() {
    const m = D.manga;
    if (!m) return null;
    const stats = [[m.started, "started"], [m.completed, "finished"]];
    return pg("p-manga", 8, "Manga", ".02 1.0 .2", [
      h("p", { class: "eyebrow" }, "Between episodes"),
      h("p", { class: "big2 wide chrome shine" }, count(m.chapters)),
      h("p", { class: "lead" }, `manga chapters, across ${plural(m.titles, "title")}.`,
        m.genre ? h("span", { class: "muted" }, ` Mostly ${m.genre}: ${Math.round(m.genreShare * 100)}% of your chapters.`) : null),
    ], [
      m.months ? h("p", { class: "lead" }, `You read the most in ${MONTHS[m.bestMonth]}.`) : null,
      m.months ? mchart(m.months, m.bestMonth, "Chapters", true) : null,
      h("div", { class: "stats3 n2" }, stats.map(([v, l]) => h("div", null, h("b", null, count(v)), h("span", null, `manga ${l} this year`)))),
      foot(FROM_ANILIST),
    ]);
  }
  function pMangaTop() {
    const m = D.manga;
    if (!m || m.top.length < 2) return null;
    return pg("p-mtop", 9, "What you read most", ".98 1.04 .2", [
      h("p", { class: "eyebrow" }, "What you read most"),
      h("div", { class: "hero" }, framed(m.top[0].media, "tilt"), h("div", null, h("p", { class: "n wide chrome" }, "01"), h("h3", null, media(m.top[0].media).title), h("p", { class: "muted" }, plural(m.top[0].chapters, "chapter")))),
    ], [
      h("ol", { class: "list" }, m.top.slice(1).map((it, i) => h("li", null, h("span", { class: "k wide chrome" }, String(i + 2)), cover(it.media, false), h("div", null, h("b", null, media(it.media).title), h("span", null, plural(it.chapters, "chapter")))))),
      foot(FROM_ANILIST),
    ]);
  }
  const pMangaRated = () => D.manga && ratedPage("Top manga", "Your best-scored manga", D.manga.rated, "ch");

  // Koushin's own data.
  function sittingText(s) { return s ? `${fmt(s.minutes)} min · ${plural(s.episodes, "episode")} on ${day(s.date)}` : null; }
  function trackedDays(k) {
    if (!k.since || !D.window) return 0;
    return Math.max(1, Math.round((Date.parse(D.window.cutoff) - Date.parse(k.since)) / 864e5));
  }

  function pPilot() {
    const k = D.koushin;
    if (!k) return null;
    // The clock and the longest sitting have their own pages when there's enough for them.
    const facts = [[hrs(k.hours), "hours played in Koushin"], [fmt(k.episodes), k.episodes === 1 ? "episode finished" : "episodes finished"]];
    if (!k.when) facts.push([Math.round(k.lateShare * 100) + "%", "after 22:00"]);
    if (k.longestSitting && !k.binges) facts.push([fmt(k.longestSitting.minutes) + "′", "longest sitting"]);
    if (facts.length < 4) facts.push([fmt(k.days), k.days === 1 ? "day with anime" : "days with anime"]);
    if (facts.length < 4) facts.push([fmt(k.shows), k.shows === 1 ? "show" : "shows"]);
    const n = trackedDays(k), partial = k.since && !k.since.endsWith("-01-01");
    return pg("p-pilot", 11, "Koushin's pilot episode", ".98 .02 .15", [
      h("p", { class: "eyebrow" }, "Koushin's pilot episode"),
      h("p", { class: "big2 wide chrome shine" }, k.since ? "SINCE " + day(k.since).toUpperCase() : "THIS YEAR"),
      h("p", { class: "lead" }, "Koushin has been counting on this device.", h("br"), h("span", { class: "muted" }, `The full story arrives in ${D.year + 1}.`)),
      partial ? h("p", { class: "foot" }, `Koushin only started keeping these stats on ${day(k.since)}, so this year has just ${plural(n, "day")} of them. Next year's Wrapped will cover the whole year.`) : null,
    ], [
      h("div", { class: "facts f3" }, facts.map(([v, l]) => h("div", { class: "glass" }, h("b", null, v), h("span", null, l)))),
      foot(FROM_KOUSHIN),
    ]);
  }

  function pKDays() {
    const k = D.koushin;
    const n = trackedDays(k), partial = k.since && !k.since.endsWith("-01-01");
    return pg("p-hours", 8, "Your Koushin days", ".98 1.04 .2", [
      h("p", { class: "eyebrow" }, k.since ? `Since ${day(k.since)} you played` : "This year you played"),
      h("p", { class: "big wide chrome shine", style: `--w:${bigW(hrs(k.hours))}`, "aria-label": hrs(k.hours) + " hours" }, count(k.hours, { dec: k.hours < 10 ? 1 : 0, ms: 2200 })),
      h("p", { class: "unit" }, "hours of anime"),
    ], [
      h("p", { class: "lead" }, "Every minute measured by Koushin on this device."),
      h("div", { class: "stats3" }, h("div", null, h("b", null, count(k.episodes)), h("span", null, "episodes")), h("div", null, h("b", null, count(k.shows)), h("span", null, "anime")), h("div", null, h("b", null, count(k.days)), h("span", null, "days with anime"))),
      partial ? foot(`Koushin only started keeping these stats on ${day(k.since)}, so this covers ${plural(n, "day")}.`) : null,
    ]);
  }
  const pKTop = () => D.koushin.top && D.koushin.top.length ? topPage("p-top", "Your top show", "Your most-played show", D.koushin.top, false, [FROM_KOUSHIN]) : null;

  function clockStyle(clock) {
    const max = Math.max(...clock, 0.0001);
    const stops = clock.map((v, i) => { const l = 18 + Math.round((v / max) * 78); return `hsl(210 14% ${l}%) ${i * 15}deg ${(i + 1) * 15 - 1.5}deg, #07080b 0 ${(i + 1) * 15}deg`; });
    return `--clock:conic-gradient(${stops.join(",")})`;
  }
  function clockEl(k) {
    return h("div", { class: "clockwrap", role: "img", "aria-label": `Watching by hour: peak at ${hour(k.peakHour)}` },
      h("div", { class: "clock", style: clockStyle(k.clock) }), h("p", { class: "clockmid" }, h("b", null, "Your day, hour by hour"), h("span", { class: "muted" }, "Brighter means more anime")),
      h("small", { style: "left:48%;top:-1.5em" }, "00"), h("small", { style: "right:-1.8em;top:47%" }, "06"), h("small", { style: "left:48%;bottom:-1.5em" }, "12"), h("small", { style: "left:-1.8em;top:47%" }, "18"));
  }

  function pKWhen() {
    const k = D.koushin;
    if (k.peakHour < 0) return null;
    return pg("p-me", 9, "When you watch", ".02 1.0 .2", [h("div", { class: "clockcol" }, clockEl(k))], [
      h("p", { class: "eyebrow" }, "When you watch"),
      h("p", { class: "big2 wide chrome shine" }, hour(k.peakHour)),
      h("p", { class: "lead" }, `is your peak hour. ${Math.round(k.lateShare * 100)}% of your watching happened after 22:00.`, k.longestSitting ? [h("br"), h("span", { class: "muted" }, "Longest sitting: " + sittingText(k.longestSitting))] : null),
      foot(FROM_KOUSHIN),
    ]);
  }

  // ------------------------------------------------------- the opening's sound
  // The audio Koushin saved for "guess the opening". It plays on the game and
  // goes on when the next page is about the same song; everywhere else it
  // fades out. Pausing Wrapped pauses it.
  const SND = { el: null, muted: false, vol: 0.3, on: false, blocked: false, fade: 0, ui: [] };
  async function loadSound() {
    if (!D.games.guessOpening) return;
    try {
      const r = await api("/api/opening");
      if (!r.ok) return;
      const b = await r.blob(), a = new Audio();
      if (!a.canPlayType(b.type)) return;
      a.preload = "auto"; a.loop = true;
      const ok = new Promise((res) => { a.oncanplay = () => res(true); a.onerror = () => res(false); setTimeout(() => res(false), 8000); });
      a.src = URL.createObjectURL(b);
      if (await ok) SND.el = a;
    } catch (_) { /* without the sound, the page shows the song's title */ }
  }
  function soundUI() {
    for (const [btn, range] of SND.ui) {
      const off = SND.muted || SND.blocked;
      btn.classList.toggle("off", off);
      btn.setAttribute("aria-label", off ? "Turn the sound on" : "Turn the sound off");
      btn.lastChild.textContent = SND.blocked ? "Play the song" : SND.muted ? "Sound off" : "Sound on";
      range.value = Math.round(SND.vol * 100);
    }
  }
  function soundTo(v, ms, then) {
    const a = SND.el, from = a.volume, t0 = performance.now();
    cancelAnimationFrame(SND.fade);
    const step = (now) => {
      const k = Math.min(1, Math.max(0, (now - t0) / ms));
      a.volume = Math.min(1, Math.max(0, from + (v - from) * k));
      if (k < 1) SND.fade = requestAnimationFrame(step); else if (then) then();
    };
    SND.fade = requestAnimationFrame(step);
  }
  function soundPlay() {
    const a = SND.el;
    a.muted = SND.muted;
    a.play().then(() => { SND.blocked = false; soundUI(); }, (e) => { if (e.name === "NotAllowedError") { SND.blocked = true; soundUI(); } });
  }
  function soundEnter(page) {
    if (!SND.el) return;
    const want = page.dataset.sound != null;
    if (want && !SND.on) { SND.on = true; SND.el.currentTime = 0; SND.el.volume = 0; soundPlay(); soundTo(SND.vol, 900); }
    else if (!want && SND.on) { SND.on = false; soundTo(0, 700, () => { if (!SND.on) SND.el.pause(); }); }
  }
  function soundPaused(p) {
    if (!SND.el || !SND.on) return;
    if (p) SND.el.pause(); else soundPlay();
  }
  function soundControls() {
    if (!SND.el) return null;
    const btn = h("button", { type: "button", class: "sndb" }, h("i", { "aria-hidden": "true" }, h("b"), h("b"), h("b"), h("b")), h("span", null, "Sound on"));
    const range = h("input", { type: "range", min: 0, max: 100, step: 5, "aria-label": "Volume" });
    btn.onclick = (e) => {
      if (e.detail) btn.blur(); // so Space still pauses after a click
      if (SND.blocked) SND.muted = false; else SND.muted = !SND.muted;
      soundPlay(); soundUI();
    };
    range.oninput = () => {
      cancelAnimationFrame(SND.fade);
      SND.vol = +range.value / 100; SND.el.volume = SND.vol;
      if (SND.muted && SND.vol > 0) { SND.muted = false; SND.el.muted = false; }
      soundUI();
    };
    range.onpointerup = () => range.blur();
    SND.ui.push([btn, range]);
    soundUI();
    return h("div", { class: "snd noTap" }, btn, range);
  }

  // ------------------------------------------------- the detailed pages
  const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
  const listOf = (n) => fmt(n) + (n === 1 ? " person has" : " people have");
  const dur = (min) => min >= 60 ? `${fmt(Math.floor(min / 60))} h${min % 60 ? " " + (min % 60) + " min" : ""}` : `${fmt(min)} min`;
  const clockTxt = (s) => { const m = Math.floor(s / 60), x = String(s % 60).padStart(2, "0"); return m >= 60 ? `${Math.floor(m / 60)}:${String(m % 60).padStart(2, "0")}:${x}` : `${m}:${x}`; };
  const epOf = (m) => (m.episode ? `episode ${m.episode} of ` : "") + media(m.media).title;
  // Big text that shrinks until its longest word fits the column.
  const bigFit = (s, max = 8) => h("p", { class: "big2 wide chrome shine", style: `font-size:${Math.min(max, 68 / Math.max(...s.split(/\s+/).map((w) => w.length)))}em` }, s);
  const yearDay = (i) => new Date(Date.UTC(D.year, 0, 1 + i));
  const dayTxt = (i) => { const d = yearDay(i); return `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]}`; };
  const facts = (list) => h("div", { class: "facts f3" }, list.filter(Boolean).map(([v, l]) => h("div", { class: "glass" }, h("b", { class: v.length > 7 ? "long" : null }, v), h("span", null, l))));
  const row = (keys) => keys && keys.length ? h("div", { class: "row" }, keys.map((k) => framed(k))) : null;
  // Where Koushin's numbers start; `detail` for what it only records since 0.3.5.
  function kfoot(detail, more) {
    const k = D.koushin, s = detail ? k.detailSince || k.since : k.since;
    return foot(s && !s.endsWith("-01-01") ? `Measured by Koushin on this device since ${day(s)}.` : FROM_KOUSHIN, more);
  }
  // A person's or character's picture, with their initials when there's none.
  function face(key, name, cls) {
    const im = IMG[key];
    return h("span", { class: cls }, im ? h("img", { src: im.u, alt: "" }) : h("i", { "aria-hidden": "true" }, name.split(/\s+/).map((w) => w[0]).slice(0, 2).join("")));
  }

  function pCalendar() {
    const c = D.calendar;
    if (!c) return null;
    const max = [...c.days].sort((a, b) => a - b)[Math.floor(c.days.length * 0.98)] || Math.max(...c.days);
    const cells = c.days.map((v, i) => h("i", { class: v ? (i === c.best ? "best" : "") : "off", style: v ? `--v:${Math.round((0.25 + 0.75 * Math.min(1, v / max)) * 100) / 100}` : null }));
    const pad = (yearDay(0).getUTCDay() + 6) % 7; // weeks start on Monday
    for (let i = 0; i < pad; i++) cells.unshift(h("i", { class: "none" }));
    const weeks = Math.ceil(cells.length / 7), months = [];
    for (let m = 0; m < 12; m++) {
      const i = (Date.UTC(D.year, m, 1) - Date.UTC(D.year, 0, 1)) / 864e5;
      if (i < c.days.length) months.push(h("span", { style: `grid-column:${Math.floor((i + pad) / 7) + 1}` }, MONTHS[m].slice(0, 3).toUpperCase()));
    }
    const what = c.unit === "minutes" ? (v) => dur(v) : (v) => plural(v, "episode");
    return pg("p-cal", 9, "Every day of your year", ".5 1.12 .16", [
      h("p", { class: "eyebrow" }, "Every day of your year"),
      h("p", { class: "calhead" }, h("span", { class: "big2 wide chrome shine" }, count(c.active)), h("span", { class: "lead" }, `${c.active === 1 ? "day" : "days"} with anime.`)),
      h("div", { class: "cal", style: `--weeks:${weeks}`, role: "img", "aria-label": `${c.active} days with anime, the most on ${dayTxt(c.best)}` }, h("div", { class: "calm" }, months), h("div", { class: "calg" }, cells)),
      h("p", { class: "lead" }, `Your biggest day was ${dayTxt(c.best)}, with ${what(c.days[c.best])}.`,
        c.streak >= 3 ? h("span", { class: "muted" }, ` Your longest streak was ${plural(c.streak, "day")} in a row, from ${dayTxt(c.streakFrom)}.`) : null),
      c.source === "anilist" ? foot(FROM_ANILIST) : kfoot(),
    ]);
  }

  function pFast() {
    const f = D.fast;
    if (!f) return null;
    const [a, ...rest] = f.items;
    const pace = (x) => x.days === 1 ? "in a single day" : `in ${plural(x.days, "day")}`;
    return pg("p-fast", 9, "Fastest finish", ".98 .02 .16", [
      h("p", { class: "eyebrow" }, "Your fastest finish"),
      h("div", { class: "hero" }, framed(a.media, "tilt"), h("div", null, h("p", { class: "n wide chrome" }, a.days === 1 ? "1 DAY" : `${a.days} DAYS`), h("h3", null, media(a.media).title),
        h("p", { class: "muted" }, `${plural(a.episodes, "episode")} ${pace(a)}.`))),
    ], rest.length ? [
      h("p", { class: "eyebrow" }, "Not far behind"),
      h("ol", { class: "takes" }, rest.map((x) => h("li", null, cover(x.media, false), h("div", null, h("b", null, media(x.media).title), h("span", null, plural(x.episodes, "episode"))), h("q", { class: "chrome" }, `${x.days} d`)))),
      foot("From the dates on your AniList."),
    ] : null);
  }

  function pGems() {
    const g = D.gems;
    if (!g) return null;
    const card = (label, x) => h("div", { class: "gem" }, framed(x.media, "tilt"), h("div", null, h("p", { class: "eyebrow" }, label), h("h3", null, media(x.media).title), h("p", { class: "muted" }, `${listOf(x.lists)} it on their AniList.`)));
    return pg("p-gems", 9, "Hidden gems or hype", ".02 1.0 .2", [
      h("p", { class: "eyebrow" }, "Hidden gems or hype?"),
      h("p", { class: "big2 wide chrome shine" }, g.under ? count(g.under) : "ALL HYPE"),
      h("p", { class: "lead" }, g.under ? `of your ${plural(g.shows, "show")} ${g.under === 1 ? "is a hidden gem" : "are hidden gems"}.` : "You watched what everyone was talking about.",
        g.under ? [h("br"), h("span", { class: "muted" }, "Fewer than 10,000 people have them on their list.")] : null),
    ], [card("Your rarest pick", g.rare), card("Your biggest crowd", g.popular)]);
  }

  function pStayed() {
    const s = D.stayed;
    if (!s) return null;
    const [a, ...rest] = s.items, one = Math.max(2, Math.round(1 / a.dropped));
    return pg("p-stayed", 9, "You finished it anyway", ".98 1.04 .2", [
      h("p", { class: "eyebrow" }, "Others gave up. You didn't."),
      h("div", { class: "hero" }, framed(a.media, "tilt"), h("div", null, h("p", { class: "n wide chrome" }, `1 IN ${one}`), h("h3", null, media(a.media).title), h("p", { class: "muted" }, "people who start it drop it. You finished it."))),
    ], rest.length ? [
      h("p", { class: "eyebrow" }, "You also stayed for"),
      h("ol", { class: "takes" }, rest.map((x) => h("li", null, cover(x.media, false), h("div", null, h("b", null, media(x.media).title), h("span", null, "dropped by")), h("q", { class: "chrome" }, `${Math.max(1, Math.round(x.dropped * 100))}%`)))),
    ] : null);
  }

  function pDecades() {
    const d = D.decades;
    if (!d) return null;
    const max = Math.max(...d.items.map((x) => x.shows)), ago = D.year - d.year;
    return pg("p-decades", 9, "Time machine", ".02 .02 .16", [
      h("p", { class: "eyebrow" }, "Time machine"),
      h("div", { class: "hero" }, framed(d.oldest, "tilt"), h("div", null, h("p", { class: "n wide chrome" }, String(d.year)), h("h3", null, media(d.oldest).title), h("p", { class: "muted" }, `The oldest show you watched, from ${plural(ago, "year")} ago.`))),
    ], d.items.length > 1 ? [
      h("p", { class: "eyebrow" }, "Your shows by decade"),
      h("div", { class: "gl" }, d.items.map((x) => h("div", null, h("b", null, x.decade + "s"), h("i", null, h("u", { style: `--v:${x.shows / max}` })), h("span", null, fmt(x.shows))))),
    ] : null);
  }

  function pCrew() {
    const c = D.crew;
    if (!c) return null;
    const side = (label, verb, x) => x && [
      h("p", { class: "eyebrow" }, label),
      h("div", { class: "who" }, IMG[x.image] ? h("span", { class: "photo" }, h("img", { src: IMG[x.image].u, alt: x.name })) : null,
        h("div", null, h("p", { class: "name wide chrome" }, x.name), h("p", { class: "lead muted" }, `${verb} ${plural(x.shows, "of your shows", "of your shows")}.`))),
      row(x.media),
    ];
    const a = side("The director behind your year", "directed", c.director), b = side("The music behind it", "scored", c.composer);
    return pg("p-people p-crew", 9, "Director and composer", ".5 1.06 .22", a || b, a && b ? b : null);
  }

  function pTags() {
    const t = D.tags;
    if (!t) return null;
    const max = t.items[0].shows, min = t.items[t.items.length - 1].shows;
    return pg("p-tags", 9, "What your shows had in common", ".98 .02 .16", [
      h("p", { class: "eyebrow" }, "Your shows were full of"),
      bigFit(t.items[0].name.toUpperCase()),
      h("p", { class: "lead" }, `${fmt(max)} of your ${fmt(t.of)} shows had it.`),
    ], [
      h("div", { class: "tagc" }, t.items.slice(1).map((x) => h("span", { style: `--s:${max > min ? Math.round(((x.shows - min) / (max - min)) * 100) / 100 : 0}` }, x.name, h("small", null, fmt(x.shows))))),
      foot("From the tags on AniList. Spoiler tags are left out."),
    ]);
  }

  function pBacklog() {
    const b = D.backlog;
    if (!b) return null;
    const up = b.added - b.started;
    const wait = b.days >= 730 ? `${fmt(Math.floor(b.days / 365))} years` : b.days >= 60 ? `${fmt(Math.floor(b.days / 30.4))} months` : plural(b.days, "day");
    return pg("p-backlog", 9, "Your backlog", ".02 1.0 .2", [
      h("p", { class: "eyebrow" }, "You vs. your backlog"),
      h("p", { class: "big2 wide chrome shine" }, up > 0 ? "IT GREW" : up < 0 ? "YOU WON" : "A DRAW"),
      h("p", { class: "lead" }, up > 0 ? `by ${plural(up, "show")} this year.` : up < 0 ? `You started ${plural(-up, "more show", "more shows")} than you added.` : "One in, one out."),
      facts([[fmt(b.added), "added to Planning"], [fmt(b.started), "finally started"]]),
    ], [
      b.longest ? h("div", { class: "gem" }, framed(b.longest, "tilt"), h("div", null, h("p", { class: "eyebrow" }, "Waited the longest"), h("h3", null, media(b.longest).title), h("p", { class: "muted" }, `It was on your list for ${wait} before you started it.`))) : null,
      b.waiting ? h("p", { class: "lead muted" }, `${plural(b.waiting, "show is", "shows are")} still waiting.`) : null,
    ]);
  }

  function pSimulcast() {
    const s = D.simulcast;
    if (!s) return null;
    const f = s.fastest, big = s.hours < 1 ? `${Math.max(1, Math.round(s.hours * 60))} MIN` : s.hours < 48 ? `${fmt(Math.round(s.hours))} H` : `${fmt(Math.round(s.hours / 24))} DAYS`;
    return pg("p-simul", 9, "Keeping up with new episodes", ".97 .03 .17", [
      h("p", { class: "eyebrow" }, "Keeping up with new episodes"),
      h("p", { class: "big2 wide chrome shine" }, big),
      h("p", { class: "lead" }, "after airing in Japan. That's when you usually logged a new episode.", h("br"), h("span", { class: "muted" }, `${plural(s.episodes, "episode")} across ${plural(s.shows, "show")}, all within a week.`)),
    ], [
      h("div", { class: "gem" }, framed(f.media, "tilt"), h("div", null, h("p", { class: "eyebrow" }, "Your quickest"), h("h3", null, media(f.media).title), h("p", { class: "muted" }, `Episode ${f.episode}, ${dur(s.minutes)} after it aired.`))),
      foot("From AniList's airing times and when you logged each episode."),
    ]);
  }

  function pMovies() {
    const m = D.movies;
    if (!m) return null;
    return pg("p-movies", 8, "Movie night", ".98 1.04 .2", [
      h("p", { class: "eyebrow" }, "Movie night"),
      h("p", { class: "big2 wide chrome shine" }, count(m.count)),
      h("p", { class: "lead" }, `anime ${m.count === 1 ? "movie" : "movies"} in ${Y()}.`, h("br"), h("span", { class: "muted" }, `That's ${hrs(m.hours)} hours of film.`)),
    ], [h("div", { class: "reel", style: `--n:${m.media.length}` }, m.media.map((k) => h("div", null, framed(k), h("b", null, media(k).title))))]);
  }

  function gVoice() {
    const g = D.games.sameVoice;
    if (!g || !GAMES.voice) return null;
    const right = g.options[g.answer];
    const reveal = h("div", { class: "reveal glass who small" }, IMG[g.image] ? face(g.image, g.actor, "photo") : null,
      h("div", null, h("b", { class: "chrome" }, g.actor), h("span", { class: "muted" }, ` voices both ${g.clue.name} and ${right.name}.${g.most ? " It's the voice you heard most this year." : ""}`)));
    const buttons = g.options.map((c, i) => h("button", { class: "opt chr", type: "button", "data-ok": i === g.answer ? 1 : null }, face(c.image, c.name, "fr pic"), c.name, h("small", { class: "muted" }, media(c.media).title)));
    const page = choiceGame("Guess the voice", ".97 -.02 .16", "Who else has this character's voice?", buttons, (b) => !!b.dataset.ok, reveal);
    page.classList.add("p-voice");
    page.querySelector("h2").after(h("div", { class: "clue who rv", style: "--i:1" }, face(g.clue.image, g.clue.name, "photo"), h("div", null, h("b", null, g.clue.name), h("span", { class: "muted" }, media(g.clue.media).title))));
    return page;
  }

  function gOpening() {
    const g = D.games.guessOpening;
    if (!g || !GAMES.opening) return null;
    const song = () => h("p", { class: "songline" }, h("b", null, `“${g.song}”`), g.artist ? h("span", { class: "muted" }, ` by ${g.artist}`) : null);
    const reveal = h("div", { class: "reveal glass" }, h("b", null, media(g.answer).title), h("br"), h("span", { class: "muted" }, `${g.slug || "Opening"}: “${g.song}”${g.artist ? " by " + g.artist : ""}`));
    const buttons = g.options.map((k) => coverButton(k, k === g.answer));
    const page = choiceGame("Guess the opening", ".97 -.02 .16", SND.el ? "Which anime is this opening from?" : "Which anime has this opening?", buttons, (b) => !!b.dataset.ok, reveal);
    page.classList.add("p-gop");
    const q = page.querySelector("h2");
    if (SND.el) {
      page.dataset.sound = 1;
      const hint = h("button", { type: "button", class: "hint" }, "Can't listen? Show the song");
      hint.onclick = () => hint.replaceWith(shown);
      const shown = song();
      resets.push(() => { if (shown.isConnected) shown.replaceWith(hint); });
      q.after(h("div", { class: "rv", style: "--i:1" }, soundControls(), hint));
    } else q.after(h("div", { class: "rv", style: "--i:1" }, song()));
    return page;
  }

  // The opening heard most: a spinning disc with the show's cover.
  function pOpening() {
    const t = D.koushin && D.koushin.theme;
    if (!t) return null;
    const cv = IMG[media(t.media).cover], photo = IMG[t.image], g = D.games.guessOpening;
    const same = SND.el && g && GAMES.opening && g.ofYear;
    return pg("p-op", same ? 14 : 10, "Your opening of the year", ".98 .02 .15", [
      h("div", { class: "cdcol" }, h("div", { class: "cdwrap" }, h("div", { class: "cd" + (cv ? " cdcover" : ""), role: "img", "aria-label": "A spinning disc" + (cv ? " with the cover of " + media(t.media).title : "") }, cv ? h("img", { src: cv.u, alt: "" }) : null))),
    ], [
      h("p", { class: "eyebrow" }, "Your opening of the year"),
      h("p", { class: "song wide chrome shine" }, t.song),
      h("div", { class: "by" }, photo ? h("span", { class: "photo" }, h("img", { src: photo.u, alt: "" })) : null, h("p", { class: "lead" }, t.artist || "", t.artist ? h("br") : null, h("span", { class: "muted" }, `${t.slug || t.type} of ${media(t.media).title}`))),
      h("p", { class: "lead" }, `It was in ${plural(t.episodes, "episode")} you watched.`),
      same ? soundControls() : null,
      kfoot(true, "Songs from AnimeThemes."),
    ], same ? { "data-sound": 1 } : {});
  }

  function pOpenings() {
    const o = D.koushin && D.koushin.openings;
    if (!o) return null;
    const n = o.watched + o.skipped, p = Math.round((o.skipped / n) * 100);
    return pg("p-skip", 9, "Do you skip openings?", ".02 1.0 .2", [
      h("p", { class: "eyebrow" }, "Do you skip openings?"),
      h("p", { class: "big2 wide chrome shine" }, p >= 95 ? "ALWAYS" : p >= 60 ? "USUALLY" : p >= 30 ? "SOMETIMES" : p > 0 ? "RARELY" : "NEVER"),
      h("p", { class: "lead" }, p > 0 ? `You skipped ${p}% of them.` : "You didn't skip a single one."),
      h("div", { class: "gl" }, h("div", null, h("b", null, "Watched"), h("i", null, h("u", { style: `--v:${o.watched / n}` })), h("span", null, fmt(o.watched))), h("div", null, h("b", null, "Skipped"), h("i", null, h("u", { style: `--v:${o.skipped / n}` })), h("span", null, fmt(o.skipped)))),
    ], [
      o.never ? h("div", { class: "gem" }, framed(o.never.media, "tilt"), h("div", null, h("p", { class: "eyebrow" }, "The one you never skip"), h("h3", null, o.never.song), h("p", { class: "muted" }, `${o.never.artist ? o.never.artist + ". " : ""}Heard in full ${plural(o.never.episodes, "time")}, from ${media(o.never.media).title}.`))) : null,
      kfoot(true, o.total > n ? `Koushin could tell for ${fmt(n)} of ${plural(o.total, "opening")}.` : ""),
    ]);
  }

  function pWhen() {
    const k = D.koushin, w = k && k.when;
    if (!w || k.peakHour < 0) return null;
    const l = w.latest;
    return pg("p-me", 10, "When you watch", ".98 .0 .15", [h("div", { class: "clockcol" }, clockEl(k))], [
      h("p", { class: "eyebrow" }, "When you watch"),
      h("p", { class: "big2 wide chrome shine" }, hour(k.peakHour)),
      h("p", { class: "lead" }, `is your peak hour, and ${WEEKDAYS[w.weekday]} is your day: ${Math.round(w.weekdayShare * 100)}% of your watching.`,
        h("br"), h("span", { class: "muted" }, `${Math.round(k.lateShare * 100)}% of it happened between 22:00 and 05:00.`)),
      l ? h("div", { class: "gem" }, framed(l.media), h("div", null, h("p", { class: "eyebrow" }, "Your latest night"), h("h3", null, l.time), h("p", { class: "muted" }, `${day(l.date)}, ${epOf(l)}`))) : null,
      kfoot(),
    ]);
  }

  function pBinges() {
    const k = D.koushin, b = k && k.binges;
    if (!b) return null;
    const s = k.longestSitting, binge = b.most >= 3;
    return pg("p-binge", 9, "Binges and streaks", ".98 1.04 .2", [
      h("p", { class: "eyebrow" }, binge ? "One more episode" : "Day after day"),
      h("p", { class: "big2 wide chrome shine" }, binge ? `${b.most} IN A ROW` : `${b.streak} DAYS`),
      h("p", { class: "lead" }, binge ? "That's the most episodes you finished without getting up." : "in a row with anime."),
    ], [
      facts([
        s && [dur(s.minutes), `longest sitting, on ${day(s.date)}`],
        b.marathons && [fmt(b.marathons), `${b.marathons === 1 ? "marathon" : "marathons"} of 3 or more episodes`],
        b.dayEpisodes > 1 && [fmt(b.dayEpisodes), `episodes on ${day(b.day)}, your biggest day`],
        b.streak > 1 && [plural(b.streak, "day"), `longest streak, from ${day(b.streakFrom)}`],
      ]),
      kfoot(),
    ]);
  }

  function pSpeed() {
    const s = D.koushin && D.koushin.speed;
    if (!s) return null;
    const f = s.fastest;
    return pg("p-speed", 9, "Speed watching", ".97 .03 .17", [
      h("p", { class: "eyebrow" }, "Speed watching"),
      h("p", { class: "big2 wide chrome shine" }, dur(s.savedMinutes).toUpperCase()),
      h("p", { class: "lead" }, `saved by watching ${plural(s.episodes, "episode")} faster than normal.`,
        s.savedMinutes >= 48 ? h("span", { class: "muted" }, ` That's room for ${plural(Math.floor(s.savedMinutes / 24), "more episode", "more episodes")}.`) : null),
    ], [
      f ? h("div", { class: "gem" }, framed(f.media, "tilt"), h("div", null, h("p", { class: "eyebrow" }, "Your fastest"), h("p", { class: "n wide chrome" }, `${fmt(f.speed, f.speed % 1 ? (f.speed * 10 % 1 ? 2 : 1) : 0)}×`), h("p", { class: "muted" }, `on average, for ${epOf(f)}`))) : null,
      kfoot(),
    ]);
  }

  function pSkips() {
    const s = D.koushin && D.koushin.skips;
    if (!s) return null;
    const lead = s.pauses ? [count(s.pauses), s.pauses === 1 ? "pause." : "pauses."] : [count(s.rewinds), s.rewinds === 1 ? "jump back." : "jumps back."];
    return pg("p-skips", 9, "Pauses and skips", ".02 .02 .16", [
      h("p", { class: "eyebrow" }, "Hold on a second"),
      h("p", { class: "big2 wide chrome shine" }, lead[0]),
      h("p", { class: "lead" }, lead[1], s.pausedMinutes ? h("span", { class: "muted" }, ` Your episodes waited ${dur(s.pausedMinutes)} for you.`) : null),
    ], [
      facts([[dur(s.skippedMinutes), "skipped ahead"], [dur(s.rewoundMinutes), "rewatched by going back"], s.pauses && s.rewinds && [fmt(s.rewinds), s.rewinds === 1 ? "jump back" : "jumps back"]]),
      kfoot(),
    ]);
  }

  function pRewound() {
    const r = D.koushin && D.koushin.rewound;
    if (!r) return null;
    return pg("p-rew", 9, "The scene you went back to", ".98 .02 .15", [
      h("p", { class: "eyebrow" }, "Wait, go back"),
      h("p", { class: "big2 wide chrome shine" }, clockTxt(r.position)),
      h("p", { class: "lead" }, `You went back to this moment ${plural(r.count, "time")}.`, h("br"), h("span", { class: "muted" }, "It must have been a good one.")),
    ], [
      h("div", { class: "gem big" }, framed(r.media, "tilt"), h("div", null, h("h3", null, media(r.media).title), h("p", { class: "muted" }, r.episode ? `Episode ${r.episode}` : ""))),
      kfoot(true),
    ]);
  }

  function pParty() {
    const p = D.koushin && D.koushin.party;
    if (!p) return null;
    return pg("p-party", 9, "Watch parties", ".5 1.06 .22", [
      h("p", { class: "eyebrow" }, "Better together"),
      bigFit(p.with || dur(Math.round(p.hours * 60)).toUpperCase()),
      h("p", { class: "lead" }, p.with ? `was your watch party partner: ${dur(Math.round(p.withHours * 60))} together${p.withEpisodes ? ` and ${plural(p.withEpisodes, "episode")}` : ""}.` : "spent watching with other people."),
      row(p.media),
    ], [
      facts([[fmt(p.parties), p.parties === 1 ? "watch party" : "watch parties"], [dur(Math.round(p.hours * 60)), "watched together"], p.hosted && [fmt(p.hosted), "hosted by you"], p.people > 1 && [fmt(p.people), "people you watched with"]]),
      kfoot(),
    ]);
  }

  function pSetup() {
    const s = D.koushin && D.koushin.setup;
    if (!s) return null;
    const ja = Math.round(s.japanese * 100), sub = s.japanese >= 0.5;
    return pg("p-setup", 9, s.hasAudio ? "Sub or dub?" : "How you watch", ".98 1.04 .2", [
      h("p", { class: "eyebrow" }, s.hasAudio ? "Sub or dub?" : "How you watch"),
      h("p", { class: "big2 wide chrome shine" }, s.hasAudio ? (sub ? "SUB" : "DUB") : s.resolution.toUpperCase()),
      h("p", { class: "lead" }, s.hasAudio ? `${sub ? ja : 100 - ja}% of your watching was ${sub ? "in Japanese" : "dubbed"}.` : "is what you watched in most."),
    ], [
      s.hasAudio && s.resolution ? facts([[s.resolution, `in ${plural(s.resolutionEpisodes, "episode")}`]]) : null,
      kfoot(s.hasAudio),
    ]);
  }

  function pAgain() {
    const r = D.koushin && D.koushin.rewatched;
    if (!r) return null;
    return pg("p-again", 8, "Your most rewatched episode", ".02 .02 .16", [
      h("p", { class: "eyebrow" }, "Your most rewatched episode"),
      h("p", { class: "big2 wide chrome shine" }, `${r.count} TIMES`),
      h("p", { class: "lead" }, "from start to finish."),
    ], [
      h("div", { class: "gem big" }, framed(r.media, "tilt"), h("div", null, h("h3", null, media(r.media).title), h("p", { class: "muted" }, `Episode ${r.episode}`))),
      kfoot(),
    ]);
  }

  function pFiller() {
    const f = D.koushin && D.koushin.filler;
    if (!f) return null;
    return pg("p-filler", 8, "Filler", ".98 .02 .15", [
      h("p", { class: "eyebrow" }, "You watched the filler too"),
      h("p", { class: "big2 wide chrome shine" }, count(f.episodes)),
      h("p", { class: "lead" }, `filler ${f.episodes === 1 ? "episode" : "episodes"}. That's dedication.`),
    ], [
      f.media ? h("div", { class: "gem big" }, framed(f.media, "tilt"), h("div", null, h("h3", null, media(f.media).title), h("p", { class: "muted" }, f.showEpisodes === f.episodes ? "All of it from here." : `${fmt(f.showEpisodes)} of them from here.`))) : null,
      kfoot(),
    ]);
  }

  function pApp() {
    const a = D.koushin && D.koushin.app;
    if (!a) return null;
    return pg("p-app", 9, "Koushin's year", ".5 1.06 .22", [
      h("p", { class: "eyebrow" }, "And Koushin?"),
      h("p", { class: "big2 wide chrome shine" }, a.syncs ? count(a.syncs) : `${hrs(a.hours)} H`),
      h("p", { class: "lead" }, a.syncs ? `AniList ${a.syncs === 1 ? "update" : "updates"} you didn't have to make yourself.` : "waiting in your tray."),
    ], [
      facts([a.syncs && [`${hrs(a.hours)} h`, "running in your tray"], a.launches && [fmt(a.launches), a.launches === 1 ? "start" : "starts"], a.updates && [fmt(a.updates), a.updates === 1 ? "update installed" : "updates installed"],
        [fmt(a.crashes), a.crashes === 1 ? "unexpected stop. It got back up." : a.crashes ? "unexpected stops. It got back up." : "unexpected stops"]]),
      kfoot(),
    ]);
  }

  function pCovers() {
    const c = D.covers;
    if (!c) return null;
    // Only full rows, on a wide screen (--c columns) and a tall one (--cp).
    const n = c.length, wide = Math.min(n, Math.max(3, Math.floor(Math.sqrt(n * 2.6)))), tall = Math.min(n, Math.max(2, Math.floor(Math.sqrt(n * 0.8))));
    const cls = (i) => (i >= Math.floor(n / wide) * wide ? " xw" : "") + (i >= Math.floor(n / tall) * tall ? " xt" : "");
    return pg("p-covers", 8, "Your year in covers", ".5 .5 .2", [
      h("div", { class: "wall", style: `--c:${wide};--cp:${tall}`, "aria-hidden": "true" }, c.map((k, i) => { const e = cover(k, false); e.style.setProperty("--k", i); e.className += cls(i); return e; })),
      h("div", { class: "wallt" }, h("p", { class: "eyebrow" }, "Your year in covers"), h("p", { class: "big2 wide chrome shine" }, Y())),
    ]);
  }

  function pBuild() {
    return pg("p-build build", 3, "Putting it together", ".5 .5 .3", [
      h("p", { class: "eyebrow" }, "All of that adds up to"),
      h("p", { class: "persona wide chrome shine" }, "ONE THING."),
    ]);
  }

  function pPersonality() {
    const p = D.personality;
    if (!p) return null;
    // The hours of the day only say something about these two.
    const k = D.koushin, withClock = /^(night-owl|early-bird)$/.test(p.main.id) && k && k.peakHour >= 0 && k.hours >= 3;
    const right = [
      h("p", { class: "eyebrow" }, "Your anime personality"),
      h("p", { class: "persona wide chrome shine" }, p.main.name.toUpperCase()),
      h("p", { class: "lead" }, p.main.line),
      p.also && p.also.length ? h("div", { class: "chips" }, p.also.map((a) => h("span", { title: a.line }, "Also: " + a.name))) : null,
    ];
    return withClock ? pg("p-me", 10, "Your anime personality", ".02 1.0 .2", [h("div", { class: "clockcol" }, clockEl(k))], right)
      : pg("p-me", 10, "Your anime personality", ".02 1.0 .2", right, null);
  }

  const cardOpts = { name: true, pic: true };
  function pSummary() {
    const signedOut = !D.sources.anilist.signedIn;
    const canvas = h("canvas", { class: "card", width: 1080, height: 1920, role: "img", "aria-label": "Summary card: " + cardFacts().map((f) => f[1]).join(", ") });
    const gifImg = h("img", { class: "card", alt: "", hidden: true });
    let page = null;
    const redraw = () => {
      card(canvas.getContext("2d"), canvas.width, canvas.height);
      gifImg.hidden = true; canvas.hidden = false;
      previewGif(page);
    };
    const toggle = (key, label) => {
      const input = h("input", { type: "checkbox", checked: cardOpts[key] });
      input.onchange = () => { cardOpts[key] = input.checked; redraw(); };
      return h("label", { class: "tog" }, input, label);
    };
    const u = D.user;
    page = pg("p-share", 14, "Your summary", ".99 1.02 .2", [h("div", { class: "cardcol" }, canvas, gifImg)], [
      h("p", { class: "eyebrow" }, "That's a wrap"),
      h("h2", { class: "wide chrome" }, `YOUR ${Y()},`, h("br"), "ON ONE CARD"),
      h("p", { class: "lead muted" }, cardFacts().map((f) => f[1]).join(" · ")),
      h("div", { class: "acts" }, h("button", { class: "pill", type: "button", "data-act": "gif" }, "Save Wrapped"), h("button", { type: "button", "data-act": "save" }, "PNG"), h("button", { type: "button", "data-act": "square" }, "Square"), h("button", { type: "button", "data-act": "replay" }, "↺ Replay")),
      u ? h("div", { class: "togs" }, toggle("name", "Show my AniList name"), IMG[u.avatar] ? toggle("pic", "Show my profile picture") : null) : null,
      h("p", { class: "note" }, signedOut ? "Sign in to AniList from the tray to get the full Wrapped next year. " : "", "Saved to this device only.", D.numbers ? " Some numbers are estimates." : ""),
    ], { "data-d": 20, "data-linger": 1 });
    return page;
  }

  // The goodbye: the words rise letter by letter, the rest fades in below.
  function pThanks() {
    let i = 0;
    const word = (w) => h("span", { class: "tw" }, [...w].map((c) => h("span", { class: "tl wide chrome", style: `--k:${i++}` }, c)));
    return pg("p-thanks", 9, "Thank you", ".5 .235 .115", [
      h("div", { class: "thanks" },
        h("h2", { "aria-label": "Thank you" }, h("span", { "aria-hidden": "true" }, word("THANK"), " ", word("YOU"))),
        h("p", { class: "lead tfor" }, "for using Koushin."),
        h("p", { class: "tsign" }, h("span", { class: "muted" }, "from"), h("b", { class: "wide chrome" }, "hyuzi")),
        h("div", { class: "acts" }, h("button", { type: "button", "data-act": "replay" }, "↺ Replay"), h("button", { type: "button", "data-act": "close" }, "Close"))),
    ]);
  }

  function pNext() {
    const signedOut = !D.sources.anilist.signedIn, k = D.koushin;
    return pg("p-next", 8, "Next year", ".5 1.06 .22", [
      h("p", { class: "eyebrow" }, `Coming in ${D.year + 1}`),
      h("p", { class: "big2 wide chrome shine" }, "THE FULL STORY"),
      h("p", { class: "lead" }, k && k.episodes ? `So far Koushin saw ${plural(k.episodes, "episode")} of ${plural(k.shows, "show")}. ` : "",
        "Keep watching with Koushin and next year's Wrapped will have your hours, your top shows, the openings you never skip and when you watch."),
      signedOut ? h("p", { class: "lead muted" }, "Sign in to AniList from the tray to add your list to it.") : null,
    ]);
  }

  // What the summary line says.
  function topTitle() {
    const list = (D.rated && D.rated.items) || (D.top && D.top.items) || (D.koushin && D.koushin.top) || [];
    const it = list.find((x) => shareable(x.media));
    return it ? media(it.media).title : null;
  }
  function cardFacts() {
    const f = [];
    const n = D.numbers, k = D.koushin;
    if (n && n.hours && n.hours.value >= 1) f.push(["hours", `${n.hours.estimate ? "≈ " : ""}${fmt(n.hours.value)} hours`]);
    else if (k && k.hours >= 1) f.push(["hours", `${hrs(k.hours)} hours`]);
    const t = topTitle();
    if (t) f.push(["top", t]);
    if (D.genres) f.push(["genre", D.genres.items[0].name]);
    if (D.personality && MODE === "full") f.push(["personality", D.personality.main.name]);
    if (k && k.theme && shareable(k.theme.media)) f.push(["op", k.theme.song]);
    return f;
  }

  // ---------------------------------------------------------- the lineup
  function lineup() {
    const k = D.koushin, n = D.numbers;
    const kEnough = k && k.hours >= 1 && k.episodes >= 3;
    if (!n && !kEnough) return { mode: "prologue", pages: [pIntro("prologue"), k && k.hours > 0 ? pPilot() : null, pNext(), pThanks()] };
    // Koushin's own pages. The song is guessed before it's named.
    const koushin = k ? [pBinges(), pSpeed(), pSkips(), pRewound(), gOpening(), pOpening(), pOpenings(), pSetup(), pAgain(), pFiller(), pParty(), pApp()] : [gOpening()];
    // Koushin only (not signed in to AniList).
    if (!n) return { mode: "koushin", pages: [pIntro(), pKDays(), pCalendar(), pKTop(), pWhen() || pKWhen(), ...koushin, pSummary(), pThanks()] };
    const persona = pPersonality();
    return {
      mode: "full",
      pages: [
        pIntro(), pNumbers(), gHours(), pRank(), gMonth(), pMonths(), pCalendar(),
        gTop(), pMostWatched(), pGenres(), pTags(), gOrder(), pFast(), pBacklog(),
        gVoice(), pPeople(), pCrew(), pSeasons(), pSimulcast(), pDecades(), pMovies(),
        gRated(), pRated(), pFavGenre(), gHigherLower(), pTaste(), pGems(), pFinished(), pStayed(),
        gChapters(), pManga(), pMangaTop(), pMangaRated(),
        pPilot(), k ? pWhen() : null, ...koushin,
        pCovers(), persona ? pBuild() : null, persona, pSummary(), pThanks(),
      ],
    };
  }

  // ------------------------------------------------- the chrome (WebGL)
  const stage = $("#stage"), cv = $("#gl"), sheen = $(".sheen"), blobI = $(".blob i");
  let gl = null, U = {}, raf = 0, running = false, t0 = performance.now(), M3 = [0.5, 1.02, 0.3], MT = [0.5, 1.02, 0.3], MF = M3.slice(), mt0 = 0, K = 0;
  const FS = `precision mediump float;uniform vec2 R;uniform float T;uniform vec3 M;uniform float K;
float h(vec2 p){return fract(sin(dot(p,vec2(127.1,311.7)))*43758.5453);}
float n(vec2 p){vec2 i=floor(p),f=fract(p);f=f*f*(3.-2.*f);return mix(mix(h(i),h(i+vec2(1,0)),f.x),mix(h(i+vec2(0,1)),h(i+1.),f.x),f.y);}
float fbm(vec2 p){float v=0.,a=.5;for(int i=0;i<4;i++){v+=a*n(p);p=p*2.02+3.7;a*=.5;}return v;}
void main(){vec2 uv=gl_FragCoord.xy/R.y;uv.y=1.-uv.y;float t=T*.05;
vec2 q=vec2(fbm(uv*2.+t),fbm(uv*2.-t+5.2));float f=fbm(uv*1.7+1.8*q+vec2(t*.6,-t*.3));
float d=length((uv-vec2(M.x*R.x/R.y,M.y))*vec2(1.,.92))/M.z+(f-.5)*(.6+K);float body=1.-smoothstep(.9,.935,d);
float a=f*22.+q.x*9.-uv.y*4.+K*5.;float s=sin(a),s2=sin(a*.5+1.3);
vec3 c=mix(vec3(.02,.025,.035),vec3(.9,.93,.97),smoothstep(-.1,.18,s));c=mix(c,vec3(.32,.36,.42),smoothstep(.55,.95,s2)*.7);
c+=smoothstep(.93,.99,s)*.55;c+=vec3(.03,.05,.09)*(1.-uv.y)+.06*cos(6.283*(f*1.6+vec3(.55,.65,.8)));c=mix(c,vec3(.97,.98,1.),smoothstep(.78,.93,d)*body*.5);
vec3 bg=vec3(.027,.031,.043)+vec3(.04,.055,.07)*(1.-smoothstep(.9,1.7,d));gl_FragColor=vec4(mix(bg,c,body),1.);}`;
  function initGL() {
    try { gl = cv.getContext("webgl", { antialias: false, alpha: false, depth: false, powerPreference: "low-power", preserveDrawingBuffer: false }); } catch (_) { gl = null; }
    if (!gl) return false;
    const sh = (t, s) => { const o = gl.createShader(t); gl.shaderSource(o, s); gl.compileShader(o); return gl.getShaderParameter(o, gl.COMPILE_STATUS) ? o : null; };
    const vs = sh(gl.VERTEX_SHADER, "attribute vec2 p;void main(){gl_Position=vec4(p,0.,1.);}"), fs = sh(gl.FRAGMENT_SHADER, FS);
    if (!vs || !fs) { gl = null; return false; }
    const prog = gl.createProgram();
    gl.attachShader(prog, vs); gl.attachShader(prog, fs); gl.linkProgram(prog); gl.useProgram(prog);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const l = gl.getAttribLocation(prog, "p");
    gl.enableVertexAttribArray(l); gl.vertexAttribPointer(l, 2, gl.FLOAT, false, 0, 0);
    ["R", "T", "M", "K"].forEach((k) => { U[k] = gl.getUniformLocation(prog, k); });
    cv.addEventListener("webglcontextlost", (e) => { e.preventDefault(); stage.classList.add("nogl"); gl = null; });
    return true;
  }
  // Rendered at reduced resolution (about 500k pixels at most), then scaled up:
  // the liquid is soft, so this keeps integrated graphics at 60 fps.
  function size() {
    if (!gl) return;
    const r = stage.getBoundingClientRect(), s = Math.min(0.6 * Math.min(devicePixelRatio || 1, 1.5), Math.sqrt(5e5 / (r.width * r.height)));
    cv.width = Math.round(r.width * s); cv.height = Math.round(r.height * s);
    gl.viewport(0, 0, cv.width, cv.height);
    draw(performance.now());
  }
  function draw(now) {
    if (!gl) return;
    const e = Math.min(1, (now - mt0) / 1100), k = e < 0.5 ? 4 * e * e * e : 1 - Math.pow(-2 * e + 2, 3) / 2;
    for (let i = 0; i < 3; i++) M3[i] = MF[i] + (MT[i] - MF[i]) * k;
    K *= 0.95;
    gl.uniform2f(U.R, cv.width, cv.height); gl.uniform1f(U.T, (now - t0) / 1e3); gl.uniform3f(U.M, M3[0], M3[1], M3[2]); gl.uniform1f(U.K, K);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }
  function loop(now) { draw(now); raf = running ? requestAnimationFrame(loop) : 0; }
  const ambient = { start() { if (!gl || running) return; running = true; raf = requestAnimationFrame(loop); }, stop() { running = false; cancelAnimationFrame(raf); raf = 0; } };
  if (!initGL()) stage.classList.add("nogl"); else new ResizeObserver(size).observe(stage);

  let P = null;
  function target(p) {
    const v = (p.dataset.blob || ".3 .5 .3").split(" ").map(Number);
    MF = M3.slice(); MT = v; mt0 = performance.now(); K = 0.6;
    if (P && P.rm) { MF = v.slice(); M3 = v.slice(); K = 0; }
    blobI.style.setProperty("--fx", v[0]); blobI.style.setProperty("--fy", v[1]); blobI.style.setProperty("--bs", v[2]);
    if (!running) draw(performance.now());
  }
  // The chrome pill highlight and cover tilt follow the pointer (one write per frame).
  let pm = 0, pe = null;
  stage.addEventListener("pointermove", (e) => {
    pe = e;
    if (pm) return;
    pm = requestAnimationFrame(() => {
      pm = 0;
      const t = pe.target.closest && pe.target.closest(".pill,.tilt");
      if (!t || (P && P.rm)) return;
      const r = t.getBoundingClientRect(), x = (pe.clientX - r.left) / r.width, y = (pe.clientY - r.top) / r.height;
      if (t.classList.contains("pill")) t.style.setProperty("--mx", x * 100 + "%");
      else { t.style.setProperty("--ry", (x - 0.5) * 24 + "deg"); t.style.setProperty("--rx", (0.5 - y) * 16 + "deg"); }
    });
  });


  // ------------------------------------------------------ the share card
  const H = {
    rr(c, x, y, w, h, r) { c.beginPath(); c.roundRect ? c.roundRect(x, y, w, h, r) : c.rect(x, y, w, h); },
    cover(c, x, y, w, h, k, r) {
      const m = media(k), im = IMG[m.cover];
      c.save(); H.rr(c, x, y, w, h, r); c.clip();
      if (im) {
        const iw = im.im.naturalWidth, ih = im.im.naturalHeight, s = Math.max(w / iw, h / ih);
        c.drawImage(im.im, x + (w - iw * s) / 2, y + (h - ih * s) / 2, iw * s, ih * s);
      } else {
        const it = palette(m);
        let g = c.createLinearGradient(x, y, x + w * 0.35, y + h);
        g.addColorStop(0, it.a); g.addColorStop(0.58, it.b); g.addColorStop(1, it.c);
        c.fillStyle = g; c.fillRect(x, y, w, h);
        const ox = x + w * parseFloat(it.x) / 100, oy = y + h * 0.22 + w * 0.23, R = w * 0.23;
        g = c.createRadialGradient(ox - R * 0.3, oy - R * 0.3, 0, ox, oy, R);
        g.addColorStop(0, "rgba(255,255,255,.85)"); g.addColorStop(1, "rgba(255,255,255,.15)");
        c.fillStyle = g; c.beginPath(); c.arc(ox, oy, R, 0, 7); c.fill();
        c.fillStyle = it.c; c.beginPath(); c.ellipse(x + w / 2, y + h * 1.08, w * 0.75, h * 0.25, 0, 0, 7); c.fill();
        c.fillStyle = "#fff"; c.font = `800 ${w * 0.11}px "Segoe UI",sans-serif`; c.textBaseline = "alphabetic";
        H.wrap(c, it.t.toUpperCase(), x + w * 0.08, y + h * 0.93, w * 0.84, w * 0.115, true);
      }
      c.restore();
    },
    framedCover(c, x, y, w, h, k, S) {
      c.fillStyle = "#d8dfe7"; H.rr(c, x - 5 * S, y - 5 * S, w + 10 * S, h + 10 * S, 16 * S); c.fill();
      H.cover(c, x, y, w, h, k, 12 * S);
    },
    wrap(c, s, x, y, mw, lh, up, maxLines = 4) {
      const ws = s.split(" "), ls = [];
      let l = "";
      for (const w of ws) { const t = l ? l + " " + w : w; if (c.measureText(t).width > mw && l) { ls.push(l); l = w; } else l = t; }
      ls.push(l);
      if (ls.length > maxLines) { ls.length = maxLines; ls[maxLines - 1] += "…"; }
      if (up) y -= (ls.length - 1) * lh;
      ls.forEach((t, i) => c.fillText(t, x, y + i * lh));
      return ls.length;
    },
    // Shrinks the font until s fits in mw, then ellipsises if it still doesn't.
    fit(c, s, mw, px, font, minPx = 12) {
      let p = px;
      do { c.font = font(p); p -= 2; } while (c.measureText(s).width > mw && p > minPx);
      if (c.measureText(s).width <= mw) return s;
      while (s.length > 1 && c.measureText(s + "…").width > mw) s = s.slice(0, -1);
      return s + "…";
    },
  };

  // What goes on the card.
  function cardData() {
    const n = D.numbers, k = D.koushin;
    const d = { stats: [], rows: [], covers: [], coversLabel: "", scores: false };
    if (n && n.hours && n.hours.value >= 1) d.big = { v: fmt(n.hours.value), label: "HOURS OF ANIME" }; // the footer says some numbers are estimates
    else if (k && k.hours >= 1) d.big = { v: hrs(k.hours), label: "HOURS OF ANIME" };
    if (n) {
      if (n.episodes) d.stats.push([fmt(n.episodes.value), "EPISODES"]);
      if (n.anime) d.stats.push([fmt(n.anime.value), "ANIME"]);
      if (n.chapters && n.chapters.value > 0) d.stats.push([fmt(n.chapters.value), "CHAPTERS"]);
    } else if (k) {
      d.stats.push([fmt(k.episodes), "EPISODES"], [fmt(k.shows), "ANIME"], [fmt(k.days), "DAYS"]);
    }
    const pick = (list) => (list || []).filter((x) => shareable(x.media)).slice(0, 5);
    if (D.rated && pick(D.rated.items).length >= 3) { d.covers = pick(D.rated.items); d.coversLabel = "MY TOP 5"; d.scores = true; }
    else if (D.top) { d.covers = pick(D.top.items); d.coversLabel = "MOST WATCHED"; }
    else if (k && k.top) { d.covers = pick(k.top); d.coversLabel = "MOST PLAYED"; }
    const row = (label, v) => { if (v) d.rows.push([label, v]); };
    const watched = D.top && pick(D.top.items)[0];
    if (d.scores && watched) row("MOST WATCHED", media(watched.media).title);
    const g = D.genres && D.genres.items[0].name, fav = D.favGenre && D.favGenre.name;
    if (g && fav && g !== fav) { row("TOP GENRE", g); row("FAVOURITE GENRE", fav); } else row("TOP GENRE", g || fav);
    if (D.personality && MODE === "full") row("PERSONALITY", D.personality.main.name);
    if (k && k.theme && shareable(k.theme.media)) row("MOST-PLAYED OPENING", k.theme.song + (k.theme.artist ? " - " + k.theme.artist : ""));
    const manga = D.manga && pick(D.manga.top)[0];
    if (manga) row("TOP MANGA", media(manga.media).title);
    if (D.people && D.people.studio) row("STUDIO", D.people.studio.name);
    return d;
  }

  // opt.t: chrome time in seconds (the GIF moves it); opt.avatar: a frame
  // of an animated profile picture.
  function card(c, w, hh, opt = {}) {
    const sq = w === hh, S = w / 1080, d = cardData();
    c.fillStyle = "#07080b"; c.fillRect(0, 0, w, hh);
    if (gl) {
      const keep = [cv.width, cv.height, M3.slice(), K, MF, MT];
      cv.width = w / 2; cv.height = hh / 2; gl.viewport(0, 0, cv.width, cv.height);
      MF = MT = sq ? [0.86, 0.2, 0.34] : [0.95, 0.22, 0.19]; K = 0;
      draw(opt.t != null ? t0 + opt.t * 1000 : performance.now());
      c.drawImage(cv, 0, 0, w, hh);
      [cv.width, cv.height, M3, K, MF, MT] = keep;
      gl.viewport(0, 0, cv.width, cv.height); draw(performance.now());
    } else {
      const g = c.createRadialGradient(w * 0.8, hh * 0.15, 0, w * 0.8, hh * 0.15, w * 0.5);
      ["#ffffff", "#9aa5b1", "#1a1f27", "#d8e0e8", "#07080b"].forEach((s, i) => g.addColorStop(i / 4, s));
      c.fillStyle = g; c.fillRect(0, 0, w, hh);
    }
    const chrome = (y0, y1) => { const g = c.createLinearGradient(0, y0, 0, y1); [["#fff", 0], ["#dfe6ee", 0.26], ["#7c8794", 0.45], ["#161b23", 0.5], ["#8d99a8", 0.6], ["#f3f7fb", 0.8], ["#aeb8c3", 1]].forEach(([s, o]) => g.addColorStop(o, s)); return g; };
    const label = (s, x, y, px = 24) => { c.fillStyle = "#8e99a6"; c.font = `600 ${px * S}px Bahnschrift,sans-serif`; c.letterSpacing = 4 * S + "px"; c.fillText(s, x, y); c.letterSpacing = "0px"; };
    const value = (s, x, y, mw, px = 42) => { c.fillStyle = "#f1f4f8"; const t = H.fit(c, s, mw, px * S, (p) => `600 ${p}px "Segoe UI",sans-serif`, 26 * S); c.fillText(t, x, y); };
    c.textBaseline = "alphabetic";
    const X = 64 * S;

    // Header: picture and name (optional), then the title. A soft shadow
    // keeps it readable over the bright chrome.
    c.shadowColor = "rgba(0,0,0,.75)"; c.shadowBlur = 22 * S;
    const u = D.user, avI = u && cardOpts.pic && IMG[u.avatar], av = avI && (opt.avatar || avI.im), name = u && cardOpts.name ? u.name : null;
    let hx = X;
    if (av) {
      const r = 56 * S, cx = X + r, cy = 70 * S + r;
      c.save(); c.beginPath(); c.arc(cx, cy, r, 0, 7); c.clip();
      const iw = av.naturalWidth || av.width, ih = av.naturalHeight || av.height, s = Math.max((2 * r) / iw, (2 * r) / ih);
      c.drawImage(av, cx - (iw * s) / 2, cy - (ih * s) / 2, iw * s, ih * s); c.restore();
      c.strokeStyle = "#dfe6ee"; c.lineWidth = 4 * S; c.beginPath(); c.arc(cx, cy, r + 3 * S, 0, 7); c.stroke();
      hx = X + 2 * r + 28 * S;
    }
    const titleY = name ? 112 * S : 104 * S;
    c.fillStyle = "#e9eef4"; c.font = `600 ${28 * S}px Bahnschrift,sans-serif`; c.letterSpacing = 8 * S + "px";
    c.fillText("KOUSHIN WRAPPED " + D.year, hx, av || name ? titleY : 96 * S); c.letterSpacing = "0px";
    if (name) { c.fillStyle = "#fff"; const t = H.fit(c, name, w - hx - X - (sq ? 0 : 200 * S), 52 * S, (p) => `700 ${p}px "Segoe UI",sans-serif`); c.fillText(t, hx, titleY + 60 * S); }

    // The big number.
    c.shadowBlur = 30 * S;
    let y = sq ? 400 * S : 470 * S;
    if (d.big) {
      c.fontStretch = "condensed";
      H.fit(c, d.big.v, (sq ? 520 : 900) * S, (sq ? 240 : 290) * S, (p) => `700 ${p}px Bahnschrift,sans-serif`);
      c.fillStyle = chrome(y - 220 * S, y); c.fillText(d.big.v, X - 6 * S, y);
      c.fillStyle = "#cfd7df"; c.font = `300 ${40 * S}px Bahnschrift,sans-serif`; c.letterSpacing = 10 * S + "px";
      c.fillText(d.big.label, X, y + 62 * S); c.letterSpacing = "0px"; c.fontStretch = "normal";
    }

    c.shadowBlur = 18 * S;
    if (sq) {
      // Square: stats line, rows on the left, the #1 cover on the right.
      if (d.stats.length) { c.fillStyle = "#cfd7df"; c.font = `500 ${30 * S}px "Segoe UI",sans-serif`; c.fillText(d.stats.map((s) => `${s[0]} ${s[1].toLowerCase()}`).join(" · "), X, y + 120 * S); }
      c.shadowBlur = 0; c.shadowColor = "transparent";
      c.fillStyle = "rgba(7,8,11,.55)"; c.fillRect(0, 560 * S, w, hh - 560 * S);
      d.rows.slice(0, 4).forEach((r, i) => { label(r[0], X, (620 + i * 104) * S, 20); value(r[1], X, (662 + i * 104) * S, 560 * S, 36); });
      if (d.covers[0]) { const cw = 290 * S; H.framedCover(c, w - cw - 70 * S, 600 * S, cw, cw * 1.5 * 0.9, d.covers[0].media, S); }
    } else {
      // Story: stats, top 5 covers, two columns of facts, months.
      c.shadowBlur = 0; c.shadowColor = "transparent";
      c.fillStyle = "rgba(7,8,11,.62)"; c.fillRect(0, 585 * S, w, hh - 585 * S);
      if (d.stats.length) {
        const colW = (w - 2 * X) / Math.max(3, d.stats.length);
        d.stats.forEach((s, i) => {
          c.fillStyle = "#f1f4f8"; c.font = `700 ${62 * S}px Bahnschrift,sans-serif`; c.fillText(s[0], X + i * colW, 650 * S);
          label(s[1], X + i * colW, 690 * S, 22);
        });
      }
      if (d.covers.length) {
        label(d.coversLabel, X, 830 * S);
        const n = 5, gap = 22 * S, cw = (w - 2 * X - (n - 1) * gap) / n, chh = cw * 1.5;
        d.covers.forEach((it, i) => {
          const x = X + i * (cw + gap), cy = 860 * S;
          H.framedCover(c, x, cy, cw, chh, it.media, S);
          c.fillStyle = "#fff"; c.font = `700 ${34 * S}px Bahnschrift,sans-serif`;
          c.fillText(String(i + 1), x + 4 * S, cy + chh + 50 * S);
          if (d.scores) { c.fillStyle = "#b9c3ce"; c.font = `600 ${30 * S}px Bahnschrift,sans-serif`; const t = scoreTxt(it); c.fillText(t, x + cw - c.measureText(t).width - 4 * S, cy + chh + 50 * S); }
        });
      }
      const top = 1240 * S, colW = (w - 2 * X - 40 * S) / 2;
      d.rows.slice(0, 6).forEach((r, i) => {
        const x = X + (i % 2) * (colW + 40 * S), yy = top + Math.floor(i / 2) * 120 * S;
        label(r[0], x, yy, 20); value(r[1], x, yy + 46 * S, colW, 36);
      });
      const m = D.months;
      if (m) {
        const max = Math.max(...m.values, 1), gap = 12 * S, bw = (w - 2 * X - 11 * gap) / 12, base = 1770 * S;
        label("MONTH BY MONTH", X, 1615 * S, 20);
        c.font = `600 ${19 * S}px Bahnschrift,sans-serif`; c.textAlign = "center";
        m.values.forEach((v, i) => {
          const bh = Math.max(4 * S, (v / max) * 115 * S), x = X + i * (bw + gap);
          c.fillStyle = i === m.best ? "#f4f7fa" : "#5b6571"; H.rr(c, x, base - bh, bw, bh, 6 * S); c.fill();
          c.fillStyle = i === m.best ? "#f4f7fa" : "#8e99a6"; c.fillText(MONTHS[i].slice(0, 3).toUpperCase(), x + bw / 2, base + 34 * S);
        });
        c.textAlign = "left";
      }
    }
    c.fillStyle = "#6f7a86"; c.font = `500 ${22 * S}px "Segoe UI",sans-serif`;
    c.fillText("made with Koushin" + (D.numbers ? " · some numbers are estimates" : ""), X, hh - 48 * S);
  }

  // ----------------------------------------------------- the animated card
  // The frames of an animated AniList profile picture, with their own
  // timing (browsers with ImageDecoder; elsewhere the GIF uses the still
  // picture). Frame times are whole milliseconds from the start of a loop.
  async function avatarFrames() {
    const u = D.user, a = u && cardOpts.pic && IMG[u.avatar];
    if (!a || !a.blob || a.blob.type !== "image/gif" || !("ImageDecoder" in window)) return null;
    try {
      const dec = new ImageDecoder({ data: await a.blob.arrayBuffer(), type: "image/gif" });
      await dec.tracks.ready;
      const n = Math.min(dec.tracks.selectedTrack.frameCount, 500);
      if (n < 2) { dec.close(); return null; }
      const frames = [];
      let at = 0;
      for (let i = 0; i < n; i++) {
        const { image } = await dec.decode({ frameIndex: i });
        frames.push({ at, im: await createImageBitmap(image) });
        // Like browsers do: delays under 20 ms play as 100 ms.
        let d = Math.round((image.duration || 0) / 1000);
        if (d < 20) d = 100;
        at += d;
        image.close();
      }
      dec.close();
      return { frames, total: at };
    } catch (_) { return null; }
  }

  // Makes the story card as a looping GIF. The chrome drifts back and forth
  // once per GIF loop; an animated profile picture plays at its own speed,
  // a few times per GIF loop, so both loop together without a jump.
  async function makeGif() {
    const W = 540, Hh = 960, TICK = 100; // the chrome moves every 100 ms
    const c = doc.createElement("canvas");
    c.width = W; c.height = Hh;
    const x = c.getContext("2d", { willReadFrequently: true });
    const av = await avatarFrames();
    let L = 3200;
    const times = new Set();
    if (av) {
      // Play the picture's loop enough times for about 4 s, at most 12 s.
      const k = Math.max(1, Math.min(Math.ceil(4000 / av.total), Math.floor(12000 / av.total)));
      L = av.total * k;
      for (let j = 0; j < k; j++) for (const f of av.frames) times.add(j * av.total + f.at);
    }
    for (let t = 0; t < L; t += TICK) times.add(t);
    // GIF delays are in 10 ms steps, and anything under 20 ms is slowed
    // down by browsers: merge changes closer than that.
    const stamps = [...times].sort((a, b) => a - b).filter((t, i, a) => i === 0 || t - a[i - 1] >= 20);
    const frame = (ms) => {
      let avatar = null;
      if (av) { const at = ms % av.total; for (const f of av.frames) { if (f.at <= at) avatar = f.im; else break; } }
      const tick = Math.floor(ms / TICK) * TICK;
      card(x, W, Hh, { t: 8 + 1.6 * Math.sin((2 * Math.PI * tick) / L), avatar });
      return x.getImageData(0, 0, W, Hh).data;
    };
    try {
      const gif = GifWriter(W, Hh, [frame(0), frame(L / 4), frame((3 * L) / 4)]);
      let doneCs = 0;
      for (let i = 0; i < stamps.length; i++) {
        const endCs = Math.round((i + 1 < stamps.length ? stamps[i + 1] : L) / 10);
        const delay = Math.max(2, endCs - doneCs);
        doneCs += delay;
        gif.add(frame(stamps[i]), delay);
        if (i % 4 === 3) await new Promise((r) => setTimeout(r, 0));
      }
      return new Blob([gif.finish()], { type: "image/gif" });
    } finally {
      if (av) av.frames.forEach((f) => f.im.close());
      if (gl) { gl.viewport(0, 0, cv.width, cv.height); draw(performance.now()); }
    }
  }

  // One GIF per set of card options, made once and reused by the summary
  // page's preview and the download.
  let gifJob = null;
  function cardGif() {
    const key = JSON.stringify(cardOpts);
    if (!gifJob || gifJob.key !== key) {
      const job = { key, url: null };
      job.blob = makeGif().then((b) => { job.url = URL.createObjectURL(b); return b; });
      if (gifJob && gifJob.url) URL.revokeObjectURL(gifJob.url);
      gifJob = job;
    }
    return gifJob;
  }

  // Shows the GIF in place of the still card on the summary page.
  async function previewGif(pgEl) {
    const img = pgEl.querySelector("img.card"), still = pgEl.querySelector("canvas.card");
    if (!img || (P && P.rm)) return;
    const job = cardGif();
    try { await job.blob; } catch (_) { return; }
    if (job !== gifJob) return; // the options changed meanwhile
    img.src = job.url;
    img.hidden = false;
    still.hidden = true;
  }

  let gifBusy = false;
  async function saveGif(btn) {
    if (gifBusy) return;
    gifBusy = true;
    const label = btn ? btn.textContent : "";
    const job = cardGif();
    if (btn && !job.url) { btn.textContent = "Making your GIF…"; btn.disabled = true; }
    try {
      await job.blob;
      const a = doc.createElement("a");
      a.href = job.url;
      a.download = `koushin-wrapped-${D.year}.gif`;
      a.click();
      ev("save-gif");
    } finally {
      gifBusy = false;
      if (btn) { btn.textContent = label; btn.disabled = false; }
    }
  }

  // --------------------------------------------------------------- start
  async function main() {
    const fail = (msg) => { $("#genText").textContent = msg; $(".ring").style.display = "none"; };
    let r;
    try { r = await api("/api/data"); } catch (_) { fail("Koushin isn't running any more. Open Wrapped again from the tray."); return; }
    if (!r.ok) { fail(r.status === 403 ? "This link has expired. Open Wrapped again from the tray." : "Your Wrapped couldn't be opened."); return; }
    // Plain hyphens everywhere, also in titles.
    D = JSON.parse((await r.text()).replace(/[\u2012-\u2015\u2212]/g, "-"));
    M = D.media || {};
    D.games = D.games || {};
    doc.title = `Koushin Wrapped ${D.year}`;
    $("#brand").textContent = `Koushin Wrapped ${D.year}`;
    $("#startYear").textContent = D.year;
    $("#menuTitle").textContent = `Paused · Koushin Wrapped ${D.year}`;
    stage.setAttribute("aria-label", `Koushin Wrapped ${D.year}`);

    // Every image first, so no page ever waits for one.
    const keys = new Set();
    for (const m of Object.values(M)) if (m.cover) keys.add(m.cover);
    const p = D.people && D.people.voiceActor;
    if (p) { keys.add(p.image); p.characters.forEach((c) => keys.add(c.image)); }
    if (D.koushin && D.koushin.theme) keys.add(D.koushin.theme.image);
    if (D.user) keys.add(D.user.avatar);
    if (D.crew) [D.crew.director, D.crew.composer].forEach((c) => c && keys.add(c.image));
    const v = D.games.sameVoice;
    if (v) { keys.add(v.image); [v.clue, ...v.options].forEach((c) => keys.add(c.image)); }
    keys.delete(undefined); keys.delete("");
    await Promise.all([...keys].map(loadImg).concat(loadSound()));

    MODE = D.numbers ? "full" : "koushin";
    const { mode, pages } = lineup();
    MODE = mode;
    const box = $("#pages");
    pages.filter(Boolean).forEach((s) => box.append(s));
    stage.dataset.mode = mode;
    P = WrappedPlayer({
      year: D.year, exitMs: 520, ambient,
      drawCard: mode === "prologue" ? null : card,
      saveGif: mode === "prologue" || !window.GifWriter ? null : saveGif,
      init(a) { P = a; },
      onEnter(pgEl) {
        target(pgEl);
        soundEnter(pgEl);
        const c = pgEl.querySelector("canvas.card");
        if (c && !c.dataset.drawn) { c.dataset.drawn = 1; card(c.getContext("2d"), c.width, c.height); }
        if (c && window.GifWriter) previewGif(pgEl);
        if (P && P.rm) return;
        sheen.animate([{ opacity: 0, transform: "translateX(-120%) skewX(-18deg)" }, { opacity: 1, offset: 0.3 }, { opacity: 0, transform: "translateX(260%) skewX(-18deg)" }], { duration: 1000, easing: "cubic-bezier(.3,.6,.3,1)" });
      },
      onStart() { K = 1; ev("start"); },
      onPaused: soundPaused,
      onFinish() { ev("finished"); },
      onSave(sq) { ev(sq ? "save-square" : "save"); },
      onReplay() { resets.forEach((f) => f()); ev("replay"); },
    });
    if (gl) size();
  }
  main();
})();
