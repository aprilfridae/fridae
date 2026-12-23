import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { drawerPaths } from "./tab";
import { TAB_W, TAB_H, SWAP_FADE, setClipPath, stepSpring } from "./PullBar";
import { still } from "../motion";

const STIFF_OPEN = 340, DAMP_OPEN = 25.0, STIFF_CLOSE = 380, DAMP_CLOSE = 37, STIFF_P = 420, DAMP_P = 34;
const SIDE_START_W = 120, END = 24;
export const FOOT = 12;

type HostMetric = { cw: number; ch: number; cr: number };
const hostMetrics = new WeakMap<HTMLElement, HostMetric>();
function refreshHostMetrics(host: HTMLElement): HostMetric {
  const m = { cw: host.clientWidth, ch: host.clientHeight, cr: parseFloat(getComputedStyle(host).borderTopLeftRadius) || 16 };
  if (m.cw && m.ch) hostMetrics.set(host, m);
  return m;
}

function inside(w: number, h: number, k: number, down = false) {
  if (down) return drawerPaths(w, h, { up: false, k }).fill;
  const p = drawerPaths(w, h, { up: true, k }), base = (h - 1).toFixed(2);
  return `${p.line}L${w.toFixed(2)} ${base}L0 ${base}Z`;
}

const gaps = new Map<HTMLElement, { host: HTMLElement; l: number; r: number }>();
function paintGaps(host: HTMLElement) {
  const list: { l: number; r: number }[] = [];
  for (const g of [...gaps.values()].filter((x) => x.host === host).sort((a, b) => a.l - b.l)) {
    const prev = list[list.length - 1];
    if (prev && g.l <= prev.r) prev.r = Math.max(prev.r, g.r);
    else list.push({ l: g.l, r: g.r });
  }
  const at = (i: number, side: "l" | "r") => (list[i] ? list[i][side].toFixed(2) + "px" : "calc(100% + 2px)");
  for (const i of [0, 1]) { host.style.setProperty(`--gap${i + 1}l`, at(i, "l")); host.style.setProperty(`--gap${i + 1}r`, at(i, "r")); }
  if (list.length) host.dataset.gapped = "1";
  else delete host.dataset.gapped;
}
function edgeGap(el: HTMLElement, x: number, w: number, down = false) {
  const host = el.parentElement, was = gaps.get(el), l = x + (down ? 0 : 1), r = l + w;
  if (!host || (was && Math.abs(was.l - l) < 0.005 && Math.abs(was.r - r) < 0.005)) return;
  gaps.set(el, { host, l, r }); paintGaps(host);
}
function dropGap(el: HTMLElement | null) { const was = el && gaps.get(el); if (el && was) { gaps.delete(el); paintGaps(was.host); } }

