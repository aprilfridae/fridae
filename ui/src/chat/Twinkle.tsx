/* While a chat works: a small atom of stars, drawn as if in 3D, that every few seconds turns into another shape (three
   dots bobbing in a line, a cube, a double helix) and back (see `PLAN`). A star in the middle (the Knowledge map's: a white-hot
   middle in a soft glow of the theme's accent, its glints turning) and three tiny stars going round it on tilted
   orbits, each leaving a fading trail. The whole atom turns slowly, so a star passing behind the middle one goes small
   and dim, and coming round in front, big and bright. Beside it: what the chat is doing now, a sheen of light running
   over the words; each new step fades in as the last fades out, and the whole line fades away when the chat's
   message comes. The top bar's mark while it writes (Head.tsx) is the same atom. */
import { useEffect, useRef, useState } from "preact/hooks";

/* ---------- the atom ---------- */

/* `born`: when it started (in seconds, the page's clock), so each one begins as the atom */
type Atom = { c: HTMLCanvasElement; size: number; variant: "full" | "mini"; run: boolean; vis: boolean; drawn: boolean; born: number };
const atoms = new Set<Atom>();
let frame = 0, lastFrame = 0;
const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
const visible = () => typeof document === "undefined" || document.visibilityState === "visible";
const drawAtom = (a: Atom, t: number) => (a.variant === "mini" ? drawMini(a, t) : draw(a, t));

/* the theme's accent as r, g, b, and whether the page is light; read again when the theme changes */
let ink = { r: 236, g: 236, b: 237, light: false }, inkRead = false;
let glowSprites: { key: string; star: HTMLCanvasElement; core: HTMLCanvasElement } | null = null;
function makeGlow(rad: number, r: number, g: number, b: number, stops: [number, number][]): HTMLCanvasElement {
  const s = Math.ceil(rad * 2) + 2, cv = document.createElement("canvas");
  cv.width = cv.height = s;
  const ctx = cv.getContext("2d")!;
  const c = s / 2, gr = ctx.createRadialGradient(c, c, 0, c, c, rad);
  for (const [off, al] of stops) gr.addColorStop(off, `rgba(${r},${g},${b},${al})`);
  ctx.fillStyle = gr; ctx.beginPath(); ctx.arc(c, c, rad, 0, Math.PI * 2); ctx.fill();
  return cv;
}
function ensureGlows() {
  const key = `${ink.r},${ink.g},${ink.b},${ink.light ? 1 : 0}`;
  if (glowSprites && glowSprites.key === key) return glowSprites;
  const haze = ink.light ? 0.35 : 1;
  glowSprites = {
    key,
    star: makeGlow(32, ink.r, ink.g, ink.b, [[0, 0.5 * haze], [1, 0]]),
    core: makeGlow(48, ink.r, ink.g, ink.b, [[0, 0.7 * haze], [0.4, 0.22 * haze], [1, 0]]),
  };
  return glowSprites;
}
let inkProbe: HTMLSpanElement | null = null;
let inkCtx: CanvasRenderingContext2D | null = null;
function resolveAccentRgb(light: boolean): [number, number, number] {
  const fb: [number, number, number] = light ? [39, 39, 42] : [236, 236, 237];
  const host = document.body || document.documentElement;
  if (!inkProbe || !inkProbe.isConnected) {
    inkProbe = document.createElement("span");
    inkProbe.setAttribute("aria-hidden", "true");
    inkProbe.style.cssText = "position:fixed;width:0;height:0;overflow:hidden;visibility:hidden;pointer-events:none;";
    host.appendChild(inkProbe);
  }
  const fbRgb = `rgb(${fb[0]}, ${fb[1]}, ${fb[2]})`;
  inkProbe.style.color = fbRgb;
  inkProbe.style.color = `var(--accent, ${fbRgb})`;
  const resolved = getComputedStyle(inkProbe).color.trim();
  if (!resolved) return fb;
  const rgbm = /^rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)/i.exec(resolved);
  if (rgbm) return [Math.round(+rgbm[1]), Math.round(+rgbm[2]), Math.round(+rgbm[3])];
  const srgbm = /^color\(\s*srgb\s+([\d.eE+-]+)\s+([\d.eE+-]+)\s+([\d.eE+-]+)/i.exec(resolved);
  if (srgbm) {
    const c = (v: string) => Math.max(0, Math.min(255, Math.round(parseFloat(v) * 255)));
    return [c(srgbm[1]), c(srgbm[2]), c(srgbm[3])];
  }
  if (!inkCtx) {
    const cv = document.createElement("canvas"); cv.width = cv.height = 1;
    inkCtx = cv.getContext("2d", { willReadFrequently: true });
  }
  if (!inkCtx) return fb;
  inkCtx.clearRect(0, 0, 1, 1);
  inkCtx.fillStyle = fbRgb;
  inkCtx.fillStyle = resolved;
  inkCtx.fillRect(0, 0, 1, 1);
  const d = inkCtx.getImageData(0, 0, 1, 1).data;
  return d[3] > 0 ? [d[0], d[1], d[2]] : fb;
}
function readInk() {
  const root = document.documentElement, light = root.dataset.appearance === "light";
  const [r, g, b] = resolveAccentRgb(light);
  ink = { r, g, b, light };
  inkRead = true;
  glowSprites = null;
  atoms.forEach((a) => { a.drawn = false; });
  if (!frame) atoms.forEach((a) => { if (a.vis && a.c.isConnected) drawAtom(a, performance.now() / 1000); });
}
if (typeof window !== "undefined") {
  window.addEventListener("themechange", readInk);
  document.addEventListener("visibilitychange", () => { if (visible()) wake(); });
}

