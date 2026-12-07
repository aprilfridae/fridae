/* Lazy loader for ui/graph3d.js, plus shared DPI, reduced-motion, listener, and 60Hz layout helpers for Overview. */
import type * as G3 from "../graph3d/index";
import { store } from "../store";
import { cssZoom } from "../util";

export type Mod = typeof G3;
let loading: Promise<Mod> | null = null;
export let g3: Mod | null = null;

export function load3d(): Promise<Mod> {
  if (!loading) {
    const src = new URL(import.meta.url.includes("/chunks/") ? "../graph3d.js" : "graph3d.js", import.meta.url).href;
    loading = (import(src) as Promise<Mod>).then((m) => (g3 = m), (e) => { loading = null; throw e; });
  }
  return loading;
}

export function sharp() {
  const density = window.devicePixelRatio || 1, scale = store.get().scale, z = (scale > 0 ? scale : 100) / 100;
  return cssZoom() !== 1 ? density * cssZoom() : Math.min(3, Math.max(density, density * z));
}

export function stepPaced(L: G3.Layout | null, still: boolean, now: number, clock: { last: number; acc: number }): number {
  if (!L || L.asleep) { clock.last = 0; clock.acc = 0; return 0; }
  if (still) { clock.last = 0; clock.acc = 0; const t0 = performance.now(); while (L.step() && performance.now() - t0 < 5); return L.asleep ? 1 : 2; }
  const dt = clock.last && now > clock.last ? Math.min(50, now - clock.last) : 16.667;
  clock.last = now; clock.acc = Math.min(34, clock.acc + dt);
  let steps = 0, alive = !L.asleep;
  while (clock.acc >= 16.667 && steps < 2) { clock.acc -= 16.667; alive = L.step(); steps++; if (!alive) break; }
  return alive ? 1 : 0;
}

export function watchMotion(onChange: (still: boolean) => void) {
  const m = window.matchMedia("(prefers-reduced-motion: reduce)");
  onChange(m.matches);
  const f = () => onChange(m.matches);
  m.addEventListener("change", f);
  return () => m.removeEventListener("change", f);
}

export function onEv(off: (() => void)[], target: EventTarget, name: string, fn: (ev: any) => void) {
  target.addEventListener(name, fn);
  off.push(() => target.removeEventListener(name, fn));
}
