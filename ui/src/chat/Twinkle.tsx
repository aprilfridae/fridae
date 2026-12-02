/* While a chat works: a small atom of stars, drawn as if in 3D. A star in the middle (the Knowledge map's: a white-hot
   middle in a soft glow of the theme's accent, its glints turning) and three tiny stars going round it on tilted
   orbits, each leaving a fading trail. The whole atom turns slowly, so a star passing behind the middle one goes small
   and dim, and coming round in front, big and bright. Beside it: what the chat is doing now, a sheen of light running
   over the words; each new step fades in as the last fades out, and the whole line fades away when the chat's
   message comes. The top bar's mark while it writes (Head.tsx) is the same atom. */
import { useEffect, useRef, useState } from "preact/hooks";

/* ---------- the atom ---------- */

type Atom = { c: HTMLCanvasElement; size: number; run: boolean; drawn: boolean };
const atoms = new Set<Atom>();
let frame = 0;
const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

/* the theme's accent as r, g, b, and whether the page is light; read again when the theme changes */
let ink = { r: 236, g: 236, b: 237, light: false }, inkRead = false;
function readInk() {
  const root = document.documentElement, said = getComputedStyle(root).getPropertyValue("--accent").trim() || "#ececed";
  const cv = document.createElement("canvas"); cv.width = cv.height = 1;
  const x = cv.getContext("2d")!; x.fillStyle = "#ececed"; x.fillStyle = said; x.fillRect(0, 0, 1, 1);
  const d = x.getImageData(0, 0, 1, 1).data;
  ink = { r: d[0], g: d[1], b: d[2], light: root.dataset.appearance === "light" };
  inkRead = true;
  atoms.forEach((a) => { a.drawn = false; });
  if (!frame) atoms.forEach((a) => draw(a, performance.now() / 1000));
}
if (typeof window !== "undefined") window.addEventListener("themechange", readInk);

/* the three orbits: how far each plane leans, which way it faces, how fast its star goes and where it starts */
const ORBITS = [
  { tilt: 1.15, turn: 0, speed: 2.7, at: 0 },
  { tilt: 1.15, turn: (Math.PI * 2) / 3, speed: 3.3, at: 2.1 },
  { tilt: 1.15, turn: (Math.PI * 4) / 3, speed: 2.2, at: 4.2 },
];
const TRAIL = 24, STEP = 0.075;   /* how many pieces a trail has, and how far back along the orbit each one is */

/* where a star on orbit `o` is at angle `a`, with the atom turned by `spin`: x and y on the canvas from its middle,
   z toward the viewer (from -1 to 1 of the radius) */
function place(o: (typeof ORBITS)[number], a: number, spin: number, R: number) {
  let x = R * Math.cos(a), y = R * Math.sin(a), z = 0;
  /* lean the plane over (about x), then face it its own way (about z) */
  const ct = Math.cos(o.tilt), st = Math.sin(o.tilt);
  let y2 = y * ct - z * st, z2 = y * st + z * ct; y = y2; z = z2;
  const cr = Math.cos(o.turn + spin * 0.35), sr = Math.sin(o.turn + spin * 0.35);
  let x2 = x * cr - y * sr; y2 = x * sr + y * cr; x = x2; y = y2;
  /* the whole atom turns slowly about its upright axis */
  const cs = Math.cos(spin), ss = Math.sin(spin);
  x2 = x * cs + z * ss; z2 = -x * ss + z * cs; x = x2; z = z2;
  /* a little perspective: what is nearer is bigger and further out */
  const f = 1 + 0.22 * (z / R);
  return { x: x * f, y: y * f, z: z / R, f };
}

