/* How the 3D views look: the colours, the soft dot every point is drawn with, and whether the window is in its light
   or dark theme.
   One small palette of calm colours that sit together, not a rainbow: dusk blue, clay, teal, ochre, heather, sage,
   rose and moss, plus a warm grey for Fridae's own. Each category of the Knowledge map (and each project of the Chats
   graph) takes one; a section inside a category only steps its colour a little lighter or darker, never to another
   hue. The dark theme's colours are lighter so they glow on the night sky; the light theme's are deeper so they read
   on a pale one. Past the eighth, a colour comes round again a step lighter or darker. */
import * as THREE from "three";

/* the window shows the light theme (index.html's applyTheme marks the page) */
export const light = () => document.documentElement.dataset.appearance === "light";

/* dusk blue, clay, teal, ochre, heather, sage, rose, moss */
export const PALETTE_DARK = ["#6f9de2", "#dc8a68", "#4fb5a6", "#d2a648", "#9c8ae2", "#7cba68", "#dc82a9", "#b2b257"];
export const PALETTE_LIGHT = ["#3d6fb6", "#b45a3c", "#1f8a7e", "#a87a1c", "#6c5ab0", "#4b8a3c", "#a84f7b", "#7a7f22"];
/* the warm grey of Fridae's own notes (and of what belongs to no category) */
const NEUTRAL_DARK = "#b9b4aa", NEUTRAL_LIGHT = "#77736b";
/* where a category of the vault goes in the palette when its colour is free; any other takes the next free one */
export const PREFER: Record<string, number> = { "Roblox": 0, "Art and assets": 1, "Coding workflow": 2, "Documents": 3, "Product and UX research": 4,
  "Writing": 5, "UI and UX": 6, "Cloud GPUs": 7 };
/* the categories drawn in the warm grey */
export const NEUTRAL = new Set(["Fridae", "Other"]);
/* how much a section, or a colour come round again, is stepped lighter (+) or darker (-) */
const STEPS = [0, 0.14, -0.14, 0.26, -0.26, 0.07, -0.07, 0.2, -0.2];

export type RGB = [number, number, number];
function hex(h: string): RGB { const n = parseInt(h.slice(1), 16); return [(n >> 16 & 255) / 255, (n >> 8 & 255) / 255, (n & 255) / 255]; }
/* `c` a step lighter (t > 0, towards white) or darker (t < 0, towards black), keeping its hue */
export function tone(c: RGB, t: number): RGB {
  if (!t) return [c[0], c[1], c[2]];
  return t > 0 ? [c[0] + (1 - c[0]) * t, c[1] + (1 - c[1]) * t, c[2] + (1 - c[2]) * t] : [c[0] * (1 + t), c[1] * (1 + t), c[2] * (1 + t)];
}
/* the k-th lightness step (0: the colour itself) */
export const step = (k: number) => STEPS[k % STEPS.length] * (k >= STEPS.length ? 0.6 : 1);
/* the i-th colour of the palette as r, g, b from 0 to 1 (-1: the warm grey, -2: the warm grey a step apart); past
   the eighth, the same colours a step lighter or darker each time round */
export function groupColor(i: number, lit = light()): RGB {
  if (i < 0) return tone(hex(lit ? NEUTRAL_LIGHT : NEUTRAL_DARK), i === -1 ? 0 : lit ? 0.3 : -0.3);
  const list = lit ? PALETTE_LIGHT : PALETTE_DARK, round = Math.floor(i / list.length);
  return tone(hex(list[i % list.length]), round ? (round % 2 ? -0.22 : 0.18) * (lit ? 1 : 0.8) : 0);
}
/* Each category's place in the palette, in the order given: a known one where it prefers when that is free, Fridae's
   and Other in the warm grey (Other a step apart), any other the next colour no category here has taken. */
