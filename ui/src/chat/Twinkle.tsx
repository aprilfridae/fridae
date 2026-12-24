import { useEffect, useRef, useState } from "preact/hooks";
import { BUSY_MS, Pace, onStill } from "../motion";
import { clamp, elapsed, listen, still } from "../util";

type Atom = { c: HTMLCanvasElement; w: number; h: number; variant: "full" | "mini" | "dots"; run: boolean; vis: boolean; drawn: boolean; born: number };
const atoms = new Set<Atom>(), atomByEl = new WeakMap<Element, Atom>();
let visObs: IntersectionObserver | null = null, healFrame = 0, hiddenTimer = 0;
const pace = new Pace(BUSY_MS);

const visible = () => typeof document === "undefined" || document.visibilityState === "visible";
const drawAtom = (a: Atom, t: number) => (a.variant === "mini" ? drawMini(a, t) : a.variant === "dots" ? drawDots(a, t) : draw(a, t));
const mix = (p: number, q: number, w: number) => p + (q - p) * w;

function ensureVisObs(): IntersectionObserver | null {
  if (visObs || typeof IntersectionObserver !== "function") return visObs;
  visObs = new IntersectionObserver((entries) => {
    let woke = false;
    for (const e of entries) { const a = atomByEl.get(e.target); if (a) { a.vis = e.isIntersecting; if (a.vis && (a.run || !a.drawn)) woke = true; } }
    if (woke) wake();
  }, { rootMargin: "64px" });
  return visObs;
}

let ink = { r: 236, g: 236, b: 237, hr: 246, hg: 246, hb: 247, light: false, baseRgb: "rgb(236,236,237)", hotRgb: "rgb(246,246,247)" };
let inkRead = false, glowSprites: { key: string; star: HTMLCanvasElement; core: HTMLCanvasElement; crossH: HTMLCanvasElement } | null = null;
let inkProbe: HTMLSpanElement | null = null, inkCtx: CanvasRenderingContext2D | null = null;

function makeGlow(rad: number, r: number, g: number, b: number, stops: [number, number][]): HTMLCanvasElement {
  const s = Math.ceil(rad * 2) + 2, cv = document.createElement("canvas");
  cv.width = cv.height = s;
  const ctx = cv.getContext("2d")!, c = s / 2, gr = ctx.createRadialGradient(c, c, 0, c, c, rad);
  for (const [off, al] of stops) gr.addColorStop(off, `rgba(${r},${g},${b},${al})`);
  ctx.fillStyle = gr; ctx.beginPath(); ctx.arc(c, c, rad, 0, Math.PI * 2); ctx.fill();
  return cv;
}
function makeCrossH(hotRgb: string, r: number, g: number, b: number, peak: number): HTMLCanvasElement {
  const cv = document.createElement("canvas"); cv.width = 128; cv.height = 4;
  const ctx = cv.getContext("2d")!, gr = ctx.createLinearGradient(0, 2, 128, 2);
  gr.addColorStop(0, `rgba(${r},${g},${b},0)`);
  gr.addColorStop(0.5, hotRgb.replace("rgb(", "rgba(").replace(")", `,${peak})`));
  gr.addColorStop(1, `rgba(${r},${g},${b},0)`);
  ctx.fillStyle = gr; ctx.fillRect(0, 0, 128, 4);
  return cv;
}
function ensureGlows() {
  const key = `${ink.r},${ink.g},${ink.b},${ink.light ? 1 : 0}`;
  if (glowSprites?.key === key) return glowSprites;
  const haze = ink.light ? 0.35 : 1;
  return (glowSprites = {
    key,
    star: makeGlow(32, ink.r, ink.g, ink.b, [[0, 0.5 * haze], [1, 0]]),
    core: makeGlow(48, ink.r, ink.g, ink.b, [[0, 0.7 * haze], [0.4, 0.22 * haze], [1, 0]]),
    crossH: makeCrossH(ink.hotRgb, ink.hr, ink.hg, ink.hb, ink.light ? 0.7 : 0.8),
  });
}

