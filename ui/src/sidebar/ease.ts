/* A list in the sidebar opens and shuts with a short ease: the list's own height grows from nothing or shrinks to
   nothing while its rows fade, so the project's box and everything under it follow its lower edge as one, and
   nothing jumps when it ends. A list longer than what can be seen still eases over no more than what can be seen
   (the rest is under the sidebar's foot already). With less motion the list is simply there, or gone. */
import { cssZoom } from "../util";
import { boxOf, grow, redraw, setProjOpen, shrink } from "./fold";

export const sideCalm = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;
let sideEase: { anims: Animation[]; tidy(): void } | null = null;   /* the ease going on */
export const isEasing = () => !!sideEase;
/* what waits until the list has been drawn again (List.tsx runs these after each draw) */
export const afterDraw: (() => void)[] = [];
/* lists whose way out starts once the list is drawn with them inert */
const leaving: string[] = [];

export function endEase() {
  const e = sideEase; if (!e) return;
  sideEase = null; e.anims.forEach((a) => { a.onfinish = null; a.cancel(); }); e.tidy();
}
const drop = (key: string) => { shrink.delete(key); };
/* A list that eases takes its gap to what is above it along, so it shrinks to nothing with it and nothing is left to
   jump when it ends. A negative margin would not do: a row of a grid is never less than nothing, so the gap (2px)
   was left over and snapped shut after the ease, and was there before an opening one started. So while the ease goes
   on the box lays its rows out with a margin above each instead of its gap. Gives each eased element its keyframes
   (open and shut) and what puts the box back as it was. */
function gapless(parent: HTMLElement, els: HTMLElement[]) {
  const cs = getComputedStyle(parent), gap = /grid|flex/.test(cs.display) ? parseFloat(cs.rowGap) || 0 : 0;
  const kids = ([...parent.children] as HTMLElement[]).filter((k) => !k.classList.contains("slide-hi"));
  const own = new Map(els.map((e) => { const c = getComputedStyle(e); return [e, { mt: parseFloat(c.marginTop) || 0, mb: parseFloat(c.marginBottom) || 0 }] as const; }));
  const was: [HTMLElement, string][] = [];
  if (gap) {
    const tops = kids.map((k) => parseFloat(getComputedStyle(k).marginTop) || 0);
    kids.forEach((k, i) => { if (i && !own.has(k)) { was.push([k, k.style.marginTop]); k.style.marginTop = tops[i] + gap + "px"; } });
    was.push([parent, parent.style.rowGap]); parent.style.rowGap = "0px";
  }
  const frames = (e: HTMLElement, h: number) => {
    const o = own.get(e)!, first = kids[0] === e;
    return { wide: { height: h + "px", marginTop: o.mt + (first ? 0 : gap) + "px", marginBottom: o.mb + "px" }, shut: { height: "0px", marginTop: "0px", marginBottom: "0px" } };
  };
  const undo = () => { for (const [k, v] of was) { if (k === parent) k.style.rowGap = v; else k.style.marginTop = v; } };
  return { frames, undo };
}

