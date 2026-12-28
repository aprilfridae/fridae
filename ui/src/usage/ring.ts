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
/** Whose dot it is and how light: 1 light, 0 plain, -1 dark. Null for none, -1 as `who` for a speck of the ground. */
export function dotOf(px: number, py: number, dx: number, dy: number, size: number, beams: readonly Beam[], lamp: { x: number; y: number }): { who: number; tone: number } | null {
  const r = Math.hypot(dx, dy), { from, to } = radii(size), n = beams.length;
  if (r < from - 9 || r > to + 22) return null;
  const k = dayAt(Math.atan2(dy, dx), n), q = low(px, py);
  if (k < 0) return null;
  const i = Math.floor(k), b = beams[i], arc = ((TAU - GAP) / n) * r, across = (k - i - 0.5) * arc, half = Math.min(19, arc * 0.41), side = Math.abs(across) / half, out = r - from;
  if (b.long > 0) {
    const frays = Math.min(17, b.long * 0.36 + 3);
    if (side <= 1) {
      const there = Math.min(1, (b.long - out) / frays + 0.16, (out + 7) / 7) * b.full;
      if (there > q) {
        const at = out / b.long + (q - 0.5) * 0.1; let who = b.main;
        for (const [whose, end] of b.parts) { who = whose; if (at < end) break; }
        const p = low(px + 2, py + 1), lit = (dx * lamp.x + dy * lamp.y) / r, round = (across / half) * ((-dy * lamp.x + dx * lamp.y) / r);
        const light = 0.55 * lit + 0.35 * round + 0.35 * (out / b.long) - 0.02, dark = -0.6 * lit - 0.4 * round + 0.3 * (1 - out / b.long);
        return { who, tone: light > p ? 1 : dark > p ? -1 : 0 };
      }
    }
    /* what flies off its end */
    const past = out - b.long + frays * 0.4;
    if (past > 0 && 0.3 * Math.exp(-past / 8) * Math.exp(-Math.max(0, side - 0.7) * 1.6) * b.full > q) return { who: b.main, tone: 0 };
  }
  /* the ground: a speck here and there, so an empty day is a place too */
  return out > 0 && r < to && q < 0.05 && side < 1 ? { who: -1, tone: 0 } : null;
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
  const inks = s.ink.map((k) => [word(mix(k, black, s.dark ? 0.42 : 0.24)), word(k), word(mix(k, white, s.dark ? 0.4 : 0.34))]), speck = word(s.text, s.dark ? 34 : 46);
  const rest = { x: -0.62, y: -0.78 }, far = Math.hypot(s.lamp.x, s.lamp.y) || 1, lamp = { x: rest.x + ((s.lamp.x / far) - rest.x) * s.glow, y: rest.y + ((s.lamp.y / far) - rest.y) * s.glow };
  for (let py = 0; py < c; py++) for (let qx = 0; qx < c; qx++) {
    const d = dotOf(qx, py, (qx + 0.5) * DOT - (c * DOT) / 2, (py + 0.5) * DOT - (c * DOT) / 2, size, beams, lamp);
    if (d) px[py * c + qx] = d.who < 0 ? speck : inks[d.who][d.tone + 1];
  }
  g.putImageData(img, 0, 0);
  x.imageSmoothingEnabled = false;
  x.drawImage(sheet, Math.round((w - c * DOT) / 2), Math.round((h - c * DOT) / 2), c * DOT, c * DOT);
}
