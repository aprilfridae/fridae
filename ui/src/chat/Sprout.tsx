/* Something that grows up out of the message box's top edge: the commands offered for "/" and the files and notes
   for "@" (Composer.tsx), the answer to a /btw question (Btw.tsx), and the menus of the box's buttons (which computer,
   which AI and model, how it works, what to add). It moves exactly as a drawer grows out of the chat bar's tab
   (PullBar.tsx), as quickly: it rises out of the middle of the box's edge as a small tab-sized bump, widening and
   growing taller at once into its full shape (settling straight onto it, never past it and back), with a hollow curve at each foot where it
   joins the edge (tab.tsx drawerPaths, standing up), and it shrinks back into the edge the same way when it goes.
   It stands in the middle of the box, so it widens evenly to both sides; or, with `align="left"`, at the box's left
   end (just past its rounded corner, over the computer chip), widening to the right. What it holds stays still where it
   will be (on the box's edge, in the middle) and the growing outline uncovers it; it shows once the shape has mostly
   grown. While it is up, something else in its place (another button's menu) makes the same outline reshape to the new
   size on the spring, what it held fading out as the new comes in, as the top bar's drawers do.
   Its glass is the message box's own, cut to the outline, and the box's line runs on round it: the stretch of the
   box's edge it stands on is covered, so the two read as one shape. With reduced motion it is simply there or not. */
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { drawerPaths } from "./tab";
import { TAB_W, TAB_H, SWAP_FADE } from "./PullBar";

/* Weighted 120Hz 2nd-order spring physics: real inertia from rest, ~5.5% organic overshoot on open/swap,
   velocity carryover between menus (Model ↔ PC ↔ Mode), and decisive cushioned close with zero end-frame hang. */
const STIFF_OPEN = 340, DAMP_OPEN = 25.0;     /* ζ ≈ 0.68: tangible physical weight, ~5.5% overshoot & crisp settle */
const STIFF_CLOSE = 380, DAMP_CLOSE = 37;     /* ζ ≈ 0.95: smooth weighty retraction without bottom bounce */
const STIFF_P = 420, DAMP_P = 34;             /* foot curve protrusion spring (settles cleanly ahead of w/h) */
const SIDE_START_W = 120;

/* Cached host box geometry updated on measure/ResizeObserver so draw/rAF never forces synchronous reflow after DOM writes */
type HostMetric = { cw: number; ch: number; cr: number };
const hostMetrics = new WeakMap<HTMLElement, HostMetric>();
function refreshHostMetrics(host: HTMLElement): HostMetric {
  const cw = host.clientWidth, ch = host.clientHeight;
  const cr = parseFloat(getComputedStyle(host).borderTopLeftRadius) || 16;
  const m = { cw, ch, cr };
  if (cw && ch) hostMetrics.set(host, m);
  return m;
}

/* the room each foot's hollow curve takes beside what it holds */
export const FOOT = 12;
/* how near the box's ends it may reach: past the box's rounded corner (16) and a little more, so a foot always lands on
   a straight stretch of the box's edge and never runs straight into the corner's curve */
const END = 24;
const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

/* The inside of the outline, feet included, meeting the host's edge cleanly (never overlapping the host's glass). */
function inside(w: number, h: number, k: number, down = false) {
  if (down) return drawerPaths(w, h, { up: false, k }).fill;
  const p = drawerPaths(w, h, { up: true, k }), base = (h - 1).toFixed(2);
  return `${p.line}L${w.toFixed(2)} ${base}L0 ${base}Z`;
}

/* Where each one stands, the box's top line is left out (chat.css, .composer::after's mask: up to two gaps, from
   --gap1l to --gap1r and --gap2l to --gap2r), and its own outline carries the line on round it: one line, never two
   drawn over each other. */
