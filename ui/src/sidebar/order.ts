/* The order of the projects in each box (Games, Programs, Websites), as the user dragged them: kept per computer by
   the project's name key, since a project on two computers is one row. A project not in it yet (new, or never moved)
   comes first, in the list's own order (the most recently used first), as new projects always have. */
import { redraw } from "./fold";

let order: Record<string, string[]> = {};
try { const o = JSON.parse(localStorage.getItem("project-order") || "{}"); if (o && typeof o === "object") order = o; } catch (e) {}

/* `keys`: a box's projects in the list's order; they come back in the user's order */
export function ordered(box: string, keys: string[]): string[] {
  const kept = (Array.isArray(order[box]) ? order[box] : []).filter((k) => keys.includes(k));
  return keys.filter((k) => !kept.includes(k)).concat(kept);
}

/* `shown`: the box's projects as they are shown now; `key` goes to place `to` among the others */
export function placeAt(box: string, shown: string[], key: string, to: number) {
  const rest = shown.filter((k) => k !== key);
  rest.splice(Math.max(0, Math.min(to, rest.length)), 0, key);
  if (rest.join("\u0000") === shown.join("\u0000")) return;
  /* a project not shown now (its computer offline, say) keeps its place among the others */
  const old = Array.isArray(order[box]) ? order[box] : [], base = shown.filter((k) => !old.includes(k)).concat(old);
  let n = 0;
  order[box] = base.map((k) => (shown.includes(k) ? rest[n++] : k));
  try { localStorage.setItem("project-order", JSON.stringify(order)); } catch (e) {}
  redraw.poke();
}

/* The order of the boxes themselves (Games, Programs, Websites), as the user dragged their headings: kept per
   computer. A box not in it yet comes after those that are, in the app's own order. */
let boxes: string[] = [];
try { const o = JSON.parse(localStorage.getItem("box-order") || "[]"); if (Array.isArray(o)) boxes = o.filter((x) => typeof x === "string"); } catch (e) {}
export function boxOrder<T extends [string, string]>(all: T[]): T[] {
  const at = (k: string) => { const i = boxes.indexOf(k); return i < 0 ? boxes.length + all.findIndex((b) => b[0] === k) : i; };
  return all.slice().sort((a, b) => at(a[0]) - at(b[0]));
}
/* `shown`: the boxes as shown now (those with projects); `key` goes to place `to` among them. A box not shown now
   (no projects in it) keeps its place among the others. */
export function placeBox(shown: string[], key: string, to: number) {
  const rest = shown.filter((k) => k !== key);
  rest.splice(Math.max(0, Math.min(to, rest.length)), 0, key);
  if (rest.join("\u0000") === shown.join("\u0000")) return;
  const base = shown.filter((k) => !boxes.includes(k)).concat(boxes);
  let n = 0;
  boxes = base.map((k) => (shown.includes(k) ? rest[n++] : k));
  try { localStorage.setItem("box-order", JSON.stringify(boxes)); } catch (e) {}
  redraw.poke();
}