/* The shapes it goes through, one into the next, round and round: the atom, three dots bobbing in a line, the atom
   again, a turning cube, the atom again, a turning double helix. Eight stars make every shape; one that a shape does
   not need is hidden where it will come from next (inside the atom's middle star, behind a dot). Where each star is
   depends only on the time, so its trail is simply where it was a moment ago, and a change of shape is the stars
   gliding from one to the other. */
const ATOM = 0, DOTS = 1, CUBE = 2, HELIX = 3;
/* besides where its stars are: how bright the middle star is, and how long the trails */
const LOOK = [{ core: 1, trail: 1 }, { core: 0, trail: 0.15 }, { core: 0, trail: 0.35 }, { core: 0, trail: 0.45 }];
/* the loop, and how long each shape holds before it changes */
const PLAN: [number, number][] = [[ATOM, 3.6], [DOTS, 3.0], [ATOM, 3.6], [CUBE, 3.4], [ATOM, 3.6], [HELIX, 3.4]];
const MOVE = 0.7;   /* how long a change of shape takes */

/* an easing curve as CSS draws one, cubic-bezier(x1, y1, x2, y2): how far along at `x` of the way through */
function bezier(x1: number, y1: number, x2: number, y2: number) {
  const at = (p: number, q: number, t: number) => 3 * p * t * (1 - t) * (1 - t) + 3 * q * t * t * (1 - t) + t * t * t;
  return (x: number) => {
    let t = x;
    for (let i = 0; i < 8; i++) {
      const d = 3 * x1 * (1 - t) * (1 - t) + 6 * (x2 - x1) * t * (1 - t) + 3 * (1 - x2) * t * t;
      if (Math.abs(d) < 1e-6) break;
      t = Math.min(1, Math.max(0, t - (at(x1, x2, t) - x) / d));
    }
    return at(y1, y2, t);
  };
}
/* motion with weight: a change of shape winds up a touch, goes fast, and overshoots a little as it lands; a turn
   starts hard and settles */
const SNAP = bezier(0.7, -0.12, 0.2, 1.14), TURN = bezier(0.6, 0, 0.15, 1.08);
/* a count that goes up by one every `every` seconds, each step taken in `take` seconds along `ease` and then held */
function stepped(t: number, every: number, take: number, ease: (x: number) => number) {
  const n = Math.floor(t / every), f = (t - n * every) / take;
  return n + (f < 1 ? ease(f) : 1);
}
const LOOP = PLAN.reduce((n, p) => n + p[1] + MOVE, 0);
const K = 8, TRAIL = 24, DT = 0.028;   /* stars, pieces of a trail, and how far back in time each piece is */