type SproutRect = { host: HTMLElement; x: number; w: number; h: number; padH: number; out: number; open: boolean };
const hostSprouts = new Map<HTMLElement, SproutRect>();
function paintHostGlass(host: HTMLElement) {
  const cmGlass = host.querySelector<HTMLElement>(":scope > .cm-glass");
  if (!cmGlass) return;
  const all = [...hostSprouts.values()].filter((s) => s.host === host && Math.max(0, (s.h - 1) * s.out) >= 0.5);
  if (!all.length) {
    if (cmGlass.dataset.gsig) {
      cmGlass.style.top = cmGlass.style.borderRadius = "";
      setClipPath(cmGlass, "");
      delete cmGlass.dataset.gsig;
    }
    return;
  }
  const { cw, ch, cr } = hostMetrics.get(host) || refreshHostMetrics(host);
  if (!cw || !ch) return;
  const W = cw + 2, H = ch + 2, topPad = Math.ceil(Math.max(...all.map((s) => Math.max(0, s.padH - 1)))) + 2;
  const x0 = 0.5, x1 = W - 0.5, y0 = topPad + 0.5, y1 = topPad + H - 0.5;
  const R = Math.max(0, Math.min(cr - 0.5, (x1 - x0) / 2, (y1 - y0) / 2)), ck = R * 0.5523;
  const topLeft = x0 + R, topRight = x1 - R;

  const spliced: SproutRect[] = [], extra: SproutRect[] = [];
  for (const s of [...all].sort((a, b) => +b.open - +a.open || b.w * b.h - a.w * a.h)) {
    const l = s.x + 1, r = l + s.w;
    if (l >= topLeft && r <= topRight && !spliced.some((o) => l < o.x + 1 + o.w && r > o.x + 1)) spliced.push(s);
    else extra.push(s);
  }
  spliced.sort((a, b) => a.x - b.x);

  const sig = [W, H, topPad, +cr.toFixed(1), ...[...all].sort((a, b) => a.x - b.x || a.w - b.w).flatMap((s) => [s.x.toFixed(2), s.w.toFixed(2), s.h.toFixed(2), s.padH.toFixed(2), s.out.toFixed(4)])].join("|");
  if (cmGlass.dataset.gsig === sig) return;

  const f = (v: number) => v.toFixed(2);
  let d = `M${f(topLeft)} ${f(y0)}`;
  for (const sp of spliced) {
    const p = drawerPaths(sp.w, sp.h, { dx: sp.x + 1, dy: topPad + 1 - sp.h, up: true, k: sp.out });
    d += `H${f(sp.x + 1)}` + p.line.replace(/^M[^C]*/, "");
  }
  d += `H${f(topRight)}C${f(x1 - R + ck)} ${f(y0)} ${f(x1)} ${f(y0 + R - ck)} ${f(x1)} ${f(y0 + R)}V${f(y1 - R)}` +
    `C${f(x1)} ${f(y1 - R + ck)} ${f(x1 - R + ck)} ${f(y1)} ${f(topRight)} ${f(y1)}H${f(topLeft)}` +
    `C${f(x0 + R - ck)} ${f(y1)} ${f(x0)} ${f(y1 - R + ck)} ${f(x0)} ${f(y1 - R)}V${f(y0 + R)}` +
    `C${f(x0)} ${f(y0 + R - ck)} ${f(x0 + R - ck)} ${f(y0)} ${f(topLeft)} ${f(y0)}Z`;
  for (const sp of extra) {
    const p = drawerPaths(sp.w, sp.h, { dx: sp.x + 1, dy: topPad + 1 - sp.h, up: true, k: sp.out });
    const baseY = f(Math.min(y1, y0 + 0.5));
    d += `${p.line}L${f(sp.x + 1 + sp.w)} ${baseY}L${f(sp.x + 1)} ${baseY}Z`;
  }
  cmGlass.style.top = -(topPad + 1) + "px";
  cmGlass.style.borderRadius = "0";
  setClipPath(cmGlass, `path('${d}')`);
  cmGlass.dataset.gsig = sig;
}
function dropHostSprout(el: HTMLElement | null) { const was = el && hostSprouts.get(el); if (el && was) { hostSprouts.delete(el); paintHostGlass(was.host); } }

