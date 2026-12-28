/* The Bots' texture: a ball lit from the upper left, in an ordered dither (a Bayer matrix) of light and dark dots. It holds no
   colour of its own, so one small picture for each size does for every project. */
const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5];
/** Dots across a face of this size: each is a whole pixel, two on a big face. */
export const dotsAcross = (size: number) => Math.round(size / (size >= 44 ? 2 : 1));

/** What the dot at a place is: 1 light, -1 dark, 0 the plain colour. */
export function dotAt(x: number, y: number, n: number): number {
  const u = ((x + 0.5) / n) * 2 - 1, v = ((y + 0.5) / n) * 2 - 1, step = (BAYER[(y % 4) * 4 + (x % 4)] + 0.5) / 16;
  const light = 1 - Math.hypot(u + 0.42, v + 0.5) / 0.95, dark = (Math.hypot(u + 0.34, v + 0.42) - 0.72) / 0.85;
  return light > 0 && light * 0.95 > step ? 1 : dark > 0 && dark * 1.05 > step ? -1 : 0;
}

const made = new Map<number, string>();
/** The picture, made once for each number of dots. "" where nothing can be drawn (a test). */
export function dither(n: number): string {
  const had = made.get(n);
  if (had !== undefined) return had;
  let url = "";
  try {
    const c = document.createElement("canvas"); c.width = c.height = n;
    const x = c.getContext("2d")!, px = x.createImageData(n, n);
    for (let i = 0; i < n * n; i++) {
      const d = dotAt(i % n, Math.floor(i / n), n);
      if (d) px.data.set(d > 0 ? [255, 255, 255, 84] : [0, 0, 0, 92], i * 4);
    }
    x.putImageData(px, 0, 0); url = c.toDataURL();
  } catch {}
  made.set(n, url);
  return url;
}
