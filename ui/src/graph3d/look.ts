/* 3D view theme color resolution, PRNG, and canvas particle/cloud textures. */
import { CanvasTexture } from "three";

export type RGB = [number, number, number];
export const light = () => document.documentElement.dataset.appearance === "light";

export function prng(seed: number) {
  let x = seed;
  const rnd = () => ((x = (x * 16807) % 2147483647) / 2147483647);
  const gauss = () => { let u = 0; while (!u) u = rnd(); return Math.sqrt(-2 * Math.log(u)) * Math.cos(6.2832 * rnd()); };
  return { rnd, gauss };
}

function cssRgb(prop: string): RGB {
  const fb = light() ? "39,39,42" : "236,236,237";
  const fn = (window as any).resolveCssRgb as ((p: string, f: string) => string) | undefined;
  const parts = (fn ? fn(prop, fb) : fb).split(",").map(Number);
  return parts.length === 3 && parts.every(isFinite) ? [parts[0] / 255, parts[1] / 255, parts[2] / 255] : [0.925, 0.925, 0.929];
}
export const inkColor = (): RGB => cssRgb("--text");
export const accentColor = (): RGB => cssRgb("--accent");

export function cloudTexture(seed: number) {
  const s = 256, cv = document.createElement("canvas"); cv.width = cv.height = s;
  const c = cv.getContext("2d")!, { rnd, gauss } = prng(seed * 7919 + 17);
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
  const t = new CanvasTexture(cv); t.needsUpdate = true;
  return t;
}

export function glowTexture() {
  const s = 128, cv = document.createElement("canvas"); cv.width = cv.height = s;
  const c = cv.getContext("2d")!, g = c.createRadialGradient(s / 2, s / 2, 0, s / 2, s / 2, s / 2);
  for (const [at, a] of [[0, 1], [0.18, 0.85], [0.42, 0.28], [0.7, 0.07], [1, 0]]) g.addColorStop(at, `rgba(255,255,255,${a})`);
  c.fillStyle = g; c.fillRect(0, 0, s, s);
  const t = new CanvasTexture(cv); t.needsUpdate = true;
  return t;
}