/* the atom's three orbits: how far each plane leans, which way it faces, how fast its star goes and where it starts */
const ORBITS = [
  { tilt: 1.15, turn: 0, speed: 2.7, at: 0 },
  { tilt: 1.15, turn: (Math.PI * 2) / 3, speed: 3.3, at: 2.1 },
  { tilt: 1.15, turn: (Math.PI * 4) / 3, speed: 2.2, at: 4.2 },
];
/* the cube's edges and the helix's rungs, drawn faintly between stars while that shape is out */
const EDGES: [number, number][] = [];
for (let i = 0; i < 8; i++) for (const bit of [1, 2, 4]) if (!(i & bit)) EDGES.push([i, i | bit]);
const RUNGS: [number, number][] = [[0, 1], [2, 3], [4, 5], [6, 7]];

type St = { a: number; b: number; w: number };
/* which shapes are out at time `t` (in seconds since the atom started): `a` going, `b` coming, `w` how far along */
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
/* where star `i` is in shape `id` at time `t`, on a ball of radius 1 (z towards the viewer), how much it shows and
   how big it is */
function form(id: number, i: number, t: number, o: P) {
  o.a = 1; o.s = 1; o.z = 0;
  if (id === ATOM) {
    if (i >= 3) { o.x = 0; o.y = 0; o.a = 0; return; }
    const ob = ORBITS[i], spin = t * 0.55, ang = ob.at + t * ob.speed;
    let x = Math.cos(ang), y = Math.sin(ang) * Math.cos(ob.tilt), z = Math.sin(ang) * Math.sin(ob.tilt);
    const r = ob.turn + spin * 0.35, cr = Math.cos(r), sr = Math.sin(r);
    const x2 = x * cr - y * sr; y = x * sr + y * cr; x = x2;
    const cs = Math.cos(spin), ss = Math.sin(spin);
    o.x = x * cs + z * ss; o.y = y; o.z = -x * ss + z * cs;
  } else if (id === DOTS) {
    const j = i % 3;
    /* each dot hops and falls as if thrown (a parabola: quick off the ground, hanging at the top, quick down), then
       rests; one after another */
    const period = 0.95, up = 0.42, u = (((t - j * 0.14) % period) + period) % period / up;
    o.x = (j - 1) * 0.7; o.y = u < 1 ? -0.42 * 4 * u * (1 - u) : 0; o.y += 0.12; o.s = 1.45; o.a = i < 3 ? 1 : 0;
  } else if (id === CUBE) {
    const x = (i & 1 ? 0.58 : -0.58), y = (i & 2 ? 0.58 : -0.58), z = (i & 4 ? 0.58 : -0.58);
    /* a quarter turn at a time, quick and settling, then a moment still */
    const ay = 0.6 + stepped(t, 1.05, 0.5, TURN) * (Math.PI / 2), ax = 0.5, cy = Math.cos(ay), sy = Math.sin(ay), cx = Math.cos(ax), sx = Math.sin(ax);
    const x1 = x * cy + z * sy, z1 = -x * sy + z * cy;
    o.x = x1; o.y = y * cx - z1 * sx; o.z = y * sx + z1 * cx; o.s = 1;
  } else {
    const k = i >> 1, ang = stepped(t, 0.85, 0.42, TURN) * (Math.PI / 2) + k * 0.85 + (i & 1) * Math.PI;
    o.x = 0.62 * Math.cos(ang); o.z = Math.sin(ang) * 0.9; o.y = (k - 1.5) * 0.44; o.s = 0.95;
  }
}

/* every star at each moment of its trail (k = 0 now), with how far towards the viewer, and the shapes then */
type Pt = { x: number; y: number; z: number; f: number; a: number; s: number };
const PTS: Pt[][] = Array.from({ length: K }, () => Array.from({ length: TRAIL + 1 }, () => ({ x: 0, y: 0, z: 0, f: 1, a: 0, s: 1 })));
const PA: P = { x: 0, y: 0, z: 0, a: 0, s: 1 }, PB: P = { x: 0, y: 0, z: 0, a: 0, s: 1 }, NOW: St = { a: 0, b: 0, w: 0 }, THEN: St = { a: 0, b: 0, w: 0 };
type Item = { kind: 0 | 1 | 2; o: number; k: number; z: number };
const ITEMS: Item[] = [];
for (let o = 0; o < K; o++) {
  for (let k = TRAIL; k >= 1; k--) ITEMS.push({ kind: 0, o, k, z: 0 });
  ITEMS.push({ kind: 1, o, k: 0, z: 0 });
}
ITEMS.push({ kind: 2, o: 0, k: 0, z: 0 });
const mix = (p: number, q: number, w: number) => p + (q - p) * w;
const clamp01 = (al: number) => Math.max(0, Math.min(1, al));
/* Shared accent palette for both the full chat atom and the mini sidebar atom: pure `--accent` on trails and in light
   mode, and an accent-tinted luminous highlight (45% towards white) for cores/stars in dark mode so both match identically. */
