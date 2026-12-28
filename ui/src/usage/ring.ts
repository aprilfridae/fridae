/* The days as a ring: they go round like the hours of a clock, each a beam outwards in the colours of its parts, the biggest
   at the root. Drawn in the Bots' dither (ui/botDither.ts): every dot is one plain colour, lighter where the light is and
   darker where it is not, and a beam ends by falling apart into dots. The light comes from the upper left, or from where the
   pointer is. `dotOf` says what stands at a place; the rest puts it on the canvas. */
import { low } from "../ui/botDither";
import { mix, type RGB, type Scene } from "./stage";

/** A dot, in pixels: as fine as the screen shows it sharp. */
const dotNow = () => ((globalThis.devicePixelRatio || 1) >= 2 ? 1.5 : 2);
const TAU = Math.PI * 2, TOP = -Math.PI / 2;
/** The open place at the top, between today and the first day. */
export const GAP = Math.PI * 0.07;
/** Big days are drawn in, so a quiet one is still a beam beside one a hundred times as big. (There is no axis: the numbers say it.) */
export const heightOf = (v: number, top: number) => (Math.max(0, v) / Math.max(top, 1e-9)) ** 0.4;
export const radii = (size: number) => ({ from: size * 0.205, to: size / 2 - 17 });

/** The day at an angle (0 to the right, clockwise), as a number with its place inside the day; -1 in the gap. */
export function dayAt(angle: number, n: number): number {
  const a = (((angle - TOP) % TAU) + TAU) % TAU, k = ((a - GAP / 2) / (TAU - GAP)) * n;
  return k >= 0 && k < n ? k : -1;
}

export type Beam = { /** how far it reaches, in pixels */ long: number; /** its parts from the root outwards: whose, and where each ends (0 to 1) */ parts: [number, number][]; /** the biggest part's */ main: number; /** 0 to 1: how much of it is there while another day is pointed at */ full: number };
/** Where a dot is, seen from the ring: worked out once for a size and a number of days. */
type Place = { r: number; day: number; /** from the middle of its beam, -1 to 1 at the edges */ side: number; nx: number; ny: number };
export function placeOf(dx: number, dy: number, size: number, n: number): Place | null {
  const r = Math.hypot(dx, dy), { from, to } = radii(size);
  if (r < from - 9 || r > to + 22) return null;
  const k = dayAt(Math.atan2(dy, dx), n);
  if (k < 0) return null;
  const arc = ((TAU - GAP) / n) * r, day = Math.floor(k);
  return { r, day, side: ((k - day - 0.5) * arc) / Math.min(19, arc * 0.41), nx: dx / r, ny: dy / r };
}
/** What stands there: 0 nothing, 1 a speck of the ground, else 2 and up: `whose * 3`, and 0, 1 or 2 for dark, plain and light.
 *  `q` and `p`: the dither at the place, and at one beside it. */
export function dotOf(r: number, side: number, nx: number, ny: number, q: number, p: number, b: Beam, from: number, to: number, lx: number, ly: number): number {
  const out = r - from, wide = side < 0 ? -side : side;
  if (b.long > 0) {
    const frays = Math.min(17, b.long * 0.36 + 3);
    if (wide <= 1 && (b.long - out) / frays + 0.16 > 0) {
      const there = Math.min(1, (b.long - out) / frays + 0.16, (out + 7) / 7) * b.full;
      if (there > q) {
        const at = out / b.long + (q - 0.5) * 0.1; let who = b.main;
        for (let i = 0; i < b.parts.length; i++) { who = b.parts[i][0]; if (at < b.parts[i][1]) break; }
        const lit = nx * lx + ny * ly, round = side * (nx * ly - ny * lx);
        return 2 + who * 3 + (0.55 * lit + 0.35 * round + 0.35 * (out / b.long) - 0.02 > p ? 2 : -0.6 * lit - 0.4 * round + 0.3 * (1 - out / b.long) > p ? 0 : 1);
      }
    }
    /* what flies off its end */
    const past = out - b.long + frays * 0.4;
    if (past > 0 && past < 40 && 0.3 * Math.exp(-past / 8 - Math.max(0, wide - 0.7) * 1.6) * b.full > q) return 2 + b.main * 3 + 1;
  }
  /* the ground: a speck here and there, so an empty day is a place too */
  return out > 0 && r < to && q < 0.05 && wide < 1 ? 1 : 0;
}