function resolveAccentRgb(light: boolean): [number, number, number] {
  const fb: [number, number, number] = light ? [39, 39, 42] : [236, 236, 237], fbRgb = `rgb(${fb[0]}, ${fb[1]}, ${fb[2]})`;
  if (!inkProbe?.isConnected) {
    inkProbe = document.createElement("span");
    inkProbe.setAttribute("aria-hidden", "true");
    inkProbe.style.cssText = "position:fixed;width:0;height:0;overflow:hidden;visibility:hidden;pointer-events:none;";
    (document.body || document.documentElement).appendChild(inkProbe);
  }
  inkProbe.style.color = fbRgb; inkProbe.style.color = `var(--accent, ${fbRgb})`;
  const resolved = getComputedStyle(inkProbe).color.trim();
  if (!resolved) return fb;
  const rgbm = /^rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)/i.exec(resolved);
  if (rgbm) return [Math.round(+rgbm[1]), Math.round(+rgbm[2]), Math.round(+rgbm[3])];
  const srgbm = /^color\(\s*srgb\s+([\d.eE+-]+)\s+([\d.eE+-]+)\s+([\d.eE+-]+)/i.exec(resolved);
  if (srgbm) { const c = (v: string) => clamp(Math.round(parseFloat(v) * 255), 0, 255); return [c(srgbm[1]), c(srgbm[2]), c(srgbm[3])]; }
  if (!inkCtx) { const cv = document.createElement("canvas"); cv.width = cv.height = 1; inkCtx = cv.getContext("2d", { willReadFrequently: true }); }
  if (!inkCtx) return fb;
  inkCtx.clearRect(0, 0, 1, 1); inkCtx.fillStyle = fbRgb; inkCtx.fillStyle = resolved; inkCtx.fillRect(0, 0, 1, 1);
  const d = inkCtx.getImageData(0, 0, 1, 1).data;
  return d[3] > 0 ? [d[0], d[1], d[2]] : fb;
}

function readInk() {
  const light = document.documentElement.dataset.appearance === "light", [r, g, b] = resolveAccentRgb(light);
  const hot = (v: number) => (light ? v : Math.round(v + (255 - v) * 0.45)), hr = hot(r), hg = hot(g), hb = hot(b);
  ink = { r, g, b, hr, hg, hb, light, baseRgb: `rgb(${r},${g},${b})`, hotRgb: `rgb(${hr},${hg},${hb})` };
  inkRead = true; glowSprites = null;
  atoms.forEach((a) => { a.drawn = false; });
  if (!pace.on) atoms.forEach((a) => { if (a.vis && a.c.isConnected) drawAtom(a, performance.now() / 1000); });
}

if (typeof window !== "undefined") {
  window.addEventListener("themechange", readInk);
  document.addEventListener("visibilitychange", () => { if (visible()) { healAtoms(); wake(); } });
  window.addEventListener("resize", scheduleHeal, { passive: true });
  onStill(() => { atoms.forEach((a) => { a.drawn = false; }); healAtoms(); if (lit.size) wake(); });
}

function prepCanvas(a: Atom, cw: number, ch: number) {
  if (!inkRead) readInk();
  const pr = Math.min(2, window.devicePixelRatio || 1), pw = Math.round(cw * pr), ph = Math.round(ch * pr);
  if (a.c.width !== pw || a.c.height !== ph) { a.c.width = pw; a.c.height = ph; }
  const g = a.c.getContext("2d");
  if (!g) return null;
  g.setTransform(pw / cw, 0, 0, ph / ch, 0, 0); g.clearRect(0, 0, cw, ch);
  g.globalCompositeOperation = ink.light ? "source-over" : "lighter";
  g.lineCap = g.lineJoin = "round"; g.strokeStyle = ink.baseRgb; g.fillStyle = ink.hotRgb;
  return { g, sprites: ensureGlows() };
}

function drawStar(g: CanvasRenderingContext2D, sprite: HTMLCanvasElement, x: number, y: number, rad: number, glowMul: number) {
  const gr = rad * glowMul;
  g.drawImage(sprite, x - gr, y - gr, gr * 2, gr * 2);
  g.beginPath(); g.arc(x, y, rad, 0, Math.PI * 2); g.fill();
}