const atomCol = (al: number) => `rgba(${ink.r},${ink.g},${ink.b},${clamp01(al)})`;
function atomHot(al: number) {
  if (ink.light) return atomCol(al);
  const hr = Math.round(ink.r + (255 - ink.r) * 0.45);
  const hg = Math.round(ink.g + (255 - ink.g) * 0.45);
  const hb = Math.round(ink.b + (255 - ink.b) * 0.45);
  return `rgba(${hr},${hg},${hb},${clamp01(al)})`;
}

function draw(a: Atom, now: number) {
  if (!inkRead) readInk();
  const t = now - a.born;
  const S = a.size, pr = Math.min(2, window.devicePixelRatio || 1), W = Math.round(S * pr);
  if (a.c.width !== W) { a.c.width = W; a.c.height = W; }
  const g = a.c.getContext("2d"); if (!g) return;
  g.setTransform(W / S, 0, 0, W / S, 0, 0);
  g.clearRect(0, 0, S, S);
  const { light } = ink, col = atomCol, hot = atomHot;
  g.globalCompositeOperation = light ? "source-over" : "lighter";
  const c = S / 2, R = S * 0.33;
  const sprites = ensureGlows();
  stage(t, NOW);
  for (let k = 0; k <= TRAIL; k++) {
    const st = k ? stage(t - k * DT, THEN) : NOW, tk = t - k * DT;
    for (let i = 0; i < K; i++) {
      form(st.a, i, tk, PA);
      /* (while changing, `w` dips a little below 0 as it winds up and goes a little past 1 as it lands) */
      if (st.a !== st.b) form(st.b, i, tk, PB);
      const w = st.a !== st.b ? st.w : 0, p = PTS[i][k];
      const z = w ? mix(PA.z, PB.z, w) : PA.z, f = 1 + 0.22 * z;
      p.x = (w ? mix(PA.x, PB.x, w) : PA.x) * R * f; p.y = (w ? mix(PA.y, PB.y, w) : PA.y) * R * f; p.z = z; p.f = f;
      p.a = Math.max(0, Math.min(1, w ? mix(PA.a, PB.a, w) : PA.a)); p.s = Math.max(0.3, w ? mix(PA.s, PB.s, w) : PA.s);
    }
  }
  const wc = Math.max(0, Math.min(1, NOW.w));
  const trailW = mix(LOOK[NOW.a].trail, LOOK[NOW.b].trail, wc), coreW = mix(LOOK[NOW.a].core, LOOK[NOW.b].core, wc);
  /* the cube's edges and the helix's rungs, behind everything */
  const lines = (list: [number, number][], al: number) => {
    if (al < 0.01) return;
    g.lineWidth = 0.6;
    for (const [p, q] of list) {
      const P0 = PTS[p][0], Q0 = PTS[q][0];
      g.strokeStyle = col(al * Math.min(P0.a, Q0.a) * (0.5 + 0.25 * (P0.z + Q0.z + 2) / 2));
      g.beginPath(); g.moveTo(c + P0.x, c + P0.y); g.lineTo(c + Q0.x, c + Q0.y); g.stroke();
    }
  };
  const shown = (id: number) => (NOW.a === id ? 1 - wc : 0) + (NOW.b === id && wc > 0 ? wc : 0);
  lines(EDGES, shown(CUBE) * (light ? 0.35 : 0.28));
  lines(RUNGS, shown(HELIX) * (light ? 0.3 : 0.24));
  for (let i = 0; i < ITEMS.length; i++) {
    const it = ITEMS[i];
    it.z = it.kind === 0 ? (PTS[it.o][it.k].z + PTS[it.o][it.k - 1].z) * 0.5 : it.kind === 1 ? PTS[it.o][0].z : 0;
  }
  ITEMS.sort((x, y) => x.z - y.z);
  g.lineCap = "round";
  for (let i = 0; i < ITEMS.length; i++) {
    const it = ITEMS[i];
    if (it.kind === 0) {
      const p = PTS[it.o][it.k], q = PTS[it.o][it.k - 1], shows = Math.min(p.a, q.a) * trailW;
      if (shows < 0.01) continue;
      const fade = 1 - it.k / (TRAIL + 1), near = 0.45 + 0.55 * ((p.z + q.z) / 4 + 0.5);
      g.strokeStyle = col(Math.pow(fade, 1.6) * near * (light ? 0.6 : 0.8) * shows);
      g.lineWidth = (0.2 + 1.0 * fade) * p.f * p.s;
      g.beginPath(); g.moveTo(c + p.x, c + p.y); g.lineTo(c + q.x, c + q.y); g.stroke();
    } else if (it.kind === 1) {
      const p = PTS[it.o][0];
      if (p.a < 0.01) continue;
      const near = (p.z + 1) / 2, rad = (0.95 * p.f + 0.3 * Math.max(0, p.z)) * p.s, al = (0.45 + 0.55 * near) * p.a;
      const gr = rad * 2.2;
      g.globalAlpha = Math.max(0, Math.min(1, al));
      g.drawImage(sprites.star, c + p.x - gr, c + p.y - gr, gr * 2, gr * 2);
      g.globalAlpha = 1;
      g.fillStyle = hot(al); g.beginPath(); g.arc(c + p.x, c + p.y, rad, 0, Math.PI * 2); g.fill();
    } else if (coreW > 0.01) {
      const breathe = 1 + 0.12 * Math.sin(t * 2.3), rc = S * 0.1 * breathe * (0.35 + 0.65 * coreW), gr = rc * 2.4;
      g.globalAlpha = coreW;
      g.drawImage(sprites.core, c - gr, c - gr, gr * 2, gr * 2);
      g.save(); g.translate(c, c); g.rotate(t * 0.6);
      const arm = rc * (2.1 + 0.4 * Math.sin(t * 1.7));
      for (const [w, h] of [[arm, 0.4], [0.4, arm]] as const) {
        const lg = w > h ? g.createLinearGradient(-w, 0, w, 0) : g.createLinearGradient(0, -h, 0, h);
        lg.addColorStop(0, col(0)); lg.addColorStop(0.5, hot(light ? 0.7 : 0.8)); lg.addColorStop(1, col(0));
        g.fillStyle = lg; g.fillRect(-w, -h, w * 2, h * 2);
      }
      g.restore();
      g.fillStyle = hot(1); g.beginPath(); g.arc(c, c, rc * 0.62, 0, Math.PI * 2); g.fill();
      g.globalAlpha = 1;
    }
  }
  a.drawn = true;
}