export function easeList(key: string, open: boolean, _addWas?: number | null) {
  endEase();
  const box = boxOf(key), list = document.getElementById("proj-list");
  const gone = () => { if (!open) { drop(key); redraw.poke(); } };
  if (!box || !list) { gone(); return; }
  const inner = box.firstElementChild as HTMLElement | null;
  if (sideCalm() || !box.animate || !inner) { gone(); return; }
  /* px of the page per px of the window (the text-size setting scales the page; engines differ on what a
     rectangle is measured in) */
  const lr = list.getBoundingClientRect(), s = cssZoom(), ratio = list.offsetWidth ? lr.width / list.offsetWidth : 1, z = Math.abs(ratio - s) <= Math.abs(ratio - 1) ? s : 1;
  const br = box.getBoundingClientRect(), seen = (lr.bottom - br.top) / z;
  if (seen <= 0) { gone(); return; }   /* all of it is under the foot: nothing to see */
  const full = box.offsetHeight, tall = Math.min(full, Math.max(0, seen));
  const g = gapless(box.parentElement!, [box]), { shut, wide } = g.frames(box, full);
  const timing: KeyframeAnimationOptions = { duration: Math.round(Math.max(200, Math.min(320, 150 + tall * 0.35))), easing: "cubic-bezier(0.33, 1, 0.68, 1)", fill: open ? "none" : "forwards" };
  box.classList.add("easing");
  const anims = [box.animate(open ? [shut, wide] : [wide, shut], timing),
    inner.animate(open ? [{ opacity: 0 }, { opacity: 1 }] : [{ opacity: 1 }, { opacity: 0, offset: 0.6 }, { opacity: 0 }], timing)];
  const tidy = () => { box.classList.remove("easing"); g.undo(); if (!open) drop(key); };
  sideEase = { anims, tidy };
  anims[0].onfinish = () => {
    if (sideEase && sideEase.anims === anims) sideEase = null;
    if (open) { anims.forEach((a) => a.cancel()); tidy(); return; }
    /* shut: the list goes in the same moment its ease lets go of it */
    drop(key); afterDraw.push(() => { anims.forEach((a) => a.cancel()); tidy(); }); redraw.poke();
  };
}
/* show or hide a list in the sidebar: `flip` changes what is kept, then the list eases in, or eases out and goes */
export function foldSide(key: string, shown: boolean, flip: () => void) {
  endEase();
  const node = boxOf(key);
  flip();
  if (shown && node && node.isConnected && !sideCalm()) { shrink.add(key); leaving.push(key); }
  else if (!shown) grow.add(key);
  redraw.poke();
}
/* A project's chats open or fold away: the windows of chats that go (.p-seg, between the chats that stay: the one in
   front) grow from nothing or shrink to nothing while their rows fade, so the chat in front and everything under the
   project slide with them. `key`: the project's name key (fold.ts). */
const projGrow = new Set<string>(), projLeave: string[] = [];
const segsOf = (key: string) => {
  const box = [...document.querySelectorAll<HTMLElement>("#proj-list > .pbox")].find((b) => b.dataset.fold === key);
  return box ? [...box.querySelectorAll<HTMLElement>(":scope > .p-seg")] : [];
};
export function foldProj(key: string, on: boolean) {
  endEase();
  const had = segsOf(key).length > 0;
  if (!sideCalm()) { if (on) projGrow.add(key); else if (had) { shrink.add("p:" + key); projLeave.push(key); } }
  setProjOpen(key, on);
}
function easeProj(key: string, open: boolean) {
  const segs = segsOf(key), done = () => { if (!open) { shrink.delete("p:" + key); redraw.poke(); } };
  if (!segs.length || !segs[0].animate) { done(); return; }
  const heights = segs.map((s) => s.offsetHeight), g = gapless(segs[0].parentElement!, segs);
  const tall = heights.reduce((n, h) => n + h, 0);
  const timing: KeyframeAnimationOptions = { duration: Math.round(Math.max(200, Math.min(340, 160 + tall * 0.3))), easing: "cubic-bezier(0.33, 1, 0.68, 1)", fill: open ? "none" : "forwards" };
  const anims: Animation[] = [];
  for (const [i, s] of segs.entries()) {
    const { shut, wide } = g.frames(s, heights[i]), inner = s.firstElementChild as HTMLElement | null;
    s.classList.add("easing");
    anims.push(s.animate(open ? [shut, wide] : [wide, shut], timing));
    if (inner) anims.push(inner.animate(open ? [{ opacity: 0 }, { opacity: 1 }] : [{ opacity: 1 }, { opacity: 0, offset: 0.6 }, { opacity: 0 }], timing));
  }
  const tidy = () => { segs.forEach((s) => s.classList.remove("easing")); g.undo(); if (!open) shrink.delete("p:" + key); };
  sideEase = { anims, tidy };
  anims[0].onfinish = () => {
    if (sideEase && sideEase.anims === anims) sideEase = null;
    if (open) { anims.forEach((a) => a.cancel()); tidy(); return; }
    /* shut: the chats go in the same moment the ease lets go of them */
    shrink.delete("p:" + key); afterDraw.push(() => { anims.forEach((a) => a.cancel()); tidy(); }); redraw.poke();
  };
}
/* the list was drawn: lists on their way out start their ease, lists just shown ease in */
export function drawn(addWas: number | null) {
  for (const f of afterDraw.splice(0)) f();
  for (const key of leaving.splice(0)) easeList(key, false);
  for (const key of [...grow]) if (boxOf(key)) easeList(key, true, addWas);
  grow.clear();
  for (const key of projLeave.splice(0)) easeProj(key, false);
  for (const key of [...projGrow]) easeProj(key, true);
  projGrow.clear();
}