const ATOM = 0, DOTS = 1, CUBE = 2, HELIX = 3, MOVE = 0.7;
const LOOK = [{ core: 1, trail: 1 }, { core: 0, trail: 0.15 }, { core: 0, trail: 0.35 }, { core: 0, trail: 0.45 }];
const PLAN: [number, number][] = [[ATOM, 3.6], [DOTS, 3.0], [ATOM, 3.6], [CUBE, 3.4], [ATOM, 3.6], [HELIX, 3.4]];
const LOOP = PLAN.reduce((n, p) => n + p[1] + MOVE, 0);

function bezier(x1: number, y1: number, x2: number, y2: number) {
  const at = (p: number, q: number, t: number) => 3 * p * t * (1 - t) * (1 - t) + 3 * q * t * t * (1 - t) + t * t * t;
  return (x: number) => {
    let t = x;
    for (let i = 0; i < 8; i++) {
      const d = 3 * x1 * (1 - t) * (1 - t) + 6 * (x2 - x1) * t * (1 - t) + 3 * (1 - x2) * t * t;
      if (Math.abs(d) < 1e-6) break;
      t = clamp(t - (at(x1, x2, t) - x) / d);
    }
    return at(y1, y2, t);
  };
}
const SNAP = bezier(0.7, -0.12, 0.2, 1.14), TURN = bezier(0.6, 0, 0.15, 1.08);
const stepped = (t: number, every: number, take: number, ease: (x: number) => number) => { const n = Math.floor(t / every), f = (t - n * every) / take; return n + (f < 1 ? ease(f) : 1); };

const K = 8, TRAIL = 16, BUCKET = 4, DT = 0.042;
const ORBITS = [{ tilt: 1.15, turn: 0, speed: 2.7, at: 0 }, { tilt: 1.15, turn: (Math.PI * 2) / 3, speed: 3.3, at: 2.1 }, { tilt: 1.15, turn: (Math.PI * 4) / 3, speed: 2.2, at: 4.2 }];
const EDGES: [number, number][] = [];
for (let i = 0; i < 8; i++) for (const bit of [1, 2, 4]) if (!(i & bit)) EDGES.push([i, i | bit]);
const RUNGS: [number, number][] = [[0, 1], [2, 3], [4, 5], [6, 7]];

type St = { a: number; b: number; w: number };
function stage(t: number, out: St): St {
  if (still()) { out.a = out.b = ATOM; out.w = 0; return out; }
  let u = ((t % LOOP) + LOOP) % LOOP;
  for (let i = 0; i < PLAN.length; i++) {
    const [id, hold] = PLAN[i];
    if (u < hold) { out.a = out.b = id; out.w = 0; return out; }
    u -= hold;
    if (u < MOVE) { out.a = id; out.b = PLAN[(i + 1) % PLAN.length][0]; out.w = SNAP(u / MOVE); return out; }
    u -= MOVE;
  }
  out.a = out.b = ATOM; out.w = 0; return out;
}

