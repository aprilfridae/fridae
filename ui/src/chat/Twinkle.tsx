/* While a chat works: a small atom of stars, drawn as if in 3D. A star in the middle (the Knowledge map's: a white-hot
   middle in a soft glow of the theme's accent, its glints turning) and three tiny stars going round it on tilted
   orbits, each leaving a fading trail. The whole atom turns slowly, so a star passing behind the middle one goes small
   and dim, and coming round in front, big and bright. Beside it: what the chat is doing now, a sheen of light running
   over the words; each new step fades in as the last fades out, and the whole line fades away when the chat's
   message comes. The top bar's mark while it writes (Head.tsx) is the same atom. */
import { useEffect, useRef, useState } from "preact/hooks";

/* ---------- the atom ---------- */

type Atom = { c: HTMLCanvasElement; size: number; run: boolean; vis: boolean; drawn: boolean };
const atoms = new Set<Atom>();
let frame = 0, lastFrame = 0;
const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
const visible = () => typeof document === "undefined" || document.visibilityState === "visible";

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
function readInk() {
  const root = document.documentElement, said = getComputedStyle(root).getPropertyValue("--accent").trim() || "#ececed";
  const cv = document.createElement("canvas"); cv.width = cv.height = 1;
  const x = cv.getContext("2d", { willReadFrequently: true })!; x.fillStyle = "#ececed"; x.fillStyle = said; x.fillRect(0, 0, 1, 1);
  const d = x.getImageData(0, 0, 1, 1).data;
  ink = { r: d[0], g: d[1], b: d[2], light: root.dataset.appearance === "light" };
  inkRead = true;
  glowSprites = null;
  atoms.forEach((a) => { a.drawn = false; });
  if (!frame) atoms.forEach((a) => { if (a.vis && a.c.isConnected) draw(a, performance.now() / 1000); });
}
if (typeof window !== "undefined") {
  window.addEventListener("themechange", readInk);
  document.addEventListener("visibilitychange", () => { if (visible()) wake(); });
}

/* the three orbits: how far each plane leans, which way it faces, how fast its star goes and where it starts */
const ORBITS = [
  { tilt: 1.15, turn: 0, speed: 2.7, at: 0 },
  { tilt: 1.15, turn: (Math.PI * 2) / 3, speed: 3.3, at: 2.1 },
  { tilt: 1.15, turn: (Math.PI * 4) / 3, speed: 2.2, at: 4.2 },
];
const TRAIL = 24, STEP = 0.075;   /* how many pieces a trail has, and how far back along the orbit each one is */

type Pt = { x: number; y: number; z: number; f: number };
/* pre-allocated per-orbit point scratch ring + sort indices so draw() incurs zero heap/closure allocations per frame */
const PTS: Pt[][] = ORBITS.map(() => Array.from({ length: TRAIL + 1 }, () => ({ x: 0, y: 0, z: 0, f: 1 })));
type Item = { kind: 0 | 1 | 2; o: number; k: number; z: number };
const ITEMS: Item[] = [];
for (let o = 0; o < ORBITS.length; o++) {
  for (let k = TRAIL; k >= 1; k--) ITEMS.push({ kind: 0, o, k, z: 0 });
  ITEMS.push({ kind: 1, o, k: 0, z: 0 });
}
ITEMS.push({ kind: 2, o: 0, k: 0, z: 0 });

/* where a star on orbit `o` is at angle `a`, writing into `out` */
function placeInto(o: (typeof ORBITS)[number], a: number, ct: number, st: number, cr: number, sr: number, cs: number, ss: number, R: number, out: Pt) {
  let x = R * Math.cos(a), y = R * Math.sin(a), z = 0;
  let y2 = y * ct - z * st, z2 = y * st + z * ct; y = y2; z = z2;
  let x2 = x * cr - y * sr; y2 = x * sr + y * cr; x = x2; y = y2;
  x2 = x * cs + z * ss; z2 = -x * ss + z * cs; x = x2; z = z2;
  const f = 1 + 0.22 * (z / R);
  out.x = x * f; out.y = y * f; out.z = z / R; out.f = f;
}