const gaps = new Map<HTMLElement, { host: HTMLElement; l: number; r: number }>();
function paintGaps(host: HTMLElement) {
  const raw = [...gaps.values()].filter((x) => x.host === host).sort((a, b) => a.l - b.l);
  const list: { l: number; r: number }[] = [];
  for (const g of raw) {
    const prev = list[list.length - 1];
    if (prev && g.l <= prev.r) prev.r = Math.max(prev.r, g.r);
    else list.push({ l: g.l, r: g.r });
  }
  const at = (i: number, side: "l" | "r") => (list[i] ? list[i][side].toFixed(2) + "px" : "calc(100% + 2px)");
  for (const i of [0, 1]) { host.style.setProperty("--gap" + (i + 1) + "l", at(i, "l")); host.style.setProperty("--gap" + (i + 1) + "r", at(i, "r")); }
}
/* (upward composer::after sits at inset: -1px so offset is 1; downward st-head::after sits at left: 0 so offset is 0) */
function edgeGap(el: HTMLElement, x: number, w: number, down = false) {
  const host = el.parentElement, was = gaps.get(el), off = down ? 0 : 1;
  const l = x + off, r = l + w;
  if (!host || (was && Math.abs(was.l - l) < 0.005 && Math.abs(was.r - r) < 0.005)) return;
  gaps.set(el, { host, l, r }); paintGaps(host);
}
function dropGap(el: HTMLElement | null) {
  const was = el && gaps.get(el);
  if (el && was) { gaps.delete(el); paintGaps(was.host); }
}