type P = { x: number; y: number; z: number; a: number; s: number };
function form(id: number, i: number, t: number, o: P) {
  o.a = 1; o.s = 1; o.z = 0;
  if (id === ATOM) {
    if (i >= 3) { o.x = o.y = o.a = 0; return; }
    const ob = ORBITS[i], spin = t * 0.55, ang = ob.at + t * ob.speed;
    let x = Math.cos(ang), y = Math.sin(ang) * Math.cos(ob.tilt), z = Math.sin(ang) * Math.sin(ob.tilt);
    const r = ob.turn + spin * 0.35, cr = Math.cos(r), sr = Math.sin(r), x2 = x * cr - y * sr;
    y = x * sr + y * cr; x = x2;
    const cs = Math.cos(spin), ss = Math.sin(spin);
    o.x = x * cs + z * ss; o.y = y; o.z = -x * ss + z * cs;
  } else if (id === DOTS) {
    const j = i % 3, u = ((((t - j * 0.14) % 0.95) + 0.95) % 0.95) / 0.42;
    o.x = (j - 1) * 0.7; o.y = (u < 1 ? -0.42 * 4 * u * (1 - u) : 0) + 0.12; o.s = 1.45; o.a = i < 3 ? 1 : 0;
  } else if (id === CUBE) {
    const x = i & 1 ? 0.58 : -0.58, y = i & 2 ? 0.58 : -0.58, z = i & 4 ? 0.58 : -0.58;
    const ay = 0.6 + stepped(t, 1.05, 0.5, TURN) * (Math.PI / 2), cy = Math.cos(ay), sy = Math.sin(ay), cx = Math.cos(0.5), sx = Math.sin(0.5);
    const x1 = x * cy + z * sy, z1 = -x * sy + z * cy;
    o.x = x1; o.y = y * cx - z1 * sx; o.z = y * sx + z1 * cx;
  } else {
    const k = i >> 1, ang = stepped(t, 0.85, 0.42, TURN) * (Math.PI / 2) + k * 0.85 + (i & 1) * Math.PI;
    o.x = 0.62 * Math.cos(ang); o.z = Math.sin(ang) * 0.9; o.y = (k - 1.5) * 0.44; o.s = 0.95;
  }
}

type Pt = { x: number; y: number; z: number; f: number; a: number; s: number };
type Item = { kind: 0 | 1 | 2; o: number; k: number; kEnd: number; z: number };
function makeItems(n: number, trail: number, bucket: number): Item[] {
  const out: Item[] = [];
  for (let o = 0; o < n; o++) {
    for (let k = trail; k >= 1; k -= bucket) out.push({ kind: 0, o, k, kEnd: Math.max(0, k - bucket), z: 0 });
    out.push({ kind: 1, o, k: 0, kEnd: 0, z: 0 });
  }
  out.push({ kind: 2, o: 0, k: 0, kEnd: 0, z: 0 });
  return out;
}
function strokeTrail(g: CanvasRenderingContext2D, pts: { x: number; y: number }[], c: number, kFrom: number, kTo: number) {
  g.beginPath(); g.moveTo(c + pts[kFrom].x, c + pts[kFrom].y);
  for (let k = kFrom - 1; k >= kTo; k--) g.lineTo(c + pts[k].x, c + pts[k].y);
  g.stroke();
}

const PTS: Pt[][] = Array.from({ length: K }, () => Array.from({ length: TRAIL + 1 }, () => ({ x: 0, y: 0, z: 0, f: 1, a: 0, s: 1 })));
const ITEMS = makeItems(K, TRAIL, BUCKET);
const PA: P = { x: 0, y: 0, z: 0, a: 0, s: 1 }, PB: P = { x: 0, y: 0, z: 0, a: 0, s: 1 };
const NOW: St = { a: 0, b: 0, w: 0 }, THEN: St = { a: 0, b: 0, w: 0 };

