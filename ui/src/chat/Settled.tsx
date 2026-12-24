/* A long agent turn is one row of the timeline, so all of it stays on the page for as long as the agent works: hundreds
   of paragraphs that are laid out and painted again with every word that arrives. Here its settled text is drawn in
   blocks, and a block far out of view is folded: everything in it but its first and last paragraph is hidden, and the
   last is padded so that the block is exactly as tall as before. Nothing moves, and nothing is lost from the page. */
import { useLayoutEffect, useRef } from "preact/hooks";
import { keep } from "./keep";
import type { Part } from "./chatStore";

const BLOCK = 12;   /* paragraphs to a block, */
const LEAST = 6;    /* or this many, where a card or a tool cuts the text off */
const LIVE = 24;    /* parts at the end of a turn that are left alone: the work goes on there */
const NEAR = 3200;  /* how far out of view, in px, a block is drawn ready (as Timeline's OVER) */

const settled = (pt: Part) =>
  pt.k === "steps" ? !pt.live
  : pt.k === "thinking" ? !pt.streaming
  : pt.k === "prose" ? !pt.streaming && !pt.unfinalized && !Object.keys(pt.pics || {}).length
  : pt.k === "tag";

/** A turn's parts in order, its settled text gathered into blocks. A block, once there, stays as it is while the turn grows. */
export function blocksOf(parts: Part[]): (Part | Part[])[] {
  const out: (Part | Part[])[] = [], end = parts.length - LIVE;
  let run: Part[] = [], words = 0;
  parts.forEach((pt, i) => {
    if (i < end && settled(pt)) {
      run.push(pt);
      if (pt.k !== "steps" && pt.k !== "thinking" && String(pt.text || "").trim()) words++;
      if (words === BLOCK) { out.push(run); run = []; words = 0; }
    } else {
      if (i < end && words >= LEAST) out.push(run); else out.push(...run);
      out.push(pt); run = []; words = 0;
    }
  });
  return out;
}

const seen = (el: Element) => (el as HTMLElement).offsetHeight > 0;
const isFolded = (el: HTMLElement) => el.classList.contains("folded");
function unfold(el: HTMLElement) {
  if (!isFolded(el)) return;
  el.classList.remove("folded");
  for (const kid of el.children as any as HTMLElement[]) if (kid.dataset.edge) { delete kid.dataset.edge; kid.style.paddingTop = ""; }
}
/* All are measured, then all are changed, so the page is laid out a few times and not once for each block. A block is
   never shorter on the way than it was: a chat at its end would be moved. */
function fold(els: HTMLElement[]) {
  const sel = getSelection(), jobs = [];
  for (const el of els) {
    if (isFolded(el) || (sel && !sel.isCollapsed && sel.containsNode(el, true))) continue;
    const kids = ([...el.children] as HTMLElement[]).filter(seen), first = kids[0], last = kids[kids.length - 1];
    if (kids.length < 3) continue;
    jobs.push({ el, first, last, tall: el.getBoundingClientRect().height, pad: last.getBoundingClientRect().top - first.getBoundingClientRect().bottom, now: 0 });
  }
  for (const j of jobs) { j.first.dataset.edge = j.last.dataset.edge = "1"; j.last.style.paddingTop = j.pad + "px"; j.el.classList.add("folded"); }
  for (const j of jobs) j.now = j.el.getBoundingClientRect().height;
  for (const j of jobs) j.last.style.paddingTop = j.pad - (j.now - j.tall) + "px";
  for (const j of jobs) j.now = j.el.getBoundingClientRect().height;
  for (const j of jobs) if (Math.abs(j.now - j.tall) > 0.5) unfold(j.el);
}

type Scroller = { els: Set<HTMLElement>; near: IntersectionObserver; size: ResizeObserver };
const scrollers = new Map<HTMLElement, Scroller>();
let held = 0;
const again = (s: Scroller, el: HTMLElement) => { s.near.unobserve(el); if (!held) s.near.observe(el); };

function scrollerOf(col: HTMLElement): Scroller {
  let s = scrollers.get(col);
  if (s) return s;
  let width = 0, calm: any = 0;
  const els = new Set<HTMLElement>();
  s = {
    els,
    near: new IntersectionObserver((entries) => {
      const far: HTMLElement[] = [];
      for (const e of entries) if (e.isIntersecting) unfold(e.target as HTMLElement); else if (seen(e.target)) far.push(e.target as HTMLElement);
      if (far.length) fold(far);
    }, { root: col.parentElement, rootMargin: NEAR + "px 0px" }),
    /* another width, or a chat that was out of sight: the heights are measured again once that has come to rest */
    size: new ResizeObserver(() => {
      const w = col.clientWidth;
      if (w === width) return;
      width = w;
      if (w) els.forEach(unfold);
      clearTimeout(calm); calm = setTimeout(() => { if (w) els.forEach((el) => again(s!, el)); }, 300);
    }),
  };
  s.size.observe(col);
  scrollers.set(col, s);
  return s;
}
function watch(el: HTMLElement) {
  const col = el.closest<HTMLElement>(".col");
  if (!col?.parentElement || typeof IntersectionObserver !== "function") return;
  const s = scrollerOf(col);
  s.els.add(el);
  return () => {
    s.near.unobserve(el); s.els.delete(el);
    if (!s.els.size) { s.near.disconnect(); s.size.disconnect(); scrollers.delete(col); }
  };
}
const all = (f: (s: Scroller, el: HTMLElement) => void) => scrollers.forEach((s) => s.els.forEach((el) => f(s, el)));

/** Keeps every block open, for what has to find its way in the text on the page. Gives back how to let go. */
export function holdOpen() {
  held++;
  all((s, el) => { s.near.unobserve(el); unfold(el); });
  return () => { if (!--held) all(again); };
}

if (typeof document !== "undefined") {
  /* what is selected can be copied, also where it runs through a folded block */
  document.addEventListener("selectionchange", () => {
    if (!scrollers.size) return;
    const sel = getSelection();
    if (sel && !sel.isCollapsed) all((_s, el) => { if (isFolded(el) && sel.containsNode(el, true)) unfold(el); });
  });
  /* other fonts, other heights */
  window.addEventListener("usertheme", () => all((s, el) => { unfold(el); again(s, el); }));
}

type Props = { parts: Part[]; v: number; draw(pt: Part): any };
export const Settled = keep(function Settled({ parts, draw }: Props) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => watch(ref.current!), []);
  useLayoutEffect(() => {
    const el = ref.current!, s = scrollers.get(el.closest<HTMLElement>(".col")!);
    if (s) { unfold(el); again(s, el); }
  });
  return <div class="settled" ref={ref}>{parts.map(draw)}</div>;
}, (a, b) => a.v === b.v && a.parts.length === b.parts.length && a.parts.every((pt, i) => pt === b.parts[i]));