/* ---------- the mini sidebar atom ---------- */

/* Three evenly-spaced comet-tailed particles gliding around a tilted 3D orbit that executes a weighted 60°
   gyroscope snap-turn every 2.2s (no static wireframe rings), sharing the full atom's exact accent palette. */
const MINI_N = 3, MINI_TRAIL = 14, MINI_DT = 0.022;
type MiniPt = { x: number; y: number; z: number; f: number };
const MINI_PTS: MiniPt[][] = Array.from({ length: MINI_N }, () =>
  Array.from({ length: MINI_TRAIL + 1 }, () => ({ x: 0, y: 0, z: 0, f: 1 }))
);
const MINI_ITEMS: Item[] = [];
for (let o = 0; o < MINI_N; o++) {
  for (let k = MINI_TRAIL; k >= 1; k--) MINI_ITEMS.push({ kind: 0, o, k, z: 0 });
  MINI_ITEMS.push({ kind: 1, o, k: 0, z: 0 });
}
MINI_ITEMS.push({ kind: 2, o: 0, k: 0, z: 0 });

function drawMini(a: Atom, now: number) {
  if (!inkRead) readInk();
  const reduced = still();
  const t = reduced ? 0 : now;
  const S = a.size, pr = Math.min(2, window.devicePixelRatio || 1), W = Math.round(S * pr);
  if (a.c.width !== W || a.c.height !== W) { a.c.width = W; a.c.height = W; }
  const g = a.c.getContext("2d"); if (!g) return;
  g.setTransform(W / S, 0, 0, W / S, 0, 0);
  g.clearRect(0, 0, S, S);
  const { light } = ink, col = atomCol, hot = atomHot;
  g.globalCompositeOperation = light ? "source-over" : "lighter";
  const c = S / 2, R = S * 0.37, scale = S / 16;
  const sprites = ensureGlows();

  const maxK = reduced ? 6 : MINI_TRAIL;
  for (let o = 0; o < MINI_N; o++) {
    const phase = o * ((Math.PI * 2) / MINI_N);
    for (let k = 0; k <= maxK; k++) {
      const tk = t - k * MINI_DT;
      const ang = phase + tk * 2.9;
      const tilt = reduced ? 1.02 : 0.96 + 0.18 * Math.sin(tk * 1.45);
      const rot = -0.45 + (reduced ? 0 : stepped(tk, 2.2, 0.72, TURN) * (Math.PI / 3));
      const lx = Math.cos(ang), ly = Math.sin(ang) * Math.cos(tilt), z = Math.sin(ang) * Math.sin(tilt);
      const cr = Math.cos(rot), sr = Math.sin(rot), f = 1 + 0.22 * z;
      const p = MINI_PTS[o][k];
      p.x = (lx * cr - ly * sr) * R * f;
      p.y = (lx * sr + ly * cr) * R * f;
      p.z = z;
      p.f = f;
    }
  }

  for (let i = 0; i < MINI_ITEMS.length; i++) {
    const it = MINI_ITEMS[i];
    if (it.kind === 0) {
      it.z = it.k > maxK ? -2 : (MINI_PTS[it.o][it.k].z + MINI_PTS[it.o][it.k - 1].z) * 0.5;
    } else {
      it.z = it.kind === 1 ? MINI_PTS[it.o][0].z : 0;
    }
  }
  MINI_ITEMS.sort((x, y) => x.z - y.z);
  g.lineCap = "round";
  for (let i = 0; i < MINI_ITEMS.length; i++) {
    const it = MINI_ITEMS[i];
    if (it.kind === 0) {
      if (it.k > maxK) continue;
      const p = MINI_PTS[it.o][it.k], q = MINI_PTS[it.o][it.k - 1];
      const fade = 1 - it.k / (maxK + 1), near = 0.45 + 0.55 * ((p.z + q.z) / 4 + 0.5);
      g.strokeStyle = col(Math.pow(fade, 1.5) * near * (light ? 0.72 : 0.88));
      g.lineWidth = (0.28 + 0.92 * fade) * p.f * scale;
      g.beginPath(); g.moveTo(c + p.x, c + p.y); g.lineTo(c + q.x, c + q.y); g.stroke();
    } else if (it.kind === 1) {
      const p = MINI_PTS[it.o][0];
      const near = (p.z + 1) / 2, rad = (0.95 * p.f + 0.24 * Math.max(0, p.z)) * scale, al = 0.45 + 0.55 * near;
      const gr = rad * 2.1;
      g.globalAlpha = clamp01(al);
      g.drawImage(sprites.star, c + p.x - gr, c + p.y - gr, gr * 2, gr * 2);
      g.globalAlpha = 1;
      g.fillStyle = hot(al); g.beginPath(); g.arc(c + p.x, c + p.y, rad, 0, Math.PI * 2); g.fill();
    } else {
      const breathe = reduced ? 1 : 1 + 0.1 * Math.sin(t * 2.6), rc = S * 0.13 * breathe, gr = rc * 2.2;
      g.globalAlpha = light ? 0.6 : 0.9;
      g.drawImage(sprites.core, c - gr, c - gr, gr * 2, gr * 2);
      g.globalAlpha = 1;
      g.fillStyle = hot(1); g.beginPath(); g.arc(c, c, rc * 0.65, 0, Math.PI * 2); g.fill();
    }
  }
  a.drawn = true;
}