/* Unified glass sheet for all upward sprouts on a .composer host (single backdrop-filter over one closed path, zero seam). */
type SproutRect = { host: HTMLElement; x: number; w: number; h: number; padH: number; out: number; open: boolean };
const hostSprouts = new Map<HTMLElement, SproutRect>();
function paintHostGlass(host: HTMLElement) {
  const cmGlass = host.querySelector<HTMLElement>(":scope > .cm-glass");
  if (!cmGlass) return;
  const all = [...hostSprouts.values()].filter((s) => s.host === host && Math.max(0, (s.h - 1) * s.out) >= 0.5);
  if (!all.length) {
    if (cmGlass.dataset.gsig) {
      cmGlass.style.top = "";
      cmGlass.style.borderRadius = "";
      cmGlass.style.clipPath = "";
      (cmGlass.style as any).webkitClipPath = "";
      delete cmGlass.dataset.gsig;
    }
    return;
  }
  const { cw, ch, cr } = hostMetrics.get(host) || refreshHostMetrics(host);
  if (!cw || !ch) return;
  const W = cw + 2, H = ch + 2;
  const topPad = Math.ceil(Math.max(...all.map((s) => Math.max(0, s.padH - 1)))) + 2;
  const x0 = 0.5, x1 = W - 0.5, y0 = topPad + 0.5, y1 = topPad + H - 0.5;
  const R = Math.max(0, Math.min(cr - 0.5, (x1 - x0) / 2, (y1 - y0) / 2));
  const ck = R * 0.5523;
  const topLeft = x0 + R, topRight = x1 - R;

  const sorted = [...all].sort((a, b) => (b.open ? 1 : 0) - (a.open ? 1 : 0) || b.w * b.h - a.w * a.h);
  const spliced: SproutRect[] = [];
  const extra: SproutRect[] = [];
  for (const s of sorted) {
    const l = s.x + 1, r = s.x + 1 + s.w;
    const fitsTopEdge = l >= topLeft && r <= topRight;
    const overlaps = spliced.some((o) => {
      const ol = o.x + 1, or = o.x + 1 + o.w;
      return l < or && r > ol;
    });
    if (fitsTopEdge && !overlaps) spliced.push(s);
    else extra.push(s);
  }
  spliced.sort((a, b) => a.x - b.x);

  const sigParts: (string | number)[] = [W, H, topPad, +cr.toFixed(1)];
  for (const s of [...all].sort((a, b) => a.x - b.x || a.w - b.w)) {
    sigParts.push(s.x.toFixed(2), s.w.toFixed(2), s.h.toFixed(2), s.padH.toFixed(2), s.out.toFixed(4));
  }
  const sig = sigParts.join("|");
  if (cmGlass.dataset.gsig === sig) return;

  let d = `M${topLeft.toFixed(2)} ${y0.toFixed(2)}`;
  for (const sp of spliced) {
    const p = drawerPaths(sp.w, sp.h, { dx: sp.x + 1, dy: topPad + 1 - sp.h, up: true, k: sp.out });
    d += `H${(sp.x + 1).toFixed(2)}` + p.line.replace(/^M[^C]*/, "");
  }
  d += `H${topRight.toFixed(2)}`;
  d += `C${(x1 - R + ck).toFixed(2)} ${y0.toFixed(2)} ${x1.toFixed(2)} ${(y0 + R - ck).toFixed(2)} ${x1.toFixed(2)} ${(y0 + R).toFixed(2)}`;
  d += `V${(y1 - R).toFixed(2)}`;
  d += `C${x1.toFixed(2)} ${(y1 - R + ck).toFixed(2)} ${(x1 - R + ck).toFixed(2)} ${y1.toFixed(2)} ${topRight.toFixed(2)} ${y1.toFixed(2)}`;
  d += `H${topLeft.toFixed(2)}`;
  d += `C${(x0 + R - ck).toFixed(2)} ${y1.toFixed(2)} ${x0.toFixed(2)} ${(y1 - R + ck).toFixed(2)} ${x0.toFixed(2)} ${(y1 - R).toFixed(2)}`;
  d += `V${(y0 + R).toFixed(2)}`;
  d += `C${x0.toFixed(2)} ${(y0 + R - ck).toFixed(2)} ${(x0 + R - ck).toFixed(2)} ${y0.toFixed(2)} ${topLeft.toFixed(2)} ${y0.toFixed(2)}Z`;

  for (const sp of extra) {
    const p = drawerPaths(sp.w, sp.h, { dx: sp.x + 1, dy: topPad + 1 - sp.h, up: true, k: sp.out });
    const baseY = Math.min(y1, y0 + 0.5).toFixed(2);
    d += `${p.line}L${(sp.x + 1 + sp.w).toFixed(2)} ${baseY}L${(sp.x + 1).toFixed(2)} ${baseY}Z`;
  }

  cmGlass.style.top = -(topPad + 1) + "px";
  cmGlass.style.borderRadius = "0";
  const cut = `path('${d}')`;
  cmGlass.style.clipPath = cut;
  (cmGlass.style as any).webkitClipPath = cut;
  cmGlass.dataset.gsig = sig;
}
function dropHostSprout(el: HTMLElement | null) {
  const was = el && hostSprouts.get(el);
  if (el && was) { hostSprouts.delete(el); paintHostGlass(was.host); }
}

/* `kind`: which thing it holds (a menu's name); another kind in its place fades in over the last as the shape reshapes.
   `down`: grows downward out of a top bar's bottom edge instead of upward out of the message box's top edge. */