function draw(a: Atom, now: number) {
  const S = a.w, prep = prepCanvas(a, S, S);
  if (!prep) return;
  const { g, sprites } = prep, t = now - a.born, c = S / 2, R = S * 0.33, { light } = ink;
  stage(t, NOW);
  for (let k = 0; k <= TRAIL; k++) {
    const st = k ? stage(t - k * DT, THEN) : NOW, tk = t - k * DT;
    for (let i = 0; i < K; i++) {
      form(st.a, i, tk, PA);
      if (st.a !== st.b) form(st.b, i, tk, PB);
      const w = st.a !== st.b ? st.w : 0, p = PTS[i][k], z = w ? mix(PA.z, PB.z, w) : PA.z, f = 1 + 0.22 * z;
      p.x = (w ? mix(PA.x, PB.x, w) : PA.x) * R * f; p.y = (w ? mix(PA.y, PB.y, w) : PA.y) * R * f;
      p.z = z; p.f = f; p.a = clamp(w ? mix(PA.a, PB.a, w) : PA.a); p.s = Math.max(0.3, w ? mix(PA.s, PB.s, w) : PA.s);
    }
  }
  const wc = clamp(NOW.w), trailW = mix(LOOK[NOW.a].trail, LOOK[NOW.b].trail, wc), coreW = mix(LOOK[NOW.a].core, LOOK[NOW.b].core, wc);
  const lines = (list: [number, number][], al: number) => {
    if (al < 0.01) return;
    g.lineWidth = 0.6;
    for (const [p, q] of list) {
      const P0 = PTS[p][0], Q0 = PTS[q][0];
      g.globalAlpha = clamp(al * Math.min(P0.a, Q0.a) * (0.5 + 0.25 * (P0.z + Q0.z + 2) / 2));
      g.beginPath(); g.moveTo(c + P0.x, c + P0.y); g.lineTo(c + Q0.x, c + Q0.y); g.stroke();
    }
  };
  const shown = (id: number) => (NOW.a === id ? 1 - wc : 0) + (NOW.b === id && wc > 0 ? wc : 0);
  lines(EDGES, shown(CUBE) * (light ? 0.35 : 0.28));
  lines(RUNGS, shown(HELIX) * (light ? 0.3 : 0.24));

  for (const it of ITEMS) it.z = it.kind === 0 ? (PTS[it.o][it.k].z + PTS[it.o][it.kEnd].z) * 0.5 : it.kind === 1 ? PTS[it.o][0].z : 0;
  ITEMS.sort((x, y) => x.z - y.z);
  for (const it of ITEMS) {
    if (it.kind === 0) {
      const p = PTS[it.o][it.k], q = PTS[it.o][it.kEnd], shows = Math.min(p.a, q.a) * trailW;
      if (shows < 0.01) continue;
      const fade = 1 - (it.k + it.kEnd) * 0.5 / (TRAIL + 1), near = 0.45 + 0.55 * ((p.z + q.z) / 4 + 0.5);
      g.globalAlpha = clamp(Math.pow(fade, 1.6) * near * (light ? 0.6 : 0.8) * shows);
      g.lineWidth = (0.2 + 1.0 * fade) * p.f * p.s;
      strokeTrail(g, PTS[it.o], c, it.k, it.kEnd);
    } else if (it.kind === 1) {
      const p = PTS[it.o][0];
      if (p.a < 0.01) continue;
      g.globalAlpha = clamp((0.45 + 0.55 * ((p.z + 1) / 2)) * p.a);
      drawStar(g, sprites.star, c + p.x, c + p.y, (0.95 * p.f + 0.3 * Math.max(0, p.z)) * p.s, 2.2);
    } else if (coreW > 0.01) {
      const rc = S * 0.1 * (1 + 0.12 * Math.sin(t * 2.3)) * (0.35 + 0.65 * coreW), gr = rc * 2.4;
      g.globalAlpha = clamp(coreW);
      g.drawImage(sprites.core, c - gr, c - gr, gr * 2, gr * 2);
      g.save(); g.translate(c, c); g.rotate(t * 0.6);
      const arm = rc * (2.1 + 0.4 * Math.sin(t * 1.7));
      g.drawImage(sprites.crossH, -arm, -0.4, arm * 2, 0.8); g.rotate(Math.PI / 2); g.drawImage(sprites.crossH, -arm, -0.4, arm * 2, 0.8);
      g.restore();
      g.globalAlpha = 1; g.beginPath(); g.arc(c, c, rc * 0.62, 0, Math.PI * 2); g.fill();
    }
  }
  g.globalAlpha = 1; a.drawn = true;
}

const MINI_N = 3, MINI_TRAIL = 9, MINI_BUCKET = 3, MINI_DT = 0.034;
const MINI_PTS = Array.from({ length: MINI_N }, () => Array.from({ length: MINI_TRAIL + 1 }, () => ({ x: 0, y: 0, z: 0, f: 1 })));
const MINI_ITEMS = makeItems(MINI_N, MINI_TRAIL, MINI_BUCKET);