export function paletteOf(categories: string[]) {
  const out = new Map<string, number>(), taken = new Set<number>();
  for (const c of categories) if (c in PREFER && !NEUTRAL.has(c) && !taken.has(PREFER[c])) { out.set(c, PREFER[c]); taken.add(PREFER[c]); }
  const n = PALETTE_DARK.length; let next = 0, extra = 0;
  for (const c of categories) {
    if (out.has(c)) continue;
    if (NEUTRAL.has(c)) { out.set(c, c === "Fridae" ? -1 : -2); continue; }
    while (next < n && taken.has(next)) next++;
    if (next < n) { out.set(c, next); taken.add(next); next++; } else out.set(c, n + extra++);
  }
  return out;
}
/* the text colour as r, g, b from 0 to 1 */
export function inkColor(): RGB {
  const c = new THREE.Color(getComputedStyle(document.documentElement).getPropertyValue("--text").trim() || "#ececed");
  return [c.r, c.g, c.b];
}

/* the theme's accent colour as r, g, b from 0 to 1: the one colour the maps' notes, threads and nebulas are drawn
   in. (A theme may give it in any CSS form, oklch too, so the page itself turns it into r, g, b.) */
let accentSaid = "", accentRgb: RGB = [0.93, 0.93, 0.93];
export function accentColor(): RGB {
  const said = getComputedStyle(document.documentElement).getPropertyValue("--accent").trim() || "#ececed";
  if (said === accentSaid) return [accentRgb[0], accentRgb[1], accentRgb[2]];
  const cv = document.createElement("canvas"); cv.width = cv.height = 1;
  const c = cv.getContext("2d", { willReadFrequently: true })!;
  c.fillStyle = "#ececed"; c.fillStyle = said; c.fillRect(0, 0, 1, 1);
  const d = c.getImageData(0, 0, 1, 1).data;
  accentSaid = said; accentRgb = [d[0] / 255, d[1] / 255, d[2] / 255];
  return [accentRgb[0], accentRgb[1], accentRgb[2]];
}

/* a wisp of gas for the nebulas: many faint soft blobs heaped round the middle (lumpy, not a disc), fading to nothing
   well inside its edge. `seed` makes each of the few kinds its own shape. */
export function cloudTexture(seed: number) {
  const s = 256, cv = document.createElement("canvas"); cv.width = cv.height = s;
  const c = cv.getContext("2d")!;
  let x = seed * 7919 + 17; const rnd = () => ((x = (x * 16807) % 2147483647) / 2147483647);
  const gauss = () => { let u = 0; while (!u) u = rnd(); return Math.sqrt(-2 * Math.log(u)) * Math.cos(6.2832 * rnd()); };
  for (let i = 0; i < 70; i++) {
    const cx = s / 2 + gauss() * s * 0.13, cy = s / 2 + gauss() * s * 0.13, r = s * (0.06 + rnd() * 0.2);
    const g = c.createRadialGradient(cx, cy, 0, cx, cy, r);
    g.addColorStop(0, "rgba(255,255,255,0.13)"); g.addColorStop(1, "rgba(255,255,255,0)");
    c.fillStyle = g; c.fillRect(0, 0, s, s);
  }
  c.globalCompositeOperation = "destination-in";
  const m = c.createRadialGradient(s / 2, s / 2, s * 0.15, s / 2, s / 2, s / 2);
  m.addColorStop(0, "rgba(0,0,0,1)"); m.addColorStop(1, "rgba(0,0,0,0)");
  c.fillStyle = m; c.fillRect(0, 0, s, s);
  const t = new THREE.CanvasTexture(cv); t.needsUpdate = true;
  return t;
}

/* the soft round dot: full in the middle, fading to nothing at its edge, with no ring or fringe */
export function glowTexture() {
  const s = 128, cv = document.createElement("canvas"); cv.width = cv.height = s;
  const c = cv.getContext("2d")!, g = c.createRadialGradient(s / 2, s / 2, 0, s / 2, s / 2, s / 2);
  g.addColorStop(0, "rgba(255,255,255,1)"); g.addColorStop(0.18, "rgba(255,255,255,0.85)"); g.addColorStop(0.42, "rgba(255,255,255,0.28)");
  g.addColorStop(0.7, "rgba(255,255,255,0.07)"); g.addColorStop(1, "rgba(255,255,255,0)");
  c.fillStyle = g; c.fillRect(0, 0, s, s);
  const t = new THREE.CanvasTexture(cv); t.needsUpdate = true;
  return t;
}