export function Sprout({ open, id, cls, kind = "", align = "center", down = false, children, onGone }: { open: boolean; id?: string; cls?: string; kind?: string; align?: "center" | "left" | "right"; down?: boolean; children: any; onGone?(): void }) {
  const box = useRef<HTMLDivElement>(null), body = useRef<HTMLDivElement>(null), glass = useRef<HTMLDivElement>(null), clip = useRef<HTMLDivElement>(null);
  const shape = useRef<SVGPathElement>(null), svg = useRef<SVGSVGElement>(null), leaveEl = useRef<HTMLDivElement>(null);
  const startW = down && align !== "center" ? SIDE_START_W : TAB_W;
  /* the outline now (w, h; p: how far out of the edge it stands, 0 flat to 1 out) and spring velocities */
  const s = useRef({ w: startW, h: TAB_H, p: 0, vw: 0, vh: 0, vp: 0 }), raf = useRef(0), running = useRef(false);
  /* the size of what it holds, a foot's room each side; `peak`: the height it grew to (shrinking away, what it holds
     fades against that) */
  const goal = useRef({ w: 0, h: 0 }), peak = useRef(TAB_H + 1);
  const live = useRef({ open, kind, align, down, onGone }), placed = useRef<HTMLDivElement | null>(null);
  live.current = { open, kind, align, down, onGone };
  /* what it holds, kept while it shrinks away after `open` went false */
  const kept = useRef<any>(children);
  if (open) kept.current = children;
  const [shown, setShown] = useState(open), [, redraw] = useState(0);
  if (open && !shown) setShown(true);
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

  /* the size wanted now: what it holds while open, else back to a tab's size lying flat in the edge. */
  const want = () => {
    const isDown = live.current.down;
    const baseW = isDown && live.current.align !== "center" ? SIDE_START_W : Math.min(TAB_W, goal.current.w || TAB_W);
    if (live.current.open && goal.current.w) return { w: goal.current.w, h: goal.current.h, p: 1 };
    return { w: baseW, h: TAB_H, p: 0 };
  };

  const draw = () => {
    const el = box.current, host = el && el.parentElement;
    if (!el || !host || !goal.current.w) return;
    const S = s.current, t = want();
    /* subpixel CSS precision (0.5px = 1 physical px on Retina) eliminates multi-frame integer-rounding holds at the end */
    const dw = +Math.max(TAB_W * 0.6, S.w).toFixed(2), dh = +Math.max(TAB_H * 0.6, S.h).toFixed(2), out = Math.max(0, S.p);
    const left = live.current.align === "left", right = live.current.align === "right", isDown = live.current.down;
    const boxH = isDown ? Math.max(1, +(dh * out).toFixed(2)) : dh;
    const room = (hostMetrics.get(host) || refreshHostMetrics(host)).cw;
    const x = left ? END : right ? Math.max(8, +(room - dw - 12).toFixed(2)) : +((room - dw) / 2).toFixed(2);
    el.style.width = dw + "px"; el.style.height = boxH + "px"; el.style.left = x + "px";
    svg.current!.setAttribute("viewBox", `0 0 ${dw} ${boxH}`);
    svg.current!.setAttribute("width", String(dw)); svg.current!.setAttribute("height", String(boxH));
    shape.current!.setAttribute("d", drawerPaths(dw, dh, { up: !isDown, k: out }).line);
    /* what it holds is clipped to the outline; downward sprouts keep their own .sp-glass while upward ones share host .cm-glass */
    const cut = `path('${inside(dw, dh, out, isDown)}')`;
    clip.current!.style.clipPath = cut;
    if (isDown && glass.current) {
      glass.current.style.clipPath = cut;
      (glass.current.style as any).webkitClipPath = cut;
    } else if (!isDown) {
      const padH = Math.max(dh, live.current.open ? Math.ceil(goal.current.h * 1.1) : peak.current);
      hostSprouts.set(el, { host, x, w: dw, h: dh, padH, out, open: live.current.open });
      paintHostGlass(host);
    }
    edgeGap(el, x, dw, isDown);
    /* how far it has grown toward what it holds, and how much of that is seen (as PullBar.tsx draw) */
    if (live.current.open) peak.current = Math.max(peak.current, t.h);
    const kindNow = live.current.open ? live.current.kind : null;
    if (watch.current !== kindNow) { watch.current = kindNow; arrived.current = false; side.current = 0; }
    /* how near the outline is to the size of what it holds, in both directions (1: there) */
    const near = 1 - Math.max(Math.abs(S.w - t.w), Math.abs(S.h - t.h)) / 48;
    if (kindNow !== null && !arrived.current) {
      if (swapped.current) { if (near > 0.88) arrived.current = true; }
      else {
        const sd = Math.abs(S.h - t.h) < 0.5 ? 0 : Math.sign(S.h - t.h);
        if (sd === 0 || (side.current && sd !== side.current)) arrived.current = true; else side.current = sd;
      }
    }
    const there = kindNow !== null && arrived.current;
    const rawK = (S.h - TAB_H) / Math.max(1, (live.current.open ? t.h : peak.current) - TAB_H);
    const k = there ? 1 : Math.max(0, Math.min(1, rawK));
    /* growing out of the edge it reveals smoothly with the weighted rise and never dims during overshoot */
    const reveal = there ? 1 : Math.max(0, Math.min(1, live.current.open && swapped.current ? near : (k - 0.16) / 0.68));
    const op = isDown
      ? reveal * (!live.current.open ? Math.min(1, out) : 1)
      : reveal * Math.min(1, out);
    /* what it holds rises and settles with subtle physical weight coupled to the spring, then snaps to crisp 1:1 at rest */
    const b = body.current!, bw = goal.current.w - 2 * FOOT;
    const mid = (v: number) => (left || (isDown && right) ? FOOT : right ? room - 12 - FOOT - v - x : (room - v) / 2 - x);
    b.style.left = mid(bw).toFixed(2) + "px"; b.style.opacity = String(op); opNow.current = op;
    if (running.current && !still()) {
      const kClamped = Math.max(0, Math.min(1.08, rawK));
      const dyNum = (1 - kClamped) * (isDown ? -10 : 12);
      const scNum = 0.965 + 0.035 * Math.min(1.025, kClamped);
      if (Math.abs(dyNum) < 0.05 && Math.abs(scNum - 1) < 0.0005) {
        if (b.style.transform) { b.style.transform = ""; b.style.transformOrigin = ""; }
      } else {
        b.style.transformOrigin = isDown ? "top center" : "bottom center";
        b.style.transform = `translate3d(0, ${dyNum.toFixed(2)}px, 0) scale(${scNum.toFixed(4)})`;
      }
    } else if (b.style.transform) {
      b.style.transform = "";
      b.style.transformOrigin = "";
    }
    /* (shrinking onto a smaller menu, the last one fades out with gentle retreat where it stood) */
    const lv = leaving.current, gone = lv ? Math.max(0, 1 - (performance.now() - lv.at) / SWAP_FADE) : 0;
    if (lv && leaveEl.current) {
      const st = leaveEl.current.style;
      st.left = mid(lv.w).toFixed(2) + "px";
      st.opacity = String(lv.op * gone);
      st.transformOrigin = isDown ? "top center" : "bottom center";
      st.transform = `scale(${(0.975 + 0.025 * gone).toFixed(4)})`;
    }
    if (lv && !gone) { leaving.current = null; redraw((n) => n + 1); }
  };
  const drawRef = useRef(draw); drawRef.current = draw;

  /* gone: the stretch of the box's edge is the box's again, and the outline starts from a flat tab next time */
  const gone = () => {
    const resetW = live.current.down && live.current.align !== "center" ? SIDE_START_W : TAB_W;
    dropGap(box.current); dropHostSprout(box.current);
    s.current = { w: resetW, h: TAB_H, p: 0, vw: 0, vh: 0, vp: 0 };
    peak.current = TAB_H + 1;
    leaving.current = null; swapped.current = false;
    setShown(false); live.current.onGone && live.current.onGone();
  };

  /* interruptible 120Hz weighted spring with fixed substeps and velocity carryover across menu swaps */
  const run = () => {
    const S = s.current;
    if (still()) {
      const t = want(); S.w = t.w; S.h = t.h; S.p = t.p; S.vw = S.vh = S.vp = 0; arrived.current = true; drawRef.current();
      if (!live.current.open) gone();
      return;
    }
    const tInit = want();
    const atRest =
      Math.abs(tInit.w - S.w) < 1.1 && Math.abs(tInit.h - S.h) < 1.1 &&
      Math.abs(S.vw) < 30 && Math.abs(S.vh) < 30 &&
      Math.abs(tInit.p - S.p) < 0.01 && Math.abs(S.vp) < 0.2;
    if (atRest && !leaving.current) {
      S.w = tInit.w; S.h = tInit.h; S.p = tInit.p; S.vw = S.vh = S.vp = 0;
      drawRef.current();
      if (!live.current.open) gone();
      return;
    }
    if (running.current) return;
    running.current = true;
    let then = performance.now();
    const step = (now: number) => {
      raf.current = 0;
      let left = Math.min(1 / 30, Math.max(0.001, (now - then) / 1000));
      then = now;
      const t = want();
      const opening = live.current.open;
      const k = opening ? STIFF_OPEN : STIFF_CLOSE;
      const c = opening ? DAMP_OPEN : DAMP_CLOSE;
      while (left > 0) {
        const dt = Math.min(0.004, left);
        left -= dt;
        S.vw += (k * (t.w - S.w) - c * S.vw) * dt; S.w += S.vw * dt;
        S.vh += (k * (t.h - S.h) - c * S.vh) * dt; S.h += S.vh * dt;
        S.vp += (STIFF_P * (t.p - S.p) - DAMP_P * S.vp) * dt; S.p += S.vp * dt;
      }
      const flatEnough = !opening && t.p === 0 && S.p <= 0.012 && Math.abs(S.h - TAB_H) < 4;
      const done = flatEnough || (
        Math.abs(t.w - S.w) < 1.1 && Math.abs(t.h - S.h) < 1.1 &&
        Math.abs(S.vw) < 30 && Math.abs(S.vh) < 30 &&
        Math.abs(t.p - S.p) < 0.01 && Math.abs(S.vp) < 0.2
      );
      if (done) {
        S.w = t.w; S.h = t.h; S.p = t.p; S.vw = S.vh = S.vp = 0;
        running.current = false;
      }
      drawRef.current();
      if (!done || leaving.current) {
        running.current = true;
        raf.current = requestAnimationFrame(step);
        return;
      }
      running.current = false;
      if (!live.current.open) gone();
    };
    raf.current = requestAnimationFrame(step);
  };
  const runRef = useRef(run); runRef.current = run;

  /* its size: what it holds, laid out on its own, and a foot's room each side; watched, so it reshapes as that changes
     (fewer commands, another AI's models) and as the box's width does */
  const measureRef = useRef(() => {});
  useLayoutEffect(() => {
    const b = body.current;
    if (!b || !drawn) return;
    const measure = measureRef.current = () => {
      /* what it holds is never wider than the box leaves room for between its rounded ends (chat.css --sp-room) */
      const host = box.current && box.current.parentElement;
      if (host) {
        const hm = refreshHostMetrics(host);
        host.style.setProperty("--sp-room", Math.max(160, hm.cw - 2 * END - 2 * FOOT) + "px");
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
  useLayoutEffect(() => () => { cancelAnimationFrame(raf.current); raf.current = 0; running.current = false; dropGap(placed.current); dropHostSprout(placed.current); }, []);

  if (!drawn) return null;
  const lv = leaving.current;
  return (
    <div class={"sprout" + (down ? " down" : "") + (cls ? " " + cls : "") + (open ? " on" : "")} id={id} ref={box}>
      {down && <div class="sp-glass" ref={glass} aria-hidden="true" />}
      <svg class="sp-shape" ref={svg} aria-hidden="true"><path class="s" ref={shape} /></svg>
      <div class="sp-clip" ref={clip}>
        <div class="sp-body" ref={body} inert={!open} aria-hidden={open ? undefined : "true"}>{open ? children : kept.current}</div>
        {lv && <div class="sp-body sp-leaving" ref={leaveEl} inert aria-hidden="true">{lv.node}</div>}
      </div>
    </div>
  );
}