function drawMini(a: Atom, now: number) {
  const S = a.w, prep = prepCanvas(a, S, S);
  if (!prep) return;
  const { g, sprites } = prep, reduced = still(), t = reduced ? 0 : now, c = S / 2, R = S * 0.37, scale = S / 16, { light } = ink, maxK = reduced ? 6 : MINI_TRAIL;
  for (let o = 0; o < MINI_N; o++) {
    const phase = o * ((Math.PI * 2) / MINI_N);
    for (let k = 0; k <= maxK; k++) {
      const tk = t - k * MINI_DT, ang = phase + tk * 2.9, tilt = reduced ? 1.02 : 0.96 + 0.18 * Math.sin(tk * 1.45);
      const rot = -0.45 + (reduced ? 0 : stepped(tk, 2.2, 0.72, TURN) * (Math.PI / 3));
      const lx = Math.cos(ang), ly = Math.sin(ang) * Math.cos(tilt), z = Math.sin(ang) * Math.sin(tilt);
      const cr = Math.cos(rot), sr = Math.sin(rot), f = 1 + 0.22 * z, p = MINI_PTS[o][k];
      p.x = (lx * cr - ly * sr) * R * f; p.y = (lx * sr + ly * cr) * R * f; p.z = z; p.f = f;
    }
  }
  for (const it of MINI_ITEMS) it.z = it.kind === 0 ? (it.k > maxK ? -2 : (MINI_PTS[it.o][it.k].z + MINI_PTS[it.o][it.kEnd].z) * 0.5) : it.kind === 1 ? MINI_PTS[it.o][0].z : 0;
  MINI_ITEMS.sort((x, y) => x.z - y.z);
  for (const it of MINI_ITEMS) {
    if (it.kind === 0) {
      if (it.k > maxK) continue;
      const p = MINI_PTS[it.o][it.k], q = MINI_PTS[it.o][it.kEnd], fade = 1 - (it.k + it.kEnd) * 0.5 / (maxK + 1), near = 0.45 + 0.55 * ((p.z + q.z) / 4 + 0.5);
      g.globalAlpha = clamp(Math.pow(fade, 1.5) * near * (light ? 0.72 : 0.88));
      g.lineWidth = (0.28 + 0.92 * fade) * p.f * scale;
      strokeTrail(g, MINI_PTS[it.o], c, it.k, it.kEnd);
    } else if (it.kind === 1) {
      const p = MINI_PTS[it.o][0];
      g.globalAlpha = clamp(0.45 + 0.55 * ((p.z + 1) / 2));
      drawStar(g, sprites.star, c + p.x, c + p.y, (0.95 * p.f + 0.24 * Math.max(0, p.z)) * scale, 2.1);
    } else {
      const rc = S * 0.13 * (reduced ? 1 : 1 + 0.1 * Math.sin(t * 2.6)), gr = rc * 2.2;
      g.globalAlpha = light ? 0.6 : 0.9; g.drawImage(sprites.core, c - gr, c - gr, gr * 2, gr * 2);
      g.globalAlpha = 1; g.beginPath(); g.arc(c, c, rc * 0.65, 0, Math.PI * 2); g.fill();
    }
  }
  g.globalAlpha = 1; a.drawn = true;
}

const DOTS_N = 3, DOTS_TRAIL = 10, DOTS_DT = 0.026;
function drawDots(a: Atom, now: number) {
  const cw = a.w, ch = a.h, prep = prepCanvas(a, cw, ch);
  if (!prep) return;
  const { g, sprites } = prep, reduced = still(), t = reduced ? 0 : now - a.born, { light } = ink;
  const cx = cw / 2, spread = 17, baseY = ch * 0.56, hopH = ch * 0.22, rad = Math.min(ch * 0.15, 4.2);
  const dotY = (j: number, time: number) => {
    if (reduced) return ch * 0.46;
    const u = ((((time - j * 0.15) % 0.95) + 0.95) % 0.95) / 0.44;
    return u < 1 ? baseY - hopH * 4 * u * (1 - u) : baseY;
  };
  for (let j = 0; j < DOTS_N; j++) {
    const x = cx + (j - 1) * spread;
    if (!reduced) {
      let prevY = dotY(j, t);
      for (let k = 1; k <= DOTS_TRAIL; k++) {
        const yk = dotY(j, t - k * DOTS_DT);
        if (Math.abs(yk - prevY) > 0.12) {
          const fade = 1 - k / (DOTS_TRAIL + 1);
          g.globalAlpha = clamp(Math.pow(fade, 1.7) * (light ? 0.34 : 0.42));
          g.lineWidth = rad * (0.25 + 0.75 * fade);
          g.beginPath(); g.moveTo(x, prevY); g.lineTo(x, yk); g.stroke();
        }
        prevY = yk;
      }
    }
    const y = dotY(j, t), lift = reduced ? 0 : Math.max(0, (baseY - y) / Math.max(1, hopH));
    g.globalAlpha = clamp(0.78 + 0.22 * lift);
    drawStar(g, sprites.star, x, y, rad * (1 + 0.1 * lift), 2.0);
  }
  g.globalAlpha = 1; a.drawn = true;
}

