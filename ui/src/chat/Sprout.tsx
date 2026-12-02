/* Something that grows up out of the message box's top edge: the commands offered for "/" and the files and notes
   for "@" (Composer.tsx), the answer to a /btw question (Btw.tsx), and the menus of the box's buttons (which computer,
   which AI and model, how it works, what to add). It moves exactly as a drawer grows out of the chat bar's tab
   (PullBar.tsx), as quickly: it rises out of the middle of the box's edge as a small tab-sized bump, widening and
   growing taller at once into its full shape (settling straight onto it, never past it and back), with a hollow curve at each foot where it
   joins the edge (tab.tsx drawerPaths, standing up), and it shrinks back into the edge the same way when it goes.
   It always stands in the middle of the box, so it widens evenly to both sides. What it holds stays still where it
   will be (on the box's edge, in the middle) and the growing outline uncovers it; it shows once the shape has mostly
   grown. While it is up, something else in its place (another button's menu) makes the same outline reshape to the new
   size on the spring, what it held fading out as the new comes in, as the top bar's drawers do.
   Its glass is the message box's own, cut to the outline, and the box's line runs on round it: the stretch of the
   box's edge it stands on is covered, so the two read as one shape. With reduced motion it is simply there or not. */
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { drawerPaths } from "./tab";
import { TAB_W, TAB_H, STIFF, SWAP_FADE } from "./PullBar";

/* the top bar's spring, as quick, but damped just enough that it never goes past its size and back */
const DAMP = 2 * Math.sqrt(STIFF);

/* the room each foot's hollow curve takes beside what it holds */
export const FOOT = 12;
/* how near the box's ends it may reach: past the box's rounded corner (16) and a little more, so a foot always lands on
   a straight stretch of the box's edge and never runs straight into the corner's curve */
const END = 24;
const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

/* The inside of the outline, feet included, down to the top of the box's line (the box's own glass covers the line
   itself, so the two glasses meet edge to edge and never overlap). */
function inside(w: number, h: number, k: number) {
  const p = drawerPaths(w, h, { up: true, k }), base = (h - 1).toFixed(2);
  return `${p.line}L${w.toFixed(2)} ${base}L0 ${base}Z`;
}

/* Where each one stands, the box's top line is left out (chat.css, .composer::after's mask: up to two gaps, from
   --gap1l to --gap1r and --gap2l to --gap2r), and its own outline carries the line on round it: one line, never two
   drawn over each other. */
const gaps = new Map<HTMLElement, { host: HTMLElement; l: number; r: number }>();
function paintGaps(host: HTMLElement) {
  const list = [...gaps.values()].filter((x) => x.host === host).sort((a, b) => a.l - b.l).slice(0, 2);
  const at = (i: number, side: "l" | "r") => (list[i] ? list[i][side] + "px" : "calc(100% + 2px)");
  for (const i of [0, 1]) { host.style.setProperty("--gap" + (i + 1) + "l", at(i, "l")); host.style.setProperty("--gap" + (i + 1) + "r", at(i, "r")); }
}
/* (the line is drawn 1px outside the box's inner edge, where it stands is measured from that inner edge) */
function edgeGap(el: HTMLElement, x: number, w: number) {
  const host = el.parentElement, was = gaps.get(el);
  if (!host || (was && was.l === x + 1 && was.r === x + 1 + w)) return;
  gaps.set(el, { host, l: x + 1, r: x + 1 + w }); paintGaps(host);
}
function dropGap(el: HTMLElement | null) {
  const was = el && gaps.get(el);
  if (el && was) { gaps.delete(el); paintGaps(was.host); }
}