/* one clock for every atom on the page; it stops when none is going, none is visible, or the page is hidden */
function tick(now: number) {
  frame = 0;
  if (!visible()) return;
  const due = now - lastFrame >= 15;
  const t = now / 1000;
  let any = false;
  atoms.forEach((a) => {
    if (!a.c.isConnected || !a.vis) return;
    if (a.run) { if (due || !a.drawn) drawAtom(a, t); any = true; }
    else if (!a.drawn) drawAtom(a, t);
  });
  if (due) lastFrame = now;
  if (any && !still()) frame = requestAnimationFrame(tick);
}
const wake = () => { if (!frame && visible()) frame = requestAnimationFrame(tick); };

/* the atom. `run`: going round (the top bar holds it still while it is hidden). */
export function Stars({ run = true, size = 24, variant = "full" }: { run?: boolean; size?: number; variant?: "full" | "mini" }) {
  const ref = useRef<HTMLCanvasElement>(null), me = useRef<Atom | null>(null);
  useEffect(() => {
    const el = ref.current!;
    const a: Atom = { c: el, size, variant, run, vis: true, drawn: false, born: performance.now() / 1000 };
    me.current = a; atoms.add(a);
    let io: IntersectionObserver | null = null;
    if (typeof IntersectionObserver === "function") {
      io = new IntersectionObserver((entries) => {
        const vis = entries.some((e) => e.isIntersecting);
        if (a.vis !== vis) { a.vis = vis; if (vis && (a.run || !a.drawn)) wake(); }
      });
      io.observe(el);
    }
    wake();
    return () => { io?.disconnect(); atoms.delete(a); };
  }, []);
  useEffect(() => {
    const a = me.current;
    if (!a) return;
    if (a.size !== size || a.variant !== variant) { a.size = size; a.variant = variant; a.drawn = false; }
    a.run = run;
    if ((run || !a.drawn) && a.vis) wake();
  }, [run, size, variant]);
  return <canvas class="stars" ref={ref} width={size} height={size} style={{ width: size + "px", height: size + "px" }} aria-hidden="true" />;
}

