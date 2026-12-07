import { cssZoom } from "../util";
import { boxOf, grow, redraw, shrink } from "./fold";

export const sideCalm = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;
let sideEase: { anims: Animation[]; tidy(): void } | null = null;
export const isEasing = () => !!sideEase;
export const afterDraw: (() => void)[] = [];
const leaving: string[] = [];

export function endEase() {
  const e = sideEase;
  if (!e) return;
  sideEase = null;
  e.anims.forEach((a) => { a.onfinish = null; a.cancel(); });
  e.tidy();
}

function gapless(parent: HTMLElement, el: HTMLElement) {
  const cs = getComputedStyle(parent), gap = /grid|flex/.test(cs.display) ? parseFloat(cs.rowGap) || 0 : 0;
  const kids = ([...parent.children] as HTMLElement[]).filter((k) => !k.classList.contains("slide-hi"));
  const ec = getComputedStyle(el), mt = parseFloat(ec.marginTop) || 0, mb = parseFloat(ec.marginBottom) || 0;
  const was: [HTMLElement, string][] = [];
  if (gap) {
    const tops = kids.map((k) => parseFloat(getComputedStyle(k).marginTop) || 0);
    kids.forEach((k, i) => {
      if (i && k !== el) { was.push([k, k.style.marginTop]); k.style.marginTop = tops[i] + gap + "px"; }
    });
    was.push([parent, parent.style.rowGap]);
    parent.style.rowGap = "0px";
  }
  const frames = (h: number) => ({
    wide: { height: h + "px", marginTop: mt + (kids[0] === el ? 0 : gap) + "px", marginBottom: mb + "px" },
    shut: { height: "0px", marginTop: "0px", marginBottom: "0px" },
  });
  const undo = () => {
    for (const [k, v] of was) { if (k === parent) k.style.rowGap = v; else k.style.marginTop = v; }
  };
  return { frames, undo };
}

export function easeList(key: string, open: boolean) {
  endEase();
  const box = boxOf(key), list = document.getElementById("proj-list");
  const gone = () => { if (!open) { shrink.delete(key); redraw.poke(); } };
  if (!box || !list) { gone(); return; }
  const inner = box.firstElementChild as HTMLElement | null;
  if (sideCalm() || !box.animate || !inner) { gone(); return; }
  const lr = list.getBoundingClientRect(), s = cssZoom();
  const ratio = list.offsetWidth ? lr.width / list.offsetWidth : 1;
  const z = Math.abs(ratio - s) <= Math.abs(ratio - 1) ? s : 1;
  const seen = (lr.bottom - box.getBoundingClientRect().top) / z;
  if (seen <= 0) { gone(); return; }
  const full = box.offsetHeight, tall = Math.min(full, Math.max(0, seen));
  const g = gapless(box.parentElement!, box), { shut, wide } = g.frames(full);
  const timing: KeyframeAnimationOptions = {
    duration: Math.round(Math.max(200, Math.min(320, 150 + tall * 0.35))),
    easing: "cubic-bezier(0.33, 1, 0.68, 1)",
    fill: open ? "none" : "forwards",
  };
  box.classList.add("easing");
  const anims = [
    box.animate(open ? [shut, wide] : [wide, shut], timing),
    inner.animate(open ? [{ opacity: 0 }, { opacity: 1 }] : [{ opacity: 1 }, { opacity: 0, offset: 0.6 }, { opacity: 0 }], timing),
  ];
  const tidy = () => { box.classList.remove("easing"); g.undo(); if (!open) shrink.delete(key); };
  sideEase = { anims, tidy };
  anims[0].onfinish = () => {
    if (sideEase?.anims === anims) sideEase = null;
    if (open) { anims.forEach((a) => a.cancel()); tidy(); return; }
    shrink.delete(key);
    afterDraw.push(() => { anims.forEach((a) => a.cancel()); tidy(); });
    redraw.poke();
  };
}

export function foldSide(key: string, shown: boolean, flip: () => void) {
  endEase();
  const node = boxOf(key);
  flip();
  if (shown && node?.isConnected && !sideCalm()) { shrink.add(key); leaving.push(key); }
  else if (!shown) grow.add(key);
  redraw.poke();
}

export function drawn() {
  for (const f of afterDraw.splice(0)) f();
  for (const key of leaving.splice(0)) easeList(key, false);
  for (const key of [...grow]) if (boxOf(key)) easeList(key, true);
  grow.clear();
}
