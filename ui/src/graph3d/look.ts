/* How the 3D views look: each group's colour, the soft round glow every point is drawn with, and whether the window
   is in its light or dark theme. */
import * as THREE from "three";

/* the window shows the light theme (index.html's applyTheme marks the page) */
export const light = () => document.documentElement.dataset.appearance === "light";

/* Colours with some life in them, natural rather than neon: mint, apricot, sky, rose, sun, lavender, lagoon, lime,
   coral, periwinkle, sage and peach. On the dark theme they glow; on the light one the same colours, deeper, so they
   read on a pale sky. Past these, more are made by turning round the colour wheel. */
const DARK = ["#7fdcae", "#f7ae72", "#8fbaff", "#f492b6", "#ffd56e", "#b9a1ff", "#6fd7e2", "#c8e67b", "#ff9480", "#a3a8ff", "#a9d4a0", "#ffc29a"];
const LIGHT = ["#1f9a64", "#d16f22", "#2f6fd6", "#c94477", "#b88a05", "#7152d1", "#14909e", "#6c9a17", "#d24b34", "#4a54d6", "#4f8a45", "#c46a2e"];

function hex(h: string): [number, number, number] { const n = parseInt(h.slice(1), 16); return [(n >> 16 & 255) / 255, (n >> 8 & 255) / 255, (n & 255) / 255]; }
/* the i-th group's colour as r, g, b from 0 to 1 */
export function groupColor(i: number, lit = light()): [number, number, number] {
  const list = lit ? LIGHT : DARK;
  if (i < list.length) return hex(list[i]);
  const c = new THREE.Color().setHSL(((i * 137.508) % 360) / 360, lit ? 0.62 : 0.72, lit ? 0.4 : 0.72);
  return [c.r, c.g, c.b];
}
/* the text colour as r, g, b from 0 to 1, for what is not a group's (the chats on Overview's graph) */
export function inkColor(): [number, number, number] {
  const c = new THREE.Color(getComputedStyle(document.documentElement).getPropertyValue("--text").trim() || "#ececed");
  return [c.r, c.g, c.b];
}

/* the soft round glow: bright in the middle, fading to nothing at its edge */
export function glowTexture() {
  const s = 128, cv = document.createElement("canvas"); cv.width = cv.height = s;
  const c = cv.getContext("2d")!, g = c.createRadialGradient(s / 2, s / 2, 0, s / 2, s / 2, s / 2);
  g.addColorStop(0, "rgba(255,255,255,1)"); g.addColorStop(0.18, "rgba(255,255,255,0.85)"); g.addColorStop(0.42, "rgba(255,255,255,0.28)");
  g.addColorStop(0.7, "rgba(255,255,255,0.07)"); g.addColorStop(1, "rgba(255,255,255,0)");
  c.fillStyle = g; c.fillRect(0, 0, s, s);
  const t = new THREE.CanvasTexture(cv); t.needsUpdate = true;
  return t;
}
