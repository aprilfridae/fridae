import { cell } from "../store";
import type { Chat } from "../store";

export const redraw = cell(0);

let xpFold: Record<string, boolean> = {};
try {
  const f = JSON.parse(localStorage.getItem("experts-shown") || "{}");
  if (f && typeof f === "object") xpFold = f;
} catch {}

export const xpAuto = new Set<string>();
export const xpOpen = (id: string, active = false) => (id in xpFold ? xpFold[id] : active || xpAuto.has(id));

export function setXpOpen(id: string, on: boolean, active = false) {
  xpAuto.delete(id);
  if (xpOpen(id, active) === !!on) return;
  if (!!on === !!active) delete xpFold[id];
  else xpFold[id] = !!on;
  if (on) grow.add("k:" + id);
  try { localStorage.setItem("experts-shown", JSON.stringify(xpFold)); } catch {}
}

export function autoXpOpen(id: string) {
  if (id in xpFold && !xpFold[id]) return;
  if (!xpAuto.has(id)) {
    xpAuto.add(id);
    grow.add("k:" + id);
    redraw.poke();
  }
}

export const grow = new Set<string>();
export const shrink = new Set<string>();
export const xpOld = new Set<string>();
export const xpTab = new Map<string, string>();
export const boxOf = (key: string) => document.getElementById((key[0] === "k" ? "kids-" : "old-") + key.slice(2));

export const xpWhen = new Map<string, number>();
export const XP_IDLE = 30 * 60 * 1000;
export const pageStart = Date.now();

export function noteWhen(chats: Chat[], saved: any[]) {
  for (const c of chats) if (c.when) xpWhen.set(c.id, c.when);
  for (const c of saved) if (c.parent && !xpWhen.has(c.id) && c.updated) xpWhen.set(c.id, c.updated * 1000);
}