/* `kind`: which thing it holds (a menu's name); another kind in its place fades in over the last as the shape reshapes */
export function Sprout({ open, id, cls, kind = "", children, onGone }: { open: boolean; id?: string; cls?: string; kind?: string; children: any; onGone?(): void }) {
  const box = useRef<HTMLDivElement>(null), body = useRef<HTMLDivElement>(null), glass = useRef<HTMLDivElement>(null), clip = useRef<HTMLDivElement>(null);
  const shape = useRef<SVGPathElement>(null), svg = useRef<SVGSVGElement>(null), leaveEl = useRef<HTMLDivElement>(null);
  /* the outline now (w, h; p: how far out of the edge it stands, 0 flat to 1 out) and how fast each is changing */
  const s = useRef({ w: TAB_W, h: TAB_H, p: 0, vw: 0, vh: 0, vp: 0 }), raf = useRef(0), running = useRef(false);
  /* the size of what it holds, a foot's room each side; `peak`: the height it grew to (shrinking away, what it holds
     fades against that) */
  const goal = useRef({ w: 0, h: 0 }), peak = useRef(TAB_H + 1);
  const live = useRef({ open, kind, onGone }), placed = useRef<HTMLDivElement | null>(null);
  live.current = { open, kind, onGone };
  /* what it holds, kept while it shrinks away after `open` went false */
  const kept = useRef<any>(children);
  if (open) kept.current = children;
  const [shown, setShown] = useState(open), [, redraw] = useState(0);
  useLayoutEffect(() => { if (open && !shown) setShown(true); }, [open, shown]);
  /* drawn from the render that opens it, so what it holds is there for whoever measures it in that same render */
  const drawn = open || shown;
  /* Once its outline has reached the size of what it now holds (crossed it, coming from a bigger one or from the edge),
     that stays seen while the outline settles: its bounce dipping short would otherwise read as going back in.
     `watch`: the kind it holds now; `arrived`: whether that has; `side`: which side of its size the outline was on */
  const watch = useRef<string | null>(null), arrived = useRef(false), side = useRef(0), opNow = useRef(0);
  /* `swapped`: what it holds took another's place while it was up (rather than growing out of the edge with it) */
  const swapped = useRef(false);
  /* what the last kind held, drawn as it was and fading out over the new one */
  const leaving = useRef<{ node: any; at: number; op: number; w: number } | null>(null);
  const lastKind = useRef(kind), lastKids = useRef<any>(null), bodyW = useRef(0);
  if (open && kind !== lastKind.current) {
    if (lastKids.current && opNow.current > 0.02 && !still()) { leaving.current = { node: lastKids.current, at: performance.now(), op: opNow.current, w: bodyW.current }; swapped.current = true; }
    lastKind.current = kind;
  }
  if (open) lastKids.current = children;

  /* the size wanted now: what it holds while open, else back to a tab's size lying flat in the edge */
  const want = () => live.current.open && goal.current.w
    ? { w: goal.current.w, h: goal.current.h, p: 1 }
    : { w: Math.min(TAB_W, goal.current.w || TAB_W), h: TAB_H, p: 0 };

  const draw = () => {
    const lvNow = leaving.current;
    if (lvNow && performance.now() - lvNow.at >= SWAP_FADE) leaving.current = null;
    const el = box.current, host = el && el.parentElement;
    if (!el || !host || !goal.current.w) { leaving.current = null; return; }
    const S = s.current, t = want();
    /* whole pixels, so its feet meet the box's line exactly where the line stops (see edgeGap) */
    const w = Math.round(Math.max(TAB_W * 0.6, S.w)), h = Math.max(1, Math.round(Math.max(TAB_H * 0.6, S.h))), out = Math.max(0, S.p);
    const room = host.clientWidth, x = Math.round((room - w) / 2);
    el.style.width = w + "px"; el.style.height = h + "px"; el.style.left = x + "px";
    svg.current!.setAttribute("viewBox", `0 0 ${w} ${h}`);
    svg.current!.setAttribute("width", String(w)); svg.current!.setAttribute("height", String(h));
    shape.current!.setAttribute("d", drawerPaths(w, h, { up: true, k: out }).line);
    /* the glass, and what it holds, are the outline, feet and all, down to the box's line, where the box's own glass
       takes over: nothing in it ever crosses the line or the feet */
    const cut = `path('${inside(w, h, out)}')`;
    glass.current!.style.clipPath = cut; clip.current!.style.clipPath = cut;
    edgeGap(el, x, w);
    /* how far it has grown toward what it holds, and how much of that is seen (as PullBar.tsx draw) */
    if (live.current.open) peak.current = t.h;
    const kindNow = live.current.open ? live.current.kind : null;
    if (watch.current !== kindNow) { watch.current = kindNow; arrived.current = false; side.current = 0; }
    /* how near the outline is to the size of what it holds, in both directions (1: there) */
    const near = 1 - Math.max(Math.abs(S.w - t.w), Math.abs(S.h - t.h)) / 40;
    if (kindNow !== null && !arrived.current) {
      if (swapped.current) { if (near > 0.9) arrived.current = true; }
      else {
        const sd = Math.abs(S.h - t.h) < 0.5 ? 0 : Math.sign(S.h - t.h);
        if (sd === 0 || (side.current && sd !== side.current)) arrived.current = true; else side.current = sd;
      }
    }
    const there = kindNow !== null && arrived.current;
    const k = there ? 1 : Math.max(0, Math.min(1, (S.h - TAB_H) / Math.max(1, peak.current - TAB_H)));
    /* growing out of the edge it shows once mostly grown; taking another's place, as the outline nears its new size */
    const op = there ? 1 : Math.max(0, live.current.open && swapped.current ? near : Math.min((k - 0.55) / 0.45, live.current.open ? 1 - Math.max(0, S.h - t.h) / 40 : 1)) * Math.min(1, out);
    /* what it holds stands still in the middle of the box: placed from the box, not from the outline (each rounded on
       its own, the two would disagree by a pixel from frame to frame, and the words would shiver as it grows) */
    const b = body.current!, bw = goal.current.w - 2 * FOOT, mid = (v: number) => Math.round((room - v) / 2) - x;
    b.style.left = mid(bw) + "px"; b.style.opacity = String(op); opNow.current = op;
    /* (shrinking onto a smaller menu, the last one fades out where it stood, in the middle) */
    const lv = leaving.current, gone = lv ? Math.max(0, 1 - (performance.now() - lv.at) / SWAP_FADE) : 0;
    if (lv && leaveEl.current) { const st = leaveEl.current.style; st.left = mid(lv.w) + "px"; st.opacity = String(lv.op * gone); }
    if (lv && !gone) { leaving.current = null; redraw((n) => n + 1); }
  };
  const drawRef = useRef(draw); drawRef.current = draw;

  /* gone: the stretch of the box's edge is the box's again, and the outline starts from a flat tab next time */
  const gone = () => {
    dropGap(box.current); s.current = { w: TAB_W, h: TAB_H, p: 0, vw: 0, vh: 0, vp: 0 }; leaving.current = null; swapped.current = false;
    setShown(false); live.current.onGone && live.current.onGone();
  };

  /* the spring, run until the outline is the size wanted, in small steps of real time (as PullBar.tsx run) */
  const run = () => {
    const S = s.current;
    if (still()) {
      const t = want(); S.w = t.w; S.h = t.h; S.p = t.p; S.vw = S.vh = S.vp = 0; arrived.current = true; drawRef.current();
      if (!live.current.open) gone();
      return;
    }
    if (running.current) return;
    running.current = true;
    let then = performance.now();
    const step = (now: number) => {
      raf.current = 0;
      let left = Math.min(1 / 30, Math.max(0, (now - then) / 1000)); then = now;
      const t = want();
      while (left > 0) {
        const dt = Math.min(0.004, left); left -= dt;
        S.vw += (STIFF * (t.w - S.w) - DAMP * S.vw) * dt; S.w += S.vw * dt;
        S.vh += (STIFF * (t.h - S.h) - DAMP * S.vh) * dt; S.h += S.vh * dt;
        S.vp += (STIFF * (t.p - S.p) - DAMP * S.vp) * dt; S.p += S.vp * dt;
      }
      const done = Math.abs(t.w - S.w) < 0.3 && Math.abs(t.h - S.h) < 0.3 && Math.abs(S.vw) < 2 && Math.abs(S.vh) < 2 && Math.abs(t.p - S.p) < 0.01 && Math.abs(S.vp) < 0.1;
      if (done) { S.w = t.w; S.h = t.h; S.p = t.p; S.vw = S.vh = S.vp = 0; }
      drawRef.current();
      if (!done || leaving.current) {
        if (done && leaving.current && performance.now() - leaving.current.at >= SWAP_FADE) leaving.current = null;
        if (!done || leaving.current) { raf.current = requestAnimationFrame(step); return; }
      }
      running.current = false;
      if (!live.current.open) gone();
    };
    raf.current = requestAnimationFrame(step);
  };
  const runRef = useRef(run); runRef.current = run;

  /* its size: what it holds, laid out on its own, and a foot's room each side; watched, so it reshapes as that changes
     (fewer commands, another AI's models) and as the box's width does */
  const measureRef = useRef(() => {}), lastRoom = useRef("");
  useLayoutEffect(() => {
    const b = body.current;
    if (!b || !drawn) return;
    const measure = measureRef.current = () => {
      /* what it holds is never wider than the box leaves room for between its rounded ends (chat.css --sp-room) */
      const host = box.current && box.current.parentElement;
      if (host) {
        const nextRoom = Math.max(160, host.clientWidth - 2 * END - 2 * FOOT) + "px";
        if (nextRoom !== lastRoom.current) { lastRoom.current = nextRoom; host.style.setProperty("--sp-room", nextRoom); }
      }
      const bw = Math.ceil(b.offsetWidth), bh = Math.ceil(b.offsetHeight);
      if (!bw || !bh) return;
      bodyW.current = bw;
      goal.current = { w: bw + FOOT * 2, h: bh };
      drawRef.current(); runRef.current();
    };
    measure();
    const ro = new ResizeObserver(measure); ro.observe(b);
    const host = box.current && box.current.parentElement; if (host) ro.observe(host);
    return () => ro.disconnect();
  }, [drawn]);
  /* (another kind in its place is measured at once, before it is drawn against the last one's size) */
  useLayoutEffect(() => { if (drawn) { measureRef.current(); runRef.current(); } }, [open, drawn, kind]);
  useLayoutEffect(() => { const el = box.current; if (el) placed.current = el; });
  useLayoutEffect(() => () => { cancelAnimationFrame(raf.current); raf.current = 0; running.current = false; dropGap(placed.current); }, []);

  if (!drawn) return null;
  const lv = leaving.current;
  return (
    <div class={"sprout" + (cls ? " " + cls : "") + (open ? " on" : "")} id={id} ref={box}>
      <div class="sp-glass" ref={glass} aria-hidden="true" />
      <svg class="sp-shape" ref={svg} aria-hidden="true"><path class="s" ref={shape} /></svg>
      <div class="sp-clip" ref={clip}>
        <div class="sp-body" ref={body} inert={!open} aria-hidden={open ? undefined : "true"}>{open ? children : kept.current}</div>
        {lv && <div class="sp-body sp-leaving" ref={(el) => { (leaveEl as any).current = el; if (el) el.querySelectorAll("[id]").forEach((n) => n.removeAttribute("id")); }} inert aria-hidden="true">{lv.node}</div>}
      </div>
    </div>
  );
}
