/* The Bots' texture: a ball lit from the upper left, in an ordered dither (a Bayer matrix) of light and dark dots. It holds no
   colour of its own, so one small picture for each size does for every project. The rest of the page's colours wear it too (`layDither`). */
const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
/** Dots across a face of this size: each is a whole pixel, two on a big face. */
export const dotsAcross = (size: number) => Math.round(size / (size >= 44 ? 2 : 1));

const low = (x: number, y: number) => (BAYER[(y % 4) * 4 + (x % 4)] + 0.5) / 16;
/** What the dot at a place is: 1 light, -1 dark, 0 the plain colour. */
export function dotAt(x: number, y: number, n: number): number {
  const u = ((x + 0.5) / n) * 2 - 1, v = ((y + 0.5) / n) * 2 - 1, step = low(x, y);
  const light = 1 - Math.hypot(u + 0.52, v + 0.66) / 0.82, dark = (Math.hypot(u + 0.34, v + 0.42) - 0.72) / 0.85;
  return light > 0 && light * 0.95 > step ? 1 : dark > 0 && dark * 1.05 > step ? -1 : 0;
}

type Dot = readonly [number, number, number, number];
const LIGHT: Dot = [255, 255, 255, 72], DARK: Dot = [0, 0, 0, 92];
/** A picture of dots, each `big` pixels; `at` says which one stands where. "" where nothing can be drawn (a test). */
function picture(w: number, h: number, big: number, at: (x: number, y: number) => Dot | null): string {
  try {
    const c = document.createElement("canvas"); c.width = w * big; c.height = h * big;
    const x = c.getContext("2d")!, px = x.createImageData(w * big, h * big);
    for (let i = 0; i < w * h * big * big; i++) { const d = at(Math.floor((i % (w * big)) / big), Math.floor(i / (w * big) / big)); if (d) px.data.set(d, i * 4); }
    x.putImageData(px, 0, 0);
    return c.toDataURL();
  } catch { return ""; }
}

const made = new Map<number, string>();
/** A Bot's texture, made once for each number of dots. */
export function dither(n: number): string {
  let url = made.get(n);
  if (url === undefined) made.set(n, (url = picture(n, n, 1, (x, y) => { const d = dotAt(x, y, n); return d > 0 ? LIGHT : d < 0 ? DARK : null; })));
  return url;
}

/** The same dither for everything else that is there for its colour (ui/dither.css says for what): light in one corner, dark
 *  in the other, the glow at the end of a bar, and the fall of a chart's area. */
export function layDither() {
  const S = 16, T = 40, F = 88, put = (name: string, url: string) => { if (url) document.documentElement.style.setProperty(name, `url("${url}")`); };
  put("--dt-light", picture(S, S, 1, (x, y) => (0.95 - Math.hypot(x + 0.5, y + 0.5) / 15 > low(x, y) ? LIGHT : null)));
  put("--dt-dark", picture(S, S, 1, (x, y) => (0.95 - Math.hypot(S - x - 0.5, S - y - 0.5) / 14 > low(x, y) ? DARK : null)));
  put("--dt-tip", picture(T, 4, 1, (x, y) => ((x + 0.5) / T > low(x, y) ? LIGHT : null)));
  put("--dt-tail", picture(T, 4, 1, (x, y) => (0.8 - (x + 0.5) / T > low(x, y) ? DARK : null)));
  put("--dt-fall", picture(4, F, 2, (x, y) => (0.92 - (0.8 * (y + 0.5)) / F > low(x, y) ? [0, 0, 0, 255] : null)));
}