function draw(a: Atom, t: number) {
  if (!inkRead) readInk();
  const S = a.size, pr = Math.min(2, window.devicePixelRatio || 1), W = Math.round(S * pr);
  if (a.c.width !== W) { a.c.width = W; a.c.height = W; }
  const g = a.c.getContext("2d"); if (!g) return;
  g.setTransform(W / S, 0, 0, W / S, 0, 0);
  g.clearRect(0, 0, S, S);
  const { r, gg, b, light } = { r: ink.r, gg: ink.g, b: ink.b, light: ink.light };
  const col = (al: number) => `rgba(${r},${gg},${b},${Math.max(0, Math.min(1, al))})`;
  const hot = (al: number) => (light ? col(al) : `rgba(255,255,255,${Math.max(0, Math.min(1, al))})`);
  g.globalCompositeOperation = light ? "source-over" : "lighter";
  const c = S / 2, R = S * 0.33, spin = t * 0.55;
  const cs = Math.cos(spin), ss = Math.sin(spin);
  const sprites = ensureGlows();
  for (let oi = 0; oi < ORBITS.length; oi++) {
    const o = ORBITS[oi], ct = Math.cos(o.tilt), st = Math.sin(o.tilt);
    const cr = Math.cos(o.turn + spin * 0.35), sr = Math.sin(o.turn + spin * 0.35);
    const head = o.at + t * o.speed, pts = PTS[oi];
    for (let k = 0; k <= TRAIL; k++) placeInto(o, head - k * STEP, ct, st, cr, sr, cs, ss, R, pts[k]);
  }
  for (let i = 0; i < ITEMS.length; i++) {
    const it = ITEMS[i];
    if (it.kind === 0) {
      const pts = PTS[it.o];
      it.z = (pts[it.k].z + pts[it.k - 1].z) * 0.5;
    } else if (it.kind === 1) {
      it.z = PTS[it.o][0].z;
    } else {
      it.z = 0;
    }
  }
  ITEMS.sort((x, y) => x.z - y.z);
  g.lineCap = "round";
  for (let i = 0; i < ITEMS.length; i++) {
    const it = ITEMS[i];
    if (it.kind === 0) {
      const p = PTS[it.o][it.k], q = PTS[it.o][it.k - 1];
      const fade = 1 - it.k / (TRAIL + 1), near = 0.45 + 0.55 * ((p.z + q.z) / 4 + 0.5);
      g.strokeStyle = col(Math.pow(fade, 1.6) * near * (light ? 0.6 : 0.8));
      g.lineWidth = (0.2 + 1.0 * fade) * p.f;
      g.beginPath(); g.moveTo(c + p.x, c + p.y); g.lineTo(c + q.x, c + q.y); g.stroke();
    } else if (it.kind === 1) {
      const p = PTS[it.o][0], near = (p.z + 1) / 2;
      const rad = 0.95 * p.f + 0.3 * Math.max(0, p.z), al = 0.45 + 0.55 * near;
      const gr = rad * 2.2;
      g.globalAlpha = al;
      g.drawImage(sprites.star, c + p.x - gr, c + p.y - gr, gr * 2, gr * 2);
      g.globalAlpha = 1;
      g.fillStyle = hot(al); g.beginPath(); g.arc(c + p.x, c + p.y, rad, 0, Math.PI * 2); g.fill();
    } else {
      const breathe = 1 + 0.12 * Math.sin(t * 2.3), rc = S * 0.1 * breathe, gr = rc * 2.4;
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
    if (a.run) { if (due || !a.drawn) draw(a, t); any = true; }
    else if (!a.drawn) draw(a, t);
  });
  if (due) lastFrame = now;
  if (any && !still()) frame = requestAnimationFrame(tick);
}
const wake = () => { if (!frame && visible()) frame = requestAnimationFrame(tick); };

/* the atom. `run`: going round (the top bar holds it still while it is hidden). */
export function Stars({ run = true, size = 24 }: { run?: boolean; size?: number }) {
  const ref = useRef<HTMLCanvasElement>(null), me = useRef<Atom | null>(null);
  useEffect(() => {
    const el = ref.current!;
    const a: Atom = { c: el, size, run, vis: true, drawn: false };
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
  useEffect(() => { if (me.current) { me.current.run = run; if (run && me.current.vis) wake(); } }, [run]);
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