function inViewport(el: HTMLElement): boolean {
  if (!el.isConnected) return false;
  const r = el.getBoundingClientRect();
  if (r.width <= 0 || r.height <= 0) return false;
  const vw = window.innerWidth || document.documentElement.clientWidth || 1280, vh = window.innerHeight || document.documentElement.clientHeight || 820;
  return r.bottom >= -64 && r.top <= vh + 64 && r.right >= -64 && r.left <= vw + 64;
}
function scanAtoms() {
  let woke = false, hiddenRun = false;
  atoms.forEach((a) => {
    if (!a.c.isConnected) return;
    a.vis = inViewport(a.c);
    if (a.vis && (a.run || !a.drawn)) woke = true;
    else if (a.run && !a.vis) hiddenRun = true;
  });
  return { woke, hiddenRun };
}
function healAtoms() { const { woke, hiddenRun } = scanAtoms(); if (woke) wake(); else if (hiddenRun && !pace.on) ensureHiddenWatch(); }
function ensureHiddenWatch() {
  if (hiddenTimer || pace.on || still() || !visible()) return;
  hiddenTimer = window.setInterval(() => {
    if (!visible()) return;
    const { woke, hiddenRun } = scanAtoms();
    if (woke || !hiddenRun) { clearInterval(hiddenTimer); hiddenTimer = 0; if (woke) wake(); }
  }, 250);
}
function scheduleHeal() { if (atoms.size && !healFrame) healFrame = requestAnimationFrame(() => { healFrame = 0; healAtoms(); }); }

/* The light that runs over the words of what an AI is doing. It is paused and moved along with the stars: left to run,
   it has the browser style and paint the page at every refresh of the screen, for as long as the work takes. */
const lit = new Set<Animation>(), SHINE_MS = 2200;
export function shine(el: HTMLElement) {
  const run = el.animate({ backgroundPosition: ["100% 0", "0% 0"] }, { duration: SHINE_MS, iterations: Infinity });
  run.pause(); lit.add(run); wake();
  return () => { lit.delete(run); run.cancel(); };
}
export function Shine({ on = true, cls, text }: { on?: boolean; cls: string; text: string }) {
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => (on ? shine(ref.current!) : undefined), [on]);
  return <span class={cls} ref={ref}>{text}</span>;
}

function tick(now: number) {
  if (hiddenTimer) { clearInterval(hiddenTimer); hiddenTimer = 0; }
  if (!visible()) return;
  const t = now / 1000;
  let any = false, hiddenRun = false;
  atoms.forEach((a) => {
    if (!a.c.isConnected) return;
    if (!a.vis) { if (a.run) hiddenRun = true; return; }
    if (a.run) { drawAtom(a, t); any = true; }
    else if (!a.drawn) drawAtom(a, t);
  });
  if (lit.size && !still()) {
    lit.forEach((run) => { run.currentTime = now % SHINE_MS; });
    any = true;
  }
  if (any && !still()) pace.ask(tick);
  else if (hiddenRun && !still() && !ensureVisObs()) ensureHiddenWatch();
}
const wake = () => { if (visible()) pace.ask(tick); };
const kickAtom = (a: Atom) => {
  if (!a.run && a.drawn) return;
  if (!ensureVisObs()) a.vis = inViewport(a.c);
  if (a.vis) wake(); else if (!visObs) ensureHiddenWatch();
};

