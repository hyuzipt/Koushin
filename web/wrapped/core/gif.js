/* A small GIF89a encoder for the animated share card.
 *
 * One 255-colour palette for the whole animation (median cut over a few
 * sample frames), light ordered dithering so the chrome gradients don't
 * band, and frames that only store the pixels that changed (the rest is
 * transparent), so a mostly still card stays small.
 *
 *   const g = GifWriter(w, h, [rgbaSample1, rgbaSample2]);
 *   g.add(rgba, delayCentiseconds); ...
 *   const bytes = g.finish(); // Uint8Array
 */
(() => {
  "use strict";
  const TRANSPARENT = 255;
  const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5].map((v) => (v / 16 - 0.47) * 9);

  // ------------------------------------------------------------ palette
  function box(px) {
    let r0 = 255, g0 = 255, b0 = 255, r1 = 0, g1 = 0, b1 = 0;
    for (let i = 0; i < px.length; i++) {
      const v = px[i], r = v >>> 16, g = (v >>> 8) & 255, b = v & 255;
      if (r < r0) r0 = r; if (r > r1) r1 = r;
      if (g < g0) g0 = g; if (g > g1) g1 = g;
      if (b < b0) b0 = b; if (b > b1) b1 = b;
    }
    const rr = r1 - r0, gr = g1 - g0, br = b1 - b0, range = Math.max(rr, gr, br);
    return { px, ch: range === rr ? 16 : range === gr ? 8 : 0, score: px.length > 1 ? range * Math.sqrt(px.length) : -1 };
  }
  function medianCut(samples, n) {
    const boxes = [box(samples)];
    while (boxes.length < n) {
      let bi = 0;
      for (let i = 1; i < boxes.length; i++) if (boxes[i].score > boxes[bi].score) bi = i;
      const b = boxes[bi];
      if (b.score <= 0) break;
      // Sort by the widest channel: pack it into the top byte and sort numerically.
      const keys = new Uint32Array(b.px.length);
      for (let i = 0; i < keys.length; i++) keys[i] = (((b.px[i] >>> b.ch) & 255) * 16777216) + b.px[i];
      keys.sort();
      for (let i = 0; i < keys.length; i++) keys[i] &= 0xffffff;
      const mid = keys.length >> 1;
      boxes.splice(bi, 1, box(keys.subarray(0, mid)), box(keys.subarray(mid)));
    }
    const pal = new Uint8Array(256 * 3);
    boxes.forEach((b, i) => {
      let r = 0, g = 0, bl = 0;
      for (let j = 0; j < b.px.length; j++) { const v = b.px[j]; r += v >>> 16; g += (v >>> 8) & 255; bl += v & 255; }
      const k = Math.max(1, b.px.length);
      pal[i * 3] = Math.round(r / k); pal[i * 3 + 1] = Math.round(g / k); pal[i * 3 + 2] = Math.round(bl / k);
    });
    return { pal, count: boxes.length };
  }

  // -------------------------------------------------------------- bytes
  function Out() {
    let buf = new Uint8Array(1 << 20), n = 0;
    const grow = (k) => { if (n + k > buf.length) { const b = new Uint8Array(Math.max(buf.length * 2, n + k)); b.set(buf.subarray(0, n)); buf = b; } };
    return {
      byte(v) { grow(1); buf[n++] = v; },
      u16(v) { grow(2); buf[n++] = v & 255; buf[n++] = (v >> 8) & 255; },
      bytes(a) { grow(a.length); buf.set(a, n); n += a.length; },
      str(s) { for (const c of s) this.byte(c.charCodeAt(0)); },
      done() { return buf.slice(0, n); },
    };
  }

  // LZW, as GIF wants it (the code size rules follow the usual encoders).
  const stamp = new Int32Array(4096 * 256), codes = new Int16Array(4096 * 256);
  let gen = 0;
  function lzw(out, px, minCode) {
    out.byte(minCode);
    const block = new Uint8Array(255);
    let bl = 0, acc = 0, nb = 0;
    const flushByte = (v) => { block[bl++] = v; if (bl === 255) { out.byte(255); out.bytes(block); bl = 0; } };
    const emit = (code, size) => { acc |= code << nb; nb += size; while (nb >= 8) { flushByte(acc & 255); acc >>>= 8; nb -= 8; } };
    const clear = 1 << minCode, eoi = clear + 1;
    let size = minCode + 1, next = eoi + 1;
    gen++;
    emit(clear, size);
    let cur = px[0];
    for (let i = 1; i < px.length; i++) {
      const k = px[i], key = (cur << 8) | k;
      if (stamp[key] === gen) { cur = codes[key]; continue; }
      emit(cur, size);
      if (next === 4096) {
        emit(clear, size);
        next = eoi + 1; size = minCode + 1; gen++;
      } else {
        if (next >= 1 << size) size++;
        stamp[key] = gen; codes[key] = next++;
      }
      cur = k;
    }
    emit(cur, size);
    emit(eoi, size);
    if (nb > 0) flushByte(acc & 255);
    if (bl) { out.byte(bl); out.bytes(block.subarray(0, bl)); }
    out.byte(0);
  }

  // ------------------------------------------------------------- writer
  window.GifWriter = function (w, h, samples) {
    // Palette from every 5th pixel of the sample frames.
    const list = [];
    for (const d of samples) for (let i = 0; i < d.length; i += 20) list.push((d[i] << 16) | (d[i + 1] << 8) | d[i + 2]);
    const { pal, count } = medianCut(Uint32Array.from(list), 255);
    const near = new Int16Array(1 << 18).fill(-1);
    const nearest = (r, g, b) => {
      const key = ((r >> 2) << 12) | ((g >> 2) << 6) | (b >> 2);
      let v = near[key];
      if (v >= 0) return v;
      let best = 0, bd = 1e9;
      for (let i = 0; i < count; i++) {
        const dr = pal[i * 3] - r, dg = pal[i * 3 + 1] - g, db = pal[i * 3 + 2] - b, d = dr * dr * 3 + dg * dg * 4 + db * db * 2;
        if (d < bd) { bd = d; best = i; }
      }
      near[key] = best;
      return best;
    };
    const clamp = (v) => (v < 0 ? 0 : v > 255 ? 255 : v | 0);

    const out = Out();
    out.str("GIF89a"); out.u16(w); out.u16(h);
    out.byte(0xf7); out.byte(0); out.byte(0);
    out.bytes(pal);
    out.byte(0x21); out.byte(0xff); out.byte(11); out.str("NETSCAPE2.0"); out.byte(3); out.byte(1); out.u16(0); out.byte(0);

    let prev = null;
    return {
      add(rgba, delay) {
        const idx = new Uint8Array(w * h);
        for (let y = 0, p = 0; y < h; y++) {
          for (let x = 0; x < w; x++, p++) {
            const t = BAYER[((y & 3) << 2) | (x & 3)], q = p * 4;
            idx[p] = nearest(clamp(rgba[q] + t), clamp(rgba[q + 1] + t), clamp(rgba[q + 2] + t));
          }
        }
        // Only what changed since the last frame; the rest stays transparent.
        let x0 = 0, y0 = 0, x1 = w - 1, y1 = h - 1;
        if (prev) {
          x0 = w; y0 = h; x1 = -1; y1 = -1;
          for (let y = 0, p = 0; y < h; y++) for (let x = 0; x < w; x++, p++) {
            if (idx[p] !== prev[p]) { if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y; }
          }
          if (x1 < 0) { x0 = y0 = x1 = y1 = 0; }
        }
        const fw = x1 - x0 + 1, fh = y1 - y0 + 1, px = new Uint8Array(fw * fh);
        for (let y = 0; y < fh; y++) for (let x = 0; x < fw; x++) {
          const p = (y + y0) * w + x + x0;
          px[y * fw + x] = prev && idx[p] === prev[p] ? TRANSPARENT : idx[p];
        }
        out.byte(0x21); out.byte(0xf9); out.byte(4); out.byte((1 << 2) | (prev ? 1 : 0)); out.u16(delay); out.byte(TRANSPARENT); out.byte(0);
        out.byte(0x2c); out.u16(x0); out.u16(y0); out.u16(fw); out.u16(fh); out.byte(0);
        lzw(out, px, 8);
        prev = idx;
      },
      finish() { out.byte(0x3b); return out.done(); },
    };
  };
})();
