/* The Bots' texture: a ball lit from the upper left, in an ordered dither (a Bayer matrix) of light and dark dots. It holds no
   colour of its own, so one small picture for each size does for every project. The rest of the page's colours wear it too (`layDither`). */
const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
/** Dots across a face of this size: each is a whole pixel, two on a big face. */
export const dotsAcross = (size: number) => Math.round(size / (size >= 44 ? 2 : 1));

const low = (x: number, y: number) => (BAYER[(y % 4) * 4 + (x % 4)] + 0.5) / 16;
/** Where the light stands over a ball, from its middle: -1 to 1 across. At rest it comes from the upper left. */
export type Lamp = { x: number; y: number };
export const REST: Lamp = { x: 0, y: 0 };
/** What the dot at a place is: 1 light, -1 dark, 0 the plain colour. `lamp`: how far the light has gone over from where it rests. */
export function dotAt(x: number, y: number, n: number, lamp: Lamp = REST): number {
  const u = ((x + 0.5) / n) * 2 - 1, v = ((y + 0.5) / n) * 2 - 1, step = low(x, y), lx = -0.52 + lamp.x * 0.74, ly = -0.66 + lamp.y * 0.6;
  const light = 1 - Math.hypot(u - lx, v - ly) / 0.82, dark = (Math.hypot(u - lx * 0.65, v - ly * 0.65) - 0.72) / 0.85;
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

/* A ball is drawn once with the light in every place it can have, side by side on one sheet. To move the light the sheet is
   pushed along: nothing is drawn or loaded while a Bot moves. */
export const ACROSS = 13, DOWN = 9;
const sheets = new Map<number, string>();
export function sheet(n: number): string {
  let url = sheets.get(n);
  if (url === undefined) sheets.set(n, (url = picture(n * ACROSS, n * DOWN, 1, (x, y) => {
    const d = dotAt(x % n, y % n, n, { x: (Math.floor(x / n) / (ACROSS - 1)) * 2 - 1, y: (Math.floor(y / n) / (DOWN - 1)) * 2 - 1 });
    return d > 0 ? LIGHT : d < 0 ? DARK : null;
  })));
  return url;
}
/** Which picture on the sheet has the light there: its column and row. */
export function frameOf(lamp: Lamp): [number, number] {
  const at = (v: number, n: number) => Math.round(((Math.max(-1, Math.min(1, v)) + 1) / 2) * (n - 1));
  return [at(lamp.x, ACROSS), at(lamp.y, DOWN)];
}

/** The same dither for everything else that is there for its colour (ui/dither.css says for what): light in one corner, dark
 *  in the other, the glow at the end of a bar, and the fall of a chart's area. */
const BUTTON = 32;
export function layDither() {
  const S = 16, T = 40, F = 88, put = (name: string, url: string) => { if (url) document.documentElement.style.setProperty(name, `url("${url}")`); };
  put("--dt-light", picture(S, S, 1, (x, y) => (0.95 - Math.hypot(x + 0.5, y + 0.5) / 15 > low(x, y) ? LIGHT : null)));
  put("--dt-dark", picture(S, S, 1, (x, y) => (0.95 - Math.hypot(S - x - 0.5, S - y - 0.5) / 14 > low(x, y) ? DARK : null)));
  put("--dt-tip", picture(T, 4, 1, (x, y) => ((x + 0.5) / T > low(x, y) ? LIGHT : null)));
  put("--dt-tail", picture(T, 4, 1, (x, y) => (0.8 - (x + 0.5) / T > low(x, y) ? DARK : null)));
  // the sky behind the name: whole at the top, then dots that thin out (the short one is for a bar without buttons under it)
  for (const [name, h] of [["--dt-sky", 47], ["--dt-sky-short", 23]] as const) put(name, picture(4, h, 2, (x, y) => (1.36 - (1.4 * (y + 0.5)) / h > low(x, y) ? [0, 0, 0, 255] : null)));
  put("--dt-ball", sheet(BUTTON));
  put("--dt-fall", picture(4, F, 2, (x, y) => (0.92 - (0.8 * (y + 0.5)) / F > low(x, y) ? [0, 0, 0, 255] : null)));
}