export function Stars({ run = true, size = 24, width, height, variant = "full" }: { run?: boolean; size?: number; width?: number; height?: number; variant?: "full" | "mini" | "dots" }) {
  const w = width ?? size, h = height ?? size, ref = useRef<HTMLCanvasElement>(null), me = useRef<Atom | null>(null);
  useEffect(() => {
    const el = ref.current!, obs = ensureVisObs();
    const a: Atom = { c: el, w, h, variant, run, vis: inViewport(el), drawn: false, born: performance.now() / 1000 };
    me.current = a; atoms.add(a); atomByEl.set(el, a); obs?.observe(el);
    if (el.isConnected && visible()) drawAtom(a, performance.now() / 1000);
    kickAtom(a);
    return () => { atoms.delete(a); atomByEl.delete(el); visObs?.unobserve(el); };
  }, []);
  useEffect(() => {
    const a = me.current;
    if (!a) return;
    if (a.w !== w || a.h !== h || a.variant !== variant) { a.w = w; a.h = h; a.variant = variant; a.drawn = false; }
    a.run = run; kickAtom(a);
  }, [run, w, h, variant]);
  return <canvas class="stars" ref={ref} style={{ width: w + "px", height: h + "px" }} aria-hidden="true" />;
}

/** How long it has been since `since`, counted on screen every second while `on`. */
export function useTook(on: boolean, since: number, say = elapsed): string {
  const [, again] = useState(0);
  useEffect(() => {
    if (!on || since <= 0) return;
    let t = 0;
    const start = () => { if (!t && !document.hidden) t = window.setInterval(() => again((x) => x + 1), 1000); };
    const stop = () => { if (t) { clearInterval(t); t = 0; } };
    const vis = () => { if (document.hidden) stop(); else { again((x) => x + 1); start(); } };
    start(); const off = listen(document, "visibilitychange", vis);
    return () => { stop(); off(); };
  }, [on, since > 0]);
  return since > 0 ? say((Date.now() - since) / 1000) : "";
}
const FADE = 300;
/* What the AI does now, and for how long (`at`: when that began). Under it, in one quiet line, how long the whole turn
   has run (`since`) and what it has done so far (`sum`). */
type Now = { on: boolean; now: string; last: string; tip: string; at: number; since: number; sum: string };
export function NowLine({ on, now: doing, last, tip, at, since, sum }: Now) {
  const [gone, setGone] = useState(!on), [, again] = useState(0), total = useTook(on, since);
  const words = useRef<{ t: string; last: string; k: number }[]>([]), n = useRef(0), list = words.current;
  if (on && (!list.length || list[list.length - 1].t !== doing || list[list.length - 1].last !== last)) { list.push({ t: doing, last, k: ++n.current }); if (list.length > 2) list.splice(0, list.length - 2); }
  useEffect(() => { if (list.length < 2) return; const t = setTimeout(() => { words.current = list.slice(-1); again((x) => x + 1); }, FADE); return () => clearTimeout(t); }, [list.length > 1 && list[list.length - 1].k]);
  useEffect(() => { if (on) { setGone(false); return; } const t = setTimeout(() => { setGone(true); words.current = []; }, FADE); return () => clearTimeout(t); }, [on]);
  const under = !!sum || (at > 0 && at - since > 5000), kept = useRef("");
  if (gone && !on) return null;
  const now = words.current, own = at > 0 ? elapsed((Date.now() - at) / 1000) : under ? "" : total;
  if (under) kept.current = [total && `${total} in all`, sum].filter(Boolean).join(" · ");
  return (
    <div class={"now-line" + (on ? "" : " leaving")} title={tip}>
      <Stars run={on} />
      <div class="now-col">
        <div class="now-row">
          <span class="now-words" role="status" aria-live="polite">{now.map((w, i) => <Shine key={w.k} cls={"now-t" + (i < now.length - 1 ? " out" : now.length > 1 ? " in" : "")} text={w.last ? `${w.t} — ${w.last}` : w.t} />)}</span>
          {own && <span class="now-time">{own}</span>}
        </div>
        <div class={"now-sum" + (under ? " open" : "")}><div>{kept.current}</div></div>
      </div>
    </div>
  );
}