/** The places of a whole picture, in the order `dotOf` takes them. */
let map: { key: string; at: Uint32Array; day: Uint8Array; v: Float32Array } | null = null;
function placesOf(c: number, dot: number, size: number, n: number) {
  const key = [c, dot, size, n].join();
  if (map?.key === key) return map;
  const at: number[] = [], day: number[] = [], v: number[] = [];
  for (let y = 0; y < c; y++) for (let x = 0; x < c; x++) {
    const p = placeOf((x + 0.5) * dot - (c * dot) / 2, (y + 0.5) * dot - (c * dot) / 2, size, n);
    if (p) { at.push(y * c + x); day.push(p.day); v.push(p.r, p.side, p.nx, p.ny, low(x, y), low(x + 2, y + 1)); }
  }
  return (map = { key, at: Uint32Array.from(at), day: Uint8Array.from(day), v: Float32Array.from(v) });
}

let sheet: HTMLCanvasElement | null = null;
export function ring(s: Scene) {
  const { x, w, h, v } = s, size = Math.min(w, h), n = v[0].length, c = Math.floor(size / dotNow()), DOT = dotNow(), { from, to } = radii(size);
  sheet ||= document.createElement("canvas");
  if (sheet.width !== c || sheet.height !== c) sheet.width = sheet.height = c;
  const g = sheet.getContext("2d")!, img = g.createImageData(c, c), px = new Uint32Array(img.data.buffer);
  const beams: Beam[] = Array.from({ length: n }, (_, i) => {
    const sum = v.reduce((a, r) => a + r[i], 0), t = Math.min(1, Math.max(0, s.intro * 2.2 - (i / n) * 1.2)), up = 1 - (1 - t) ** 3;
    let end = 0, main = 0; const parts: [number, number][] = [];
    v.forEach((r, j) => { if (r[i] > 0) { end += r[i] / sum; parts.push([j, end]); if (r[i] > v[main][i]) main = j; } });
    return { long: sum > 0 ? Math.max(9, heightOf(sum, s.top) * (to - from)) * up : 0, parts, main, full: 1 - 0.74 * s.glow * (1 - Math.max(0, 1 - Math.abs(i - s.at))) };
  });
  const word = ([r, gr, b]: RGB, a = 255) => ((a << 24) | (b << 16) | (gr << 8) | r) >>> 0, white: RGB = [255, 255, 255], black: RGB = [0, 0, 0];
  const inks = s.ink.flatMap((k) => [word(mix(k, black, s.dark ? 0.42 : 0.24)), word(k), word(mix(k, white, s.dark ? 0.4 : 0.34))]), speck = word(s.text, s.dark ? 34 : 46);
  const rest = { x: -0.62, y: -0.78 }, far = Math.hypot(s.lamp.x, s.lamp.y) || 1, lamp = { x: rest.x + ((s.lamp.x / far) - rest.x) * s.glow, y: rest.y + ((s.lamp.y / far) - rest.y) * s.glow };
  const { at, day, v: e } = placesOf(c, DOT, size, n);
  for (let k = 0, o = 0; k < at.length; k++, o += 6) {
    const d = dotOf(e[o], e[o + 1], e[o + 2], e[o + 3], e[o + 4], e[o + 5], beams[day[k]], from, to, lamp.x, lamp.y);
    if (d) px[at[k]] = d === 1 ? speck : inks[d - 2];
  }
  g.putImageData(img, 0, 0);
  x.imageSmoothingEnabled = false;
  x.drawImage(sheet, Math.round((w - c * DOT) / 2), Math.round((h - c * DOT) / 2), c * DOT, c * DOT);
}
