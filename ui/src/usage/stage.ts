/* What every drawing of the days has in common: the values glide to where they belong, the pointer is followed softly, and
   nothing runs while nothing moves. The look (ring.ts) only draws. */
import { BUSY_MS, onStill, Pace, still } from "../motion";
import { listen } from "../util";

export type Days = { /** each series' values, a day each, the biggest series first */ values: readonly (readonly number[])[]; colors: readonly string[]; top: number };
export type RGB = [number, number, number];
export type Scene = { x: CanvasRenderingContext2D; w: number; h: number; /** series by day, as they stand just now */ v: number[][]; peaks: number[]; top: number; ink: RGB[]; text: RGB; back: RGB; dark: boolean;
  /** the day pointed at, gliding, and how far the light on it is up */ at: number; glow: number; /** the pointer from the middle, gliding */ lamp: { x: number; y: number }; /** 0 to 1 while it comes in */ intro: number };
export const rgba = (c: RGB, a: number) => `rgba(${c[0]},${c[1]},${c[2]},${a})`;
export const mix = (a: RGB, b: RGB, t: number): RGB => [0, 1, 2].map((i) => Math.round(a[i] + (b[i] - a[i]) * t)) as RGB;

export function stage(canvas: HTMLCanvasElement, look: (s: Scene) => void) {
  const x = canvas.getContext("2d")!, pace = new Pace(BUSY_MS / 2), one = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
  let data: Days = { values: [], colors: [], top: 1 }, v: number[][] = [], top = 1, last = 0, seen = true, began = 0, day = -1, to = { x: 0, y: 0 };
  const s: Scene = { x, w: 0, h: 0, v, peaks: [], top: 1, ink: [], text: [255, 255, 255], back: [0, 0, 0], dark: true, at: 0, glow: 0, lamp: { x: 0, y: 0 }, intro: 0 };
  const rgb = (c: string): RGB => { canvas.style.color = c; one.clearRect(0, 0, 1, 1); one.fillStyle = "#000"; one.fillStyle = getComputedStyle(canvas).color; one.fillRect(0, 0, 1, 1); canvas.style.color = ""; const d = one.getImageData(0, 0, 1, 1).data; return [d[0], d[1], d[2]]; };
  const dress = () => { s.ink = data.colors.map(rgb); s.text = rgb("var(--text)"); s.back = rgb("var(--card)"); s.dark = document.documentElement.dataset.appearance !== "light"; };
  const size = () => { const r = Math.min(3, devicePixelRatio || 1); s.w = canvas.clientWidth; s.h = canvas.clientHeight; canvas.width = Math.round(s.w * r); canvas.height = Math.round(s.h * r); x.setTransform(r, 0, 0, r, 0, 0); };
  const paint = () => { if (!s.w || !s.h || !v.length) return; s.v = v; s.top = top; x.globalAlpha = 1; x.clearRect(0, 0, s.w, s.h); look(s); };
  function frame(now: number) {
    const dt = Math.min(0.05, last ? (now - last) / 1000 : 0.016); last = now;
    const k = 1 - Math.exp(-dt * 7.5), q = 1 - Math.exp(-dt * 16); let moves = false;
    s.intro = Math.min(1, (now - began) / 1100); if (s.intro < 1) moves = true;
    data.values.forEach((row, j) => row.forEach((to, i) => { const d = to - v[j][i]; if (Math.abs(d) > data.top * 0.0006) { v[j][i] += d * k; moves = true; } else v[j][i] = to; }));
    if (Math.abs(data.top - top) > data.top * 0.001) { top += (data.top - top) * k; moves = true; } else top = data.top;
    const want = day >= 0 ? 1 : 0; s.glow += (want - s.glow) * q; if (Math.abs(want - s.glow) > 0.01) moves = true; else s.glow = want;
    if (day >= 0) { s.at += (day - s.at) * q; if (Math.abs(day - s.at) > 0.004) moves = true; else s.at = day;
      s.lamp.x += (to.x - s.lamp.x) * q; s.lamp.y += (to.y - s.lamp.y) * q; if (Math.hypot(to.x - s.lamp.x, to.y - s.lamp.y) > 0.6) moves = true; }
    paint();
    if (moves && seen && !document.hidden) pace.ask(frame); else last = 0;
  }
  function go() {
    if (still()) { v = data.values.map((r) => [...r]); top = data.top; s.intro = 1; s.glow = day >= 0 ? 1 : 0; if (day >= 0) { s.at = day; s.lamp = { ...to }; } paint(); } else pace.ask(frame);
  }
  const box = new ResizeObserver(() => { size(); paint(); });
  const view = typeof IntersectionObserver === "function" ? new IntersectionObserver(([e]) => { const was = seen; seen = e.isIntersecting; if (seen && !was) { last = 0; go(); } }) : null;
  box.observe(canvas); view?.observe(canvas);
  const again = () => { dress(); paint(); }, offs = [listen(window, "themechange", again), listen(window, "usertheme", again), onStill(go)];
  return {
    show(next: Days) {
      const n = next.values[0]?.length || 0, same = v.length === next.values.length && v[0]?.length === n;
      if (!same) { v = next.values.map(() => new Array(n).fill(0)); top = next.top; began = performance.now(); }
      data = next; s.peaks = next.values.map((r) => Math.max(0, ...r)); if (!s.w) size(); dress(); go();
    },
    /** The day pointed at, -1 for none, and where the pointer is from the middle. */
    point(i: number, lx = 0, ly = 0) { if (i >= 0) { to = { x: lx, y: ly }; if (day < 0) { s.at = i; s.lamp = { ...to }; } } day = i; go(); },
    leave() { pace.stop(); box.disconnect(); view?.disconnect(); offs.forEach((f) => f()); },
  };
}