export function Sprout({ open, id, cls, kind = "", align = "center", down = false, children, onGone }: {
  open: boolean; id?: string; cls?: string; kind?: string; align?: "center" | "left" | "right"; down?: boolean; children: any; onGone?(): void;
}) {
  const box = useRef<HTMLDivElement>(null), body = useRef<HTMLDivElement>(null), glass = useRef<HTMLDivElement>(null), clip = useRef<HTMLDivElement>(null);
  const shape = useRef<SVGPathElement>(null), svg = useRef<SVGSVGElement>(null), leaveEl = useRef<HTMLDivElement>(null);
  const startW = down && align !== "center" ? SIDE_START_W : TAB_W;
  const s = useRef({ w: startW, h: TAB_H, p: 0, vw: 0, vh: 0, vp: 0 }), raf = useRef(0), running = useRef(false);
  const goal = useRef({ w: 0, h: 0 }), peak = useRef(TAB_H + 1);
  const live = useRef({ open, kind, align, down, onGone }), placed = useRef<HTMLDivElement | null>(null);
  live.current = { open, kind, align, down, onGone };
  const kept = useRef<any>(children);
  if (open) kept.current = children;
  const [shown, setShown] = useState(open), [, redraw] = useState(0);
  if (open && !shown) setShown(true);
  const drawn = open || shown;

  const watch = useRef<string | null>(null), arrived = useRef(false), side = useRef(0), opNow = useRef(0), swapped = useRef(false);
  const leaving = useRef<{ node: any; at: number; op: number; w: number } | null>(null);
  const feedbackSwap = useRef(false);
  const lastKind = useRef(kind), lastKids = useRef<any>(null), bodyW = useRef(0);
  if (open && kind !== lastKind.current) {
    feedbackSwap.current = shown && (kind === "feedback" || lastKind.current === "feedback");
    if (lastKids.current && opNow.current > 0.02 && !still()) {
      leaving.current = { node: lastKids.current, at: performance.now(), op: opNow.current, w: bodyW.current };
      swapped.current = true;
    }
    lastKind.current = kind;
  }
  if (open) lastKids.current = children;

  const want = () => {
    const baseW = live.current.down && live.current.align !== "center" ? SIDE_START_W : Math.min(TAB_W, goal.current.w || TAB_W);
    return live.current.open && goal.current.w ? { w: goal.current.w, h: goal.current.h, p: 1 } : { w: baseW, h: TAB_H, p: 0 };
  };

  const draw = () => {
    const el = box.current, host = el?.parentElement;
    if (!el || !host || !goal.current.w) return;
    const S = s.current, t = want();
    const dw = +Math.max(TAB_W * 0.6, S.w).toFixed(2), dh = +Math.max(TAB_H * 0.6, S.h).toFixed(2), out = Math.max(0, S.p);
    const left = live.current.align === "left", right = live.current.align === "right", isDown = live.current.down;
    const boxH = isDown ? Math.max(1, +(dh * out).toFixed(2)) : dh;
    const room = (hostMetrics.get(host) || refreshHostMetrics(host)).cw;
    const x = left ? END : right ? Math.max(8, +(room - dw - 12).toFixed(2)) : +((room - dw) / 2).toFixed(2);
    Object.assign(el.style, { width: dw + "px", height: boxH + "px", left: x + "px" });
    svg.current!.setAttribute("viewBox", `0 0 ${dw} ${boxH}`);
    svg.current!.setAttribute("width", String(dw)); svg.current!.setAttribute("height", String(boxH));
    shape.current!.setAttribute("d", drawerPaths(dw, dh, { up: !isDown, k: out }).line);
    const cut = `path('${inside(dw, dh, out, isDown)}')`;
    clip.current!.style.clipPath = cut;
    if (isDown && glass.current) setClipPath(glass.current, cut);
    else if (!isDown) {
      hostSprouts.set(el, { host, x, w: dw, h: dh, padH: Math.max(dh, live.current.open ? Math.ceil(goal.current.h * 1.1) : peak.current), out, open: live.current.open });
      paintHostGlass(host);
    }
    edgeGap(el, x, dw, isDown);
    if (live.current.open) peak.current = Math.max(peak.current, t.h);
    const kindNow = live.current.open ? live.current.kind : null;
    if (watch.current !== kindNow) { watch.current = kindNow; arrived.current = false; side.current = 0; }
    const fadeDistance = feedbackSwap.current && kindNow === "feedback" ? 112 : 48;
    const near = 1 - Math.max(Math.abs(S.w - t.w), Math.abs(S.h - t.h)) / fadeDistance;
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
    const reveal = there ? 1 : Math.max(0, Math.min(1, live.current.open && swapped.current ? near : (k - 0.16) / 0.68));
    const op = reveal * (isDown && live.current.open ? 1 : Math.min(1, out));
    const b = body.current!, bw = goal.current.w - 2 * FOOT;
    const mid = (v: number) => (left || (isDown && right) ? FOOT : right ? room - 12 - FOOT - v - x : (room - v) / 2 - x);
    b.style.left = mid(bw).toFixed(2) + "px"; b.style.opacity = String(op); opNow.current = op;
    if (running.current && !still()) {
      const kC = Math.max(0, Math.min(1.08, rawK)), dyNum = (1 - kC) * (isDown ? -10 : 12), scNum = 0.965 + 0.035 * Math.min(1.025, kC);
      if (Math.abs(dyNum) < 0.05 && Math.abs(scNum - 1) < 0.0005) { b.style.transform = b.style.transformOrigin = ""; }
      else { b.style.transformOrigin = isDown ? "top center" : "bottom center"; b.style.transform = `translate3d(0, ${dyNum.toFixed(2)}px, 0) scale(${scNum.toFixed(4)})`; }
    } else if (b.style.transform) b.style.transform = b.style.transformOrigin = "";
    const lv = leaving.current, goneP = lv ? Math.max(0, 1 - (performance.now() - lv.at) / SWAP_FADE) : 0;
    if (lv && leaveEl.current) {
      Object.assign(leaveEl.current.style, {
        left: mid(lv.w).toFixed(2) + "px", opacity: String(lv.op * goneP),
        transformOrigin: isDown ? "top center" : "bottom center", transform: `scale(${(0.975 + 0.025 * goneP).toFixed(4)})`,
      });
    }
    if (lv && !goneP) { leaving.current = null; redraw((n) => n + 1); }
  };
  const drawRef = useRef(draw); drawRef.current = draw;

  const gone = () => {
    const resetW = live.current.down && live.current.align !== "center" ? SIDE_START_W : TAB_W;
    dropGap(box.current); dropHostSprout(box.current);
    s.current = { w: resetW, h: TAB_H, p: 0, vw: 0, vh: 0, vp: 0 };
    peak.current = TAB_H + 1; leaving.current = null; swapped.current = false;
    setShown(false); live.current.onGone?.();
  };

  const isSettled = (S: typeof s.current, t: { w: number; h: number; p: number }) =>
    Math.abs(t.w - S.w) < 1.1 && Math.abs(t.h - S.h) < 1.1 && Math.abs(S.vw) < 30 && Math.abs(S.vh) < 30 && Math.abs(t.p - S.p) < 0.01 && Math.abs(S.vp) < 0.2;

  const run = () => {
    const S = s.current, tInit = want();
    if (still() || (isSettled(S, tInit) && !leaving.current)) {
      Object.assign(S, { w: tInit.w, h: tInit.h, p: tInit.p, vw: 0, vh: 0, vp: 0 });
      if (still()) arrived.current = true;
      drawRef.current();
      if (!live.current.open) gone();
      return;
    }
    if (running.current) return;
    running.current = true;
    let then = performance.now();
    const step = (now: number) => {
      raf.current = 0;
      let left = Math.min(1 / 30, Math.max(0.001, (now - then) / 1000)); then = now;
      // A tall picker collapsing to a single line must not bounce below the text.
      const t = want(), opening = live.current.open, morph = opening && feedbackSwap.current;
      const k = morph ? 625 : opening ? STIFF_OPEN : STIFF_CLOSE;
      const c = morph ? 50 : opening ? DAMP_OPEN : DAMP_CLOSE;
      while (left > 0) { const dt = Math.min(0.004, left); left -= dt; stepSpring(S, t.w, t.h, k, c, dt, t.p, STIFF_P, DAMP_P); }
      const done = (!opening && t.p === 0 && S.p <= 0.012 && Math.abs(S.h - TAB_H) < 4) || isSettled(S, t);
      if (done) { Object.assign(S, { w: t.w, h: t.h, p: t.p, vw: 0, vh: 0, vp: 0 }); running.current = false; }
      drawRef.current();
      if (!done || leaving.current) { running.current = true; raf.current = requestAnimationFrame(step); return; }
      running.current = false;
      if (!live.current.open) gone();
    };
    raf.current = requestAnimationFrame(step);
  };
  const runRef = useRef(run); runRef.current = run;

  const measureRef = useRef(() => {});
  useLayoutEffect(() => {
    const b = body.current;
    if (!b || !drawn) return;
    const measure = measureRef.current = () => {
      const host = box.current?.parentElement;
      if (host) host.style.setProperty("--sp-room", Math.max(160, refreshHostMetrics(host).cw - 2 * END - 2 * FOOT) + "px");
      const bw = Math.ceil(b.offsetWidth), bh = Math.ceil(b.offsetHeight);
      if (!bw || !bh) return;
      bodyW.current = bw; goal.current = { w: bw + FOOT * 2, h: bh };
      drawRef.current(); runRef.current();
    };
    measure();
    const ro = new ResizeObserver(measure); ro.observe(b);
    if (box.current?.parentElement) ro.observe(box.current.parentElement);
    return () => ro.disconnect();
  }, [drawn]);
  useLayoutEffect(() => { if (drawn) { measureRef.current(); runRef.current(); } }, [open, drawn, kind]);
  useLayoutEffect(() => { if (box.current) placed.current = box.current; });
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