function draw(a: Atom, t: number) {
  if (!inkRead) readInk();
  const S = a.size, W = Math.round(S * (window.devicePixelRatio || 1));
  if (a.c.width !== W) { a.c.width = W; a.c.height = W; }
  const g = a.c.getContext("2d"); if (!g) return;
  g.setTransform(W / S, 0, 0, W / S, 0, 0);
  g.clearRect(0, 0, S, S);
  const { r, gg, b, light } = { r: ink.r, gg: ink.g, b: ink.b, light: ink.light };
  const col = (al: number) => `rgba(${r},${gg},${b},${Math.max(0, Math.min(1, al))})`;
  const hot = (al: number) => (light ? col(al) : `rgba(255,255,255,${Math.max(0, Math.min(1, al))})`);
  g.globalCompositeOperation = light ? "source-over" : "lighter";
  const c = S / 2, R = S * 0.33, spin = t * 0.55, haze = light ? 0.35 : 1;
  /* every piece of every trail and every star, then drawn far to near */
  type Bit = { z: number; go: () => void };
  const bits: Bit[] = [];
  for (const o of ORBITS) {
    const head = o.at + t * o.speed;
    for (let k = TRAIL; k >= 1; k--) {
      const p = place(o, head - k * STEP, spin, R), q = place(o, head - (k - 1) * STEP, spin, R);
      const fade = 1 - k / (TRAIL + 1), near = 0.45 + 0.55 * ((p.z + q.z) / 4 + 0.5);
      bits.push({ z: (p.z + q.z) / 2, go: () => {
        g.strokeStyle = col(Math.pow(fade, 1.6) * near * (light ? 0.6 : 0.8));
        g.lineWidth = (0.2 + 1.0 * fade) * p.f;
        g.lineCap = "round";
        g.beginPath(); g.moveTo(c + p.x, c + p.y); g.lineTo(c + q.x, c + q.y); g.stroke();
      } });
    }
    const p = place(o, head, spin, R), near = (p.z + 1) / 2;
    bits.push({ z: p.z, go: () => {
      const rad = 0.95 * p.f + 0.3 * Math.max(0, p.z), al = 0.45 + 0.55 * near;
      const glow = g.createRadialGradient(c + p.x, c + p.y, 0, c + p.x, c + p.y, rad * 2.2);
      glow.addColorStop(0, col(0.5 * al * haze)); glow.addColorStop(1, col(0));
      g.fillStyle = glow; g.beginPath(); g.arc(c + p.x, c + p.y, rad * 2.2, 0, Math.PI * 2); g.fill();
      g.fillStyle = hot(al); g.beginPath(); g.arc(c + p.x, c + p.y, rad, 0, Math.PI * 2); g.fill();
    } });
  }
  /* the star in the middle, at depth 0: it breathes a little and its glints turn */
  bits.push({ z: 0, go: () => {
    const breathe = 1 + 0.12 * Math.sin(t * 2.3), rc = S * 0.1 * breathe;
    const glow = g.createRadialGradient(c, c, 0, c, c, rc * 2.4);
    glow.addColorStop(0, col(0.7 * haze)); glow.addColorStop(0.4, col(0.22 * haze)); glow.addColorStop(1, col(0));
    g.fillStyle = glow; g.beginPath(); g.arc(c, c, rc * 2.4, 0, Math.PI * 2); g.fill();
    g.save(); g.translate(c, c); g.rotate(t * 0.6);
    const arm = rc * (2.1 + 0.4 * Math.sin(t * 1.7));
    for (const [w, h] of [[arm, 0.4], [0.4, arm]] as const) {
      const lg = w > h ? g.createLinearGradient(-w, 0, w, 0) : g.createLinearGradient(0, -h, 0, h);
      lg.addColorStop(0, col(0)); lg.addColorStop(0.5, hot(light ? 0.7 : 0.8)); lg.addColorStop(1, col(0));
      g.fillStyle = lg; g.fillRect(-w, -h, w * 2, h * 2);
    }
    g.restore();
    g.fillStyle = hot(1); g.beginPath(); g.arc(c, c, rc * 0.62, 0, Math.PI * 2); g.fill();
  } });
  bits.sort((x, y) => x.z - y.z);
  for (const bit of bits) bit.go();
  a.drawn = true;
}

/* one clock for every atom on the page; it stops when none is going (or the page is hidden: the browser pauses it) */
function tick() {
  frame = 0;
  const t = performance.now() / 1000;
  let any = false;
  atoms.forEach((a) => { if (a.run && a.c.isConnected) { draw(a, t); any = true; } else if (!a.drawn && a.c.isConnected) draw(a, t); });
  if (any && !still()) frame = requestAnimationFrame(tick);
}
const wake = () => { if (!frame) frame = requestAnimationFrame(tick); };

/* the atom. `run`: going round (the top bar holds it still while it is hidden). */
export function Stars({ run = true, size = 24 }: { run?: boolean; size?: number }) {
  const ref = useRef<HTMLCanvasElement>(null), me = useRef<Atom | null>(null);
  useEffect(() => {
    const a: Atom = { c: ref.current!, size, run, drawn: false };
    me.current = a; atoms.add(a); wake();
    return () => { atoms.delete(a); };
  }, []);
  useEffect(() => { if (me.current) { me.current.run = run; if (run) wake(); } }, [run]);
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
export function NowLine({ on, text, since }: { on: boolean; text: string; since: number }) {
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
    if (!on) return;
    const t = setInterval(() => again((x) => x + 1), 1000);
    return () => clearInterval(t);
  }, [on]);
  if (gone && !on) return null;
  const now = words.current;
  return (
    <div class={"now-line" + (on ? "" : " leaving")} role="status" aria-live="polite">
      <Stars run={on} />
      <span class="now-words">{now.map((w, i) => <span key={w.k} class={"now-t" + (i < now.length - 1 ? " out" : now.length > 1 ? " in" : "")}>{w.t}</span>)}</span>
      {since > 0 && <span class="now-time">{took(since)}</span>}
    </div>
  );
}
