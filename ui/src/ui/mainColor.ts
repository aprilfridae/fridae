/* A project's main colour, for its Bot's face: the one the user gave it; with a picture for an icon, the colour that
   stands out in the picture. */
import { cell } from "../store";
import type { ProjectBadge } from "../sidebar/badge";

const found = cell<Record<string, string>>({}), asked = new Set<string>();

/** The colour that stands out among pixels (RGBA): vivid ones count for more, near white and near black for little. "" when
    there is none to speak of. Never so light that white eyes are lost on it. */
export function standsOut(px: ArrayLike<number>): string {
  const bins = new Map<number, [number, number, number, number]>();
  for (let i = 0; i + 3 < px.length; i += 4) {
    if (px[i + 3] < 128) continue;
    const r = px[i], g = px[i + 1], b = px[i + 2], hi = Math.max(r, g, b), lo = Math.min(r, g, b), vivid = hi ? (hi - lo) / hi : 0;
    const w = 0.02 + vivid * vivid * (hi / 255), key = ((r >> 5) << 6) | ((g >> 5) << 3) | (b >> 5), c = bins.get(key) || [0, 0, 0, 0];
    c[0] += w; c[1] += r * w; c[2] += g * w; c[3] += b * w; bins.set(key, c);
  }
  let best: [number, number, number, number] | null = null;
  for (const c of bins.values()) if (!best || c[0] > best[0]) best = c;
  if (!best) return "";
  let rgb = [best[1], best[2], best[3]].map((v) => v / best![0]);
  const light = (0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2]) / 255;
  if (light > 0.6) rgb = rgb.map((v) => (v * 0.6) / light); else if (light < 0.2) rgb = rgb.map((v) => v + (0.2 - light) * 255);
  return "#" + rgb.map((v) => Math.round(Math.min(255, v)).toString(16).padStart(2, "0")).join("");
}

function read(icon: string) {
  if (asked.has(icon)) return; asked.add(icon);
  const img = new Image();
  img.onload = () => {
    try {
      const c = document.createElement("canvas"); c.width = c.height = 28;
      const x = c.getContext("2d", { willReadFrequently: true })!; x.drawImage(img, 0, 0, 28, 28);
      const hex = standsOut(x.getImageData(0, 0, 28, 28).data); if (hex) found.set({ ...found.get(), [icon]: hex });
    } catch {}
  };
  img.src = icon;
}
export function useMainColor(badge: ProjectBadge): string {
  const all = found.use(), icon = badge.icon || "";
  if (!icon.startsWith("data:image/")) return badge.bg;
  if (!all[icon]) read(icon);
  return all[icon] || badge.bg;
}