/* ---------- the line ---------- */

/* how long since `since` (a Date.now() time), as "8s" or "2m 34s" */
function took(since: number) {
  const s = Math.max(0, Math.floor((Date.now() - since) / 1000));
  return s < 60 ? s + "s" : Math.floor(s / 60) + "m " + (s % 60) + "s";
}

const FADE = 300;

/* the line. `on`: while the chat works and its message has not come; when it turns off the line fades away. A new
   `text` fades in over the old one as that fades out. */
export function NowLine({ on, text, tip, since }: { on: boolean; text: string; tip?: string; since: number }) {
  const [gone, setGone] = useState(!on), [, again] = useState(0);
  const words = useRef<{ t: string; k: number }[]>([]), n = useRef(0);
  /* (words change only while it is on: as it fades away it keeps what it said) */
  const list = words.current;
  if (on && (!list.length || list[list.length - 1].t !== text)) {
    list.push({ t: text, k: ++n.current });
    if (list.length > 2) list.splice(0, list.length - 2);
  }
  useEffect(() => {
    if (list.length < 2) return;
    const t = setTimeout(() => { words.current = list.slice(-1); again((x) => x + 1); }, FADE);
    return () => clearTimeout(t);
  }, [list.length > 1 && list[list.length - 1].k]);
  useEffect(() => {
    if (on) { setGone(false); return; }
    const t = setTimeout(() => { setGone(true); words.current = []; }, FADE);
    return () => clearTimeout(t);
  }, [on]);
  useEffect(() => {
    if (!on || since <= 0) return;
    let t = 0;
    const start = () => { if (!t && !document.hidden) t = window.setInterval(() => again((x) => x + 1), 1000); };
    const stop = () => { if (t) { clearInterval(t); t = 0; } };
    const vis = () => { if (document.hidden) stop(); else { again((x) => x + 1); start(); } };
    start();
    document.addEventListener("visibilitychange", vis);
    return () => { stop(); document.removeEventListener("visibilitychange", vis); };
  }, [on, since > 0]);
  if (gone && !on) return null;
  const now = words.current;
  return (
    <div class={"now-line" + (on ? "" : " leaving")} role="status" aria-live="polite" title={tip || text}>
      <Stars run={on} />
      <span class="now-words">{now.map((w, i) => <span key={w.k} class={"now-t" + (i < now.length - 1 ? " out" : now.length > 1 ? " in" : "")}>{w.t}</span>)}</span>
      {since > 0 && <span class="now-time">{took(since)}</span>}
    </div>
  );
}
