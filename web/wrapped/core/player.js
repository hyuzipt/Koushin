/* Koushin Wrapped: the stories player shared by every year.
 *
 * A year's page builds its <section class="pg"> pages, then calls
 * WrappedPlayer(D) with its hooks. The player owns navigation, the progress
 * bars and timer, pausing, reduced motion, the menu, games and saving.
 *
 * Controls: tap the right 70% / → / PageDown = next; tap the left 30% / ← /
 * PageUp = back; Space, P, the pause button or holding = pause; Esc = menu;
 * Home / End = first / last page. Going to another page always resumes.
 * Games stop the timer until answered, and nothing goes past a game that
 * hasn't been played yet (after a replay they can be skipped).
 *
 * Nothing here talks to the network except through the hooks; images are
 * drawn and saved locally.
 */
window.WrappedPlayer = (D) => {
  "use strict";
  const doc = document, html = doc.documentElement;
  const $ = (s, r = doc) => r.querySelector(s), $$ = (s, r = doc) => [...r.querySelectorAll(s)];
  const stage = $("#stage"), pages = $$(".pg", stage), N = pages.length;
  const bars = $("#bars"), start = $("#start"), live = $("#live"), menu = $("#menu"), pauseBtn = $("#pauseBtn");
  const why = new Set(), outT = new Map(), played = new Set();
  let cur = -1, anim = null, started = false, rm = false, finished = false;

  // Progress bars and the "jump to page" list.
  const jump = $("#jump");
  pages.forEach((p, i) => {
    const s = doc.createElement("i");
    s.append(doc.createElement("b"));
    bars.append(s);
    p.setAttribute("role", "group");
    p.setAttribute("aria-roledescription", "page");
    p.setAttribute("aria-label", `Page ${i + 1} of ${N}: ${p.dataset.name}`);
    const b = doc.createElement("button");
    b.type = "button";
    b.textContent = `${i + 1}. ${p.dataset.name}`;
    b.onclick = () => { menu.close(); if (!started) begin(); go(i, i >= cur ? 1 : -1); };
    jump.append(b);
  });
  const segs = [...bars.children];
  ["l", "r"].forEach((k) => { const e = doc.createElement("i"); e.className = "edge " + k; stage.append(e); });

  // Pausing: any reason in `why` pauses (hold, menu, hidden tab, button).
  const paused = () => why.size > 0;
  function upd() {
    const p = paused();
    stage.classList.toggle("paused", p);
    pauseBtn.setAttribute("aria-label", p ? "Resume" : "Pause");
    if (anim) p ? anim.pause() : anim.play();
    if (D.onPaused) D.onPaused(p);
    if (D.ambient) (p || rm) ? D.ambient.stop() : D.ambient.start();
  }
  const hold = (r, on) => { on ? why.add(r) : why.delete(r); upd(); };

  // Reduced motion follows Windows ("Animation effects" off) unless changed
  // in the menu; the choice lasts for this visit only.
  const mq = matchMedia("(prefers-reduced-motion: reduce)");
  function setRM(v) { rm = v; html.classList.toggle("rm", v); $("#rmT").checked = v; D.onRM && D.onRM(v); upd(); }
  mq.addEventListener("change", (e) => setRM(e.matches));

  // A game that hasn't been played yet keeps you on its page.
  const locked = (p) => !!p && !!p.dataset.game && !p.dataset.done && !played.has(p);
  function nudge() {
    const p = pages[cur];
    live.textContent = "";
    live.textContent = "Play the game to go on.";
    const ask = $(".ask", p), brow = $(".eyebrow", p);
    if (brow) brow.animate([{ color: "#fff" }, { color: "#fff", offset: 0.6 }, {}], { duration: 1400 });
    if (ask && !rm) ask.animate([0, -0.35, 0.35, -0.2, 0.2, 0].map((x) => ({ transform: `translateX(${x}em)` })), { duration: 420, easing: "ease-out" });
  }

  // The page timer is a Web Animation on the bar: compositor-driven and pausable.
  function timer() {
    if (anim) { anim.cancel(); anim = null; }
    const p = pages[cur], s = segs[cur];
    stage.classList.toggle("noNext", locked(p) || cur === N - 1); // hides the arrow
    if (p.dataset.game && !p.dataset.done) { s.classList.add("wait"); return; }
    s.classList.remove("wait");
    anim = s.firstChild.animate([{ transform: "scaleX(0)" }, { transform: "scaleX(1)" }], { duration: (+p.dataset.d || 6) * 1e3, fill: "forwards" });
    anim.onfinish = () => { if (cur < N - 1) go(cur + 1, 1); };
    if (paused()) anim.pause();
  }

  // A page with data-linger (the summary card) stays once you use it.
  function linger() {
    const p = pages[cur];
    if (!p || !p.dataset.linger || !anim) return;
    anim.cancel(); anim = null;
    segs[cur].className = "done";
  }
  stage.addEventListener("click", (e) => { if (pages[cur] && pages[cur].contains(e.target) && e.target.closest("button,input,label")) linger(); });

  // Count-up numbers (text only; screen readers get the final value).
  function counts(p) {
    $$("[data-count]", p).forEach((el) => {
      const to = +el.dataset.count, dec = +el.dataset.dec || 0;
      const f = (v) => v.toLocaleString("en-US", { minimumFractionDigits: dec, maximumFractionDigits: dec });
      if (rm) { el.textContent = f(to); return; }
      const T = +el.dataset.ms || 1600, t0 = performance.now() + (+el.dataset.delay || 0);
      let last = "";
      const tick = (now) => {
        if (pages[cur] !== p) { el.textContent = f(to); return; }
        const k = Math.min(1, Math.max(0, (now - t0) / T));
        const v = k >= 1 ? to : to * (1 - Math.pow(2, -10 * k)) / (1 - Math.pow(2, -10));
        const s = f(dec ? Math.round(v * 10 ** dec) / 10 ** dec : Math.round(v));
        if (s !== last) { el.textContent = s; last = s; }
        if (k < 1) requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });
  }

  function go(n, d) {
    if (n < 0 || n >= N || n === cur) return;
    for (let i = Math.max(cur, 0); i < n; i++) {
      if (!locked(pages[i])) continue;
      if (i === cur) { nudge(); return; }
      n = i; // jumping ahead stops at the first game you haven't played
    }
    // Moving to another page resumes: a paused page would never animate in.
    if (why.has("user") || why.has("hold")) { why.delete("user"); why.delete("hold"); upd(); }
    const a = pages[cur], b = pages[n];
    stage.dataset.dir = d > 0 ? "f" : "b";
    if (a) {
      a.dataset.st = "out";
      clearTimeout(outT.get(a));
      outT.set(a, setTimeout(() => { if (a.dataset.st === "out") delete a.dataset.st; }, rm ? 260 : D.exitMs || 700));
    }
    clearTimeout(outT.get(b));
    b.dataset.st = "in";
    cur = n;
    segs.forEach((s, i) => { s.className = i < n ? "done" : i === n ? "on" : ""; });
    timer();
    live.textContent = b.getAttribute("aria-label");
    counts(b);
    D.onEnter && D.onEnter(b, n, d);
    if ((n === N - 1 || b.dataset.linger) && !finished) { finished = true; D.onFinish && D.onFinish(); }
  }
  const next = () => go(cur + 1, 1);
  const prev = () => { if (cur > 0) go(cur - 1, -1); else timer(); };

  // Full screen: asked for when Wrapped starts (it needs the click or key
  // press that starts it); F switches it on and off.
  function fullscreen(on) {
    const el = doc.documentElement;
    if (on && !doc.fullscreenElement && el.requestFullscreen) el.requestFullscreen({ navigationUI: "hide" }).catch(() => {});
    else if (!on && doc.fullscreenElement) doc.exitFullscreen().catch(() => {});
  }

  function begin() {
    if (started) return;
    started = true;
    fullscreen(true);
    stage.classList.add("started");
    start.dataset.st = "out";
    setTimeout(() => { start.style.display = "none"; }, rm ? 300 : D.exitMs || 700);
    D.onStart && D.onStart();
    upd();
    go(0, 1);
  }

  // Pointer: tap = next/back, hold = pause.
  let pd = 0, ht = 0, held = false;
  stage.addEventListener("pointerdown", (e) => {
    if (e.button || e.target.closest("button,a,dialog,input,label,.noTap")) return;
    if (!started) { begin(); return; }
    pd = 1; held = false;
    ht = setTimeout(() => { held = true; hold("hold", true); }, 220);
  });
  const up = (e) => {
    if (!pd) return;
    pd = 0; clearTimeout(ht);
    if (held) { hold("hold", false); return; }
    if (e.type === "pointercancel") return;
    const r = stage.getBoundingClientRect();
    (e.clientX - r.left < r.width * 0.3) ? prev() : next();
  };
  addEventListener("pointerup", up);
  addEventListener("pointercancel", up);

  // Keyboard.
  addEventListener("keydown", (e) => {
    if (menu.open || e.ctrlKey || e.altKey || e.metaKey) return;
    const k = e.key, t = e.target, onBtn = t.closest && t.closest("button"), onInput = t.closest && t.closest("input");
    if (!started) {
      if ((k === "Enter" || k === " ") && !onBtn) { e.preventDefault(); begin(); } else if (k === "Escape") openMenu();
      return;
    }
    if (onInput && k !== "Escape") return; // a game slider uses the arrows
    if (k === "ArrowRight" || k === "PageDown") { e.preventDefault(); next(); }
    else if (k === "ArrowLeft" || k === "PageUp") { e.preventDefault(); prev(); }
    else if (k === "Escape") { e.preventDefault(); openMenu(); }
    else if ((k === " " && !onBtn) || k === "p" || k === "P" || k === "k" || k === "K") { e.preventDefault(); togglePause(); }
    else if (k === "f" || k === "F") fullscreen(!doc.fullscreenElement);
    else if (k === "Home") go(0, -1);
    else if (k === "End") go(N - 1, 1);
  });
  const togglePause = () => hold("user", !why.has("user"));
  pauseBtn.onclick = togglePause;
  $("#menuBtn").onclick = () => openMenu();
  function openMenu() { if (menu.open) return; hold("menu", true); menu.showModal(); }
  menu.addEventListener("close", () => hold("menu", false));
  menu.addEventListener("click", (e) => { if (e.target === menu) menu.close(); });
  $("#rmT").onchange = (e) => setRM(e.target.checked);
  // Switching tab or window pauses, and Wrapped stays paused until you
  // resume it, so you don't miss anything.
  doc.addEventListener("visibilitychange", () => { if (doc.hidden && started) why.add("user"); hold("hidden", doc.hidden); });
  addEventListener("blur", () => { if (started && !why.has("user")) hold("user", true); });

  // Games: a page with data-game waits for answered(page).
  function answered(p) {
    if (p.dataset.done) return;
    p.dataset.done = 1;
    played.add(p);
    p.classList.add("answered");
    if (pages[cur] === p) timer();
  }

  // Save: the share image is drawn locally and downloaded as a PNG.
  function save(sq) {
    const c = doc.createElement("canvas");
    c.width = 1080; c.height = sq ? 1080 : 1920;
    D.drawCard(c.getContext("2d"), c.width, c.height);
    c.toBlob((b) => {
      const a = doc.createElement("a");
      a.href = URL.createObjectURL(b);
      a.download = `koushin-wrapped-${D.year}${sq ? "-square" : ""}.png`;
      a.click();
      setTimeout(() => URL.revokeObjectURL(a.href), 5e3);
    }, "image/png");
    D.onSave && D.onSave(sq);
  }
  doc.addEventListener("click", (e) => {
    const b = e.target.closest("[data-act]");
    if (!b) return;
    const a = b.dataset.act;
    if (a === "save" || a === "square" || a === "gif") linger();
    if ((a === "save" || a === "square") && D.drawCard) save(a === "square");
    else if (a === "gif" && D.saveGif) { menu.open && menu.close(); D.saveGif(b); }
    else if (a === "replay") {
      menu.open && menu.close();
      pages.forEach((p) => { delete p.dataset.done; p.classList.remove("answered"); });
      D.onReplay && D.onReplay();
      if (!started) begin();
      go(0, -1);
      if (cur === 0) timer();
    } else if (a === "close") {
      menu.open && menu.close();
      hold("closed", true);
      const d = doc.createElement("div");
      d.className = "bye";
      d.textContent = "That's a wrap. You can close this tab.";
      doc.body.append(d);
      try { close(); } catch (_) { /* tabs the page didn't open can't be closed */ }
    }
  });
  if (!D.drawCard) $$("[data-act=save],[data-act=square]").forEach((b) => b.remove());
  // Without GIFs, the main save button saves the still image instead.
  if (!D.saveGif) $$("[data-act=gif]").forEach((b) => { if (b.closest("dialog")) b.remove(); else b.dataset.act = "save"; });

  setRM(new URLSearchParams(location.search).has("rm") || mq.matches);
  $("#startBtn").onclick = begin;
  start.classList.add("ready");
  $("#startBtn").focus({ preventScroll: true });
  const api = { go, next, prev, answered, get cur() { return cur; }, get rm() { return rm; }, paused, stage, N };
  D.init && D.init(api);
  window.__wrapped = { ...api, begin, card(sq) { const c = doc.createElement("canvas"); c.width = 1080; c.height = sq ? 1080 : 1920; D.drawCard(c.getContext("2d"), c.width, c.height); return c.toDataURL(); } };
  return api;
};
