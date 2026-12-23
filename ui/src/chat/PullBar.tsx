import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { cell } from "../store";
import { pal, palView, closePalette } from "../palette/state";
import { TabShape, drawerPaths, drawerRadius } from "./tab";

export const TAB_W = 148, TAB_H = 16, STIFF = 380, DAMP = 30, SWAP_FADE = 140;
const TOP = 48, FOOT_W = 64, FOOT_H = 16, SHEET_STIFF = 580, SHEET_DAMP = 48.2;

export const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
const noHover = () => typeof matchMedia === "function" && matchMedia("(hover: none)").matches;
export const setClipPath = (el: HTMLElement, cut: string) => { el.style.clipPath = cut; (el.style as any).webkitClipPath = cut; };
export function stepSpring(
  s: { w: number; h: number; vw: number; vh: number; p?: number; vp?: number },
  tw: number, th: number, k: number, c: number, dt: number, tp?: number, kp = k, cp = c,
) {
  s.vw += (k * (tw - s.w) - c * s.vw) * dt; s.w += s.vw * dt;
  s.vh += (k * (th - s.h) - c * s.vh) * dt; s.h += s.vh * dt;
  if (tp !== undefined && s.p !== undefined && s.vp !== undefined) { s.vp += (kp * (tp - s.p) - cp * s.vp) * dt; s.p += s.vp * dt; }
}

const UP = <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2 5.5l2.5-2.5L7 5.5" /></svg>;
const DOWN = <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2 3.5l2.5 2.5L7 3.5" /></svg>;

function withFoot(w: number, h: number, at: { dx: number; dy?: number; k: number; flushLeft?: boolean }, f: number) {
  const p = drawerPaths(w, h, at);
  if (f < 0.01 || w < FOOT_W + 60) return p;
  const dy = at.dy || 0, r = drawerRadius(w, h);
  const fx = +(at.dx + (at.flushLeft ? (w - 2 * r - FOOT_W) / 2 : (w - FOOT_W) / 2)).toFixed(2);
  const t = drawerPaths(FOOT_W, FOOT_H, { dx: fx, dy: dy + (h - 1) * at.k, k: f });
  return { ...p, line: p.line.replace(/H(-?[\d.]+)/, (_m, rx) => `H${fx}` + t.line.replace(/^M[^C]*/, "") + `H${rx}`), fill: p.fill + t.fill };
}

/* `most` and `least` bound a "fit" drawer's height (by default it is never under 60px). `clip` keeps a centred drawer's
   contents between its walls while it morphs, as the message box's sprouts do, for words that run its whole width. */
export type Drawer = {
  w: number; h: number | "fit"; body: any; most?: number; least?: number; lockWidth?: boolean; fill?: boolean; dim?: boolean;
  align?: "center" | "left" | "right"; noFoot?: boolean; clip?: boolean; dismiss?(): void; stay?: string;
} | null;

const reaches = new Map<HTMLElement, number>();
export const drawerReach = () => { let r = 0; reaches.forEach((v, el) => { if (el.offsetParent) r = Math.max(r, v); }); return r; };

const said = cell<{ keep: string; text: string; n: number } | null>(null);
let sayN = 0, bodyN = 0;
export function sayInTab(keep: string, text: string) { said.set({ keep, text, n: ++sayN }); }

function fitOf(kid: HTMLElement): number {
  const part = kid.querySelector<HTMLElement>("[data-fit]");
  if (!part || part.parentElement !== kid) return kid.offsetHeight;
  const cs = getComputedStyle(part), inner = part.firstElementChild as HTMLElement | null;
  let h = 0;
  for (const c of Array.from(kid.children) as HTMLElement[]) {
    h += c === part ? (inner?.offsetHeight || 0) + parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom) + parseFloat(cs.borderTopWidth) + parseFloat(cs.borderBottomWidth) : c.offsetHeight;
  }
  return h;
}
const bodyKeys = new WeakMap<object, string>();
const bodyKey = (t: any) => {
  if (!t || (typeof t !== "object" && typeof t !== "function")) return "b:" + String(t);
  let k = bodyKeys.get(t); if (!k) bodyKeys.set(t, (k = "b" + ++bodyN)); return k;
};

export function PullBar({ keep, what, bar, cls, start, onTuck, onPull, pullOpen, keepTab, hideTab, drawer, children }: {
  keep: string; what: string; bar: string; cls?: string; start?: boolean; onTuck?(): void; onPull?(): void; pullOpen?: boolean; keepTab?: boolean; hideTab?: boolean; drawer?: Drawer; children: any;
}) {
  const [savedOut, setOut] = useState(() => { try { const v = localStorage.getItem(keep); return v === null ? !!start : v === "1"; } catch { return !!start; } });
  const out = !hideTab && !onPull && savedOut;
  const expanded = onPull ? !!pullOpen : out;
  const drag = useRef<number | null>(null);
  const [moving, setMoving] = useState(false);
  const outRef = useRef(out); outRef.current = out;
  const me = useRef<HTMLDivElement>(null), glass = useRef<HTMLDivElement>(null), edge = useRef<SVGPathElement>(null);
  const tab = useRef<HTMLButtonElement>(null), box = useRef<HTMLDivElement>(null), dimEl = useRef<HTMLDivElement>(null);
  const sayEl = useRef<HTMLSpanElement>(null), foot = useRef<HTMLButtonElement>(null), leaveBox = useRef<HTMLDivElement>(null);
  const menu = useRef(false), alignMode = useRef<"center" | "left" | "right">("center");

  const ps = pal.use(), P = palView.Body;
  if (ps.open && ps.host === keep && P) drawer = { w: 660, h: "fit", most: 560, fill: true, dim: true, dismiss: () => closePalette(true), body: <P drawer /> };
  const sy = said.use(), say = sy?.keep === keep ? sy : null, sayRef = useRef(say); sayRef.current = say;

  const size = useRef({ w: TAB_W, h: TAB_H, vw: 0, vh: 0, p: !hideTab && (keepTab || noHover() || out) ? 1 : 0, vp: 0 });
  const raf = useRef(0), running = useRef(false), peak = useRef(TAB_H + 1);
  const foldT = useRef(0), hov = useRef(false), keys = useRef(false), leaveT = useRef(0);
  const [shown, setShown] = useState<Drawer>(null), shownRef = useRef<Drawer>(null); shownRef.current = shown;
  const live = useRef<Drawer>(null); live.current = drawer || null;
  const leavingRef = useRef<{ d: NonNullable<Drawer>; at: number; op: number; dim: number } | null>(null), [, redraw] = useState(0);
  const drawn = useRef<Drawer>(null), opNow = useRef(0), dimNow = useRef(0), watch = useRef<any>(null), arrived = useRef(false), side = useRef(0);
  const layout = useRef({ left: 0, right: 0, top: 0, bottom: 0, width: 800, height: 0, dockTop: 0, ready: false });
  const fitH = useRef(200), fitDirty = useRef(true), lockedW = useRef(0), glassBottom = useRef(-1);

  const measureLayout = () => {
    const el = me.current, main = el?.parentElement;
    if (!el || !main) return;
    const b = el.getBoundingClientRect();
    if (b.width <= 0) return;
    const dock = main.querySelector(":scope > .dock, .dir-chat-pane > .dock") as HTMLElement | null;
    layout.current = { left: b.left, right: b.right, top: b.top, bottom: b.bottom, width: b.width, height: b.height, dockTop: dock ? dock.getBoundingClientRect().top : main.getBoundingClientRect().bottom, ready: true };
  };
  const room = () => { if (!layout.current.ready) measureLayout(); return Math.max(120, layout.current.dockTop - (layout.current.bottom - 1) - 14); };
  const targetWidth = (d: NonNullable<Drawer>, W: number, align: "center" | "left" | "right") =>
    Math.max(TAB_W, Math.min(d.w, W - (align === "center" ? 32 : 24)));
  const applyKid = (kid: HTMLElement | null, d: Drawer, targetW: number) => {
    if (!kid) return;
    if (d?.lockWidth && targetW > 0) {
      const wPx = targetW + "px";
      if (kid.style.width !== wPx) kid.style.width = wPx;
      if (kid.style.flex !== "none") kid.style.flex = "none";
    } else if (kid.style.width || kid.style.flex) {
      kid.style.width = ""; kid.style.flex = "";
    }
    if (d) {
      const mh = d.h === "fit" && !d.fill ? Math.min(room(), d.most || Infinity) + "px" : "";
      if (kid.style.maxHeight !== mh) kid.style.maxHeight = mh;
    }
  };
  const closingState = (d: Drawer) => {
    const mode = alignMode.current, targetAlign: "center" | "left" | "right" = d?.align || "center";
    return { mode, targetAlign, closingSide: mode !== "center" && (!d || targetAlign !== mode), closingCenter: mode === "center" && !!d && targetAlign !== "center" };
  };

  const want = (forceFit = false) => {
    if (!layout.current.ready) measureLayout();
    const d = live.current, W = layout.current.width || 800, { targetAlign, closingSide, closingCenter } = closingState(d);
    if (closingSide) return { w: 120, h: TAB_H, p: size.current.h < 38 ? 0 : 1 };
    if (closingCenter) return { w: TAB_W, h: TAB_H, p: size.current.h < 38 ? 0 : 1 };
    if (!d) {
      const p = sayRef.current || (!hideTab && (keepTab || outRef.current || hov.current || keys.current || noHover())) ? 1 : 0;
      return { w: sayRef.current && sayEl.current ? Math.max(TAB_W, Math.min(W - 32, sayEl.current.offsetWidth + 44)) : TAB_W, h: TAB_H, p };
    }
    const tw = targetWidth(d, W, targetAlign);
    if (d.lockWidth) lockedW.current = tw;
    let h = d.h as number;
    if (d.h === "fit") {
      const kid = box.current?.firstElementChild as HTMLElement | null;
      if (kid && (forceFit || fitDirty.current)) {
        applyKid(kid, d, tw);
        fitH.current = (d.fill ? fitOf(kid) : kid.offsetHeight) + 1;
        fitDirty.current = false;
      }
      h = Math.min(room(), d.most || Infinity, Math.max(d.least ?? 60, kid ? fitH.current : 200));
    }
    return { w: tw, h, p: 1 };
  };

  const draw = (prefit?: { w: number; h: number; p: number }) => {
    const el = me.current, g = glass.current;
    if (!el || !g) return;
    if (!layout.current.ready) measureLayout();
    if (!layout.current.ready) return;
    const t = prefit ?? want(), b = layout.current, w = b.width, h = b.height, s = size.current;
    const dw = Math.max(TAB_W * 0.6, s.w), dh = Math.max(TAB_H * 0.6, s.h);
    const { mode, closingSide, closingCenter } = closingState(live.current), closing = closingSide || closingCenter, flushLeft = mode === "left";
    el.classList.toggle("lit", !!live.current || !!sayRef.current || (hideTab ? s.p > 0.02 && s.h > TAB_H + 1 : s.p > 0.02 || outRef.current));
    const x = flushLeft ? 0 : mode === "right" ? Math.max(8, +(w - dw - 12).toFixed(2)) : +((w - dw) / 2).toFixed(2);
    const outP = Math.max(0, s.p), oh = dh * outP;
    if (tab.current) Object.assign(tab.current.style, { left: x + "px", width: dw + "px", height: oh.toFixed(2) + "px" });
    if (live.current && !closing) peak.current = t.h;
    const kind = closing ? null : live.current?.body.type || null;
    if (watch.current !== kind) { watch.current = kind; arrived.current = false; side.current = 0; }
    if (kind && !arrived.current) {
      const sd = Math.abs(dh - t.h) < 0.5 ? 0 : Math.sign(dh - t.h);
      if (sd === 0 || (side.current && sd !== side.current)) arrived.current = true; else side.current = sd;
    }
    const there = !!kind && arrived.current, k = there ? 1 : Math.max(0, Math.min(1, (dh - TAB_H) / Math.max(1, peak.current - TAB_H)));
    if (live.current && !closing) menu.current = !!live.current.dismiss && !live.current.noFoot;
    const f = menu.current && dw >= FOOT_W + 60 ? Math.max(0, Math.min(1, (k - 0.6) / 0.4)) * outP : 0, r = drawerRadius(dw, dh);
    const p = withFoot(dw, dh, { dx: x, k: outP, flushLeft }, f);
    edge.current?.setAttribute("d", (flushLeft ? p.line : `M0 0.5H${x}L` + p.line.slice(1)) + `H${w.toFixed(2)}`);
    // Keep the frosted-glass backing box stable while animating so the GPU
    // allocates the backdrop-filter surface once instead of every frame.
    const rawBottom = Math.ceil(Math.max(0, oh + FOOT_H * f + 2));
    const needBottom = running.current
      ? Math.max(glassBottom.current, rawBottom, live.current && !closing ? Math.ceil(t.h + FOOT_H + 2) : 0)
      : rawBottom;
    if (glassBottom.current !== needBottom) { glassBottom.current = needBottom; g.style.bottom = -needBottom + "px"; }
    const gEdge = withFoot(dw, dh, { dx: x, dy: TOP + h - 1, k: outP, flushLeft }, f);
    setClipPath(g, `path('${(flushLeft ? gEdge.line : `M0 ${(TOP + h - 0.5).toFixed(2)}H${x}L` + gEdge.line.slice(1)) + `H${w.toFixed(2)}`}V0H0Z')`);
    if (foot.current) {
      const hidden = f <= 0.6;
      Object.assign(foot.current.style, { left: (x + (flushLeft ? (dw - 2 * r - FOOT_W) / 2 : (dw - FOOT_W) / 2)) + "px", top: `calc(100% + ${(oh - 1.5).toFixed(2)}px)`, height: (FOOT_H * f).toFixed(2) + "px", opacity: String(Math.max(0, (f - 0.4) / 0.6)), pointerEvents: hidden ? "none" : "auto" });
      foot.current.tabIndex = hidden ? -1 : 0; foot.current.toggleAttribute("inert", hidden); foot.current.setAttribute("aria-hidden", hidden ? "true" : "false");
    }
    const activeD = (live.current && !closing ? live.current : shownRef.current) || null;
    const justify = activeD?.lockWidth ? (mode === "right" ? "flex-end" : mode === "left" ? "flex-start" : "center") : "";
    const br = `${Math.max(0, r - 0.5).toFixed(2)}px ${Math.max(0, (r - 0.5) * outP).toFixed(2)}px`, rr = r.toFixed(2) + "px";
    const walls = (d: Drawer) => (d?.clip && mode === "center" ? `inset(0 ${rr} round 0 0 ${rr} ${rr})` : "");
    const boxStyle = { left: (mode === "right" ? x + r : x) + "px", width: (flushLeft ? Math.max(0, dw - r - 1) : mode === "right" ? Math.max(0, dw - 2 * r) : dw) + "px", height: oh + "px", justifyContent: justify, borderBottomLeftRadius: flushLeft ? "" : br, borderBottomRightRadius: br };
    if (box.current) {
      const boxW = live.current && !closing ? t.w : lockedW.current;
      const fadeIn = activeD?.lockWidth ? (boxW > 0 && boxW <= 360 ? (k - 0.30) / 0.45 : (k - 0.62) / 0.38) : (k - 0.55) / 0.45;
      const op = (there ? 1 : Math.max(0, Math.min(fadeIn, live.current && !closing ? 1 - Math.max(0, dh - t.h) / 40 : 1))) * (closing ? outP : 1);
      Object.assign(box.current.style, boxStyle, { opacity: String(op), clipPath: walls(activeD) }); opNow.current = op;
      const kid = box.current.firstElementChild as HTMLElement | null;
      if (kid && activeD) applyKid(kid, activeD, live.current && !closing ? t.w : lockedW.current);
    }
    const lv = leavingRef.current, gone = lv ? Math.max(0, 1 - (performance.now() - lv.at) / SWAP_FADE) : 0;
    if (lv && leaveBox.current) Object.assign(leaveBox.current.style, boxStyle, { opacity: String(lv.op * gone), clipPath: walls(lv.d) });
    if (lv && !gone) { leavingRef.current = null; redraw((n) => n + 1); }
    if (tab.current) {
      const hideTab = mode !== "center";
      tab.current.style.opacity = hideTab ? "0" : String(Math.max(0, 1 - k * 2.5) * Math.min(1, Math.max(0, outP - 0.3) / 0.6));
      tab.current.style.pointerEvents = hideTab || k > 0.05 || outP < 0.5 ? "none" : "";
      tab.current.classList.toggle("saying", !hideTab && !!sayRef.current && !live.current && dh < TAB_H + 6);
    }
    const dimOp = live.current?.dim ? k : lv?.d.dim ? lv.dim * gone : k;
    if (dimEl.current) { dimEl.current.style.opacity = String(dimOp); dimEl.current.classList.toggle("on", !!live.current?.dim); }
    dimNow.current = dimOp;
    if (live.current) reaches.set(el, b.bottom - 1 + t.h); else reaches.delete(el);
  };
  const drawRef = useRef(draw); drawRef.current = draw;
  const resetFlat = (w0: number) => Object.assign(size.current, { w: w0, h: TAB_H, p: 0, vw: 0, vh: 0, vp: 0 });

  const run = () => {
    const s = size.current;
    if (still()) {
      cancelAnimationFrame(raf.current); running.current = false;
      alignMode.current = live.current?.align || "center"; leavingRef.current = null;
      const t = want(true); Object.assign(s, { w: t.w, h: t.h, p: t.p, vw: 0, vh: 0, vp: 0 });
      drawRef.current(t); setShown(live.current); return;
    }
    if (running.current) return;
    running.current = true;
    let then = performance.now();
    const step = (now: number) => {
      let left = Math.min(1 / 30, Math.max(0, (now - then) / 1000)); then = now;
      const t = want();
      const crisp = !!(live.current?.lockWidth || (!live.current && shownRef.current?.lockWidth));
      const stiff = crisp ? SHEET_STIFF : STIFF, damp = crisp ? SHEET_DAMP : DAMP;
      while (left > 0) { const dt = Math.min(0.004, left); left -= dt; stepSpring(s, t.w, t.h, stiff, damp, dt, t.p); }
      const { targetAlign, closingSide, closingCenter } = closingState(live.current);
      const done = ((closingSide || closingCenter) && t.p === 0 && s.p <= 0.005) || (Math.abs(t.w - s.w) < 0.3 && Math.abs(t.h - s.h) < 0.3 && Math.abs(s.vw) < 2 && Math.abs(s.vh) < 2 && Math.abs(t.p - s.p) < 0.01 && Math.abs(s.vp) < 0.1);
      if (done) { Object.assign(s, { w: t.w, h: t.h, p: t.p, vw: 0, vh: 0, vp: 0 }); if (!leavingRef.current) running.current = false; }
      drawRef.current(t);
      if (!done || leavingRef.current) { raf.current = requestAnimationFrame(step); return; }
      if (closingSide || closingCenter) {
        alignMode.current = live.current ? targetAlign : "center"; leavingRef.current = null; setShown(live.current || null);
        resetFlat(live.current && targetAlign !== "center" ? 120 : TAB_W); drawRef.current();
        if (live.current || outRef.current || hov.current || keys.current || noHover()) runRef.current();
        return;
      }
      if (!live.current) setShown(() => live.current || null);
      const syNow = sayRef.current;
      if (syNow && !live.current) setTimeout(() => { if (said.get() === syNow) said.set(null); }, 1400);
    };
    raf.current = requestAnimationFrame(step);
  };
  const runRef = useRef(run); runRef.current = run;

  useLayoutEffect(() => {
    measureLayout(); drawRef.current();
    const onResize = () => {
      fitDirty.current = true; measureLayout();
      if (layout.current.ready) {
        if (live.current) {
          const t = want(true);
          if (!running.current || size.current.w > t.w) { size.current.w = t.w; size.current.vw = 0; }
          if (!running.current || size.current.h > t.h) { size.current.h = t.h; size.current.vh = 0; }
          drawRef.current(t);
        } else drawRef.current();
      }
      if (live.current) runRef.current();
    };
    const ro = new ResizeObserver(onResize), el = me.current!, main = el.parentElement, dock = main?.querySelector(":scope > .dock, .dir-chat-pane > .dock");
    ro.observe(el); if (main) ro.observe(main); if (dock) ro.observe(dock);
    window.addEventListener("resize", onResize, { passive: true });
    return () => { ro.disconnect(); window.removeEventListener("resize", onResize); cancelAnimationFrame(raf.current); running.current = false; if (me.current) reaches.delete(me.current); clearTimeout(foldT.current); };
  }, []);

  useEffect(() => {
    if (hideTab || keepTab || noHover()) return;
    const set = (on: boolean) => {
      clearTimeout(leaveT.current);
      if (on) { if (!hov.current) { hov.current = true; runRef.current(); } }
      else if (hov.current) leaveT.current = window.setTimeout(() => { hov.current = false; runRef.current(); }, 260);
    };
    const move = (ev: PointerEvent) => {
      const el = me.current;
      if (!el?.offsetParent) { set(false); return; }
      if (!layout.current.ready) measureLayout();
      const b = layout.current, s = size.current, footY = b.bottom + (s.p > 0.3 ? Math.max(TAB_H, s.h) * s.p + 4 : 0);
      set(ev.clientX >= b.left && ev.clientX <= b.right && ev.clientY >= b.top - TOP && ev.clientY <= footY);
    };
    const away = () => set(false);
    document.addEventListener("pointermove", move, { passive: true });
    document.documentElement.addEventListener("mouseleave", away);
    window.addEventListener("blur", away);
    return () => { clearTimeout(leaveT.current); document.removeEventListener("pointermove", move); document.documentElement.removeEventListener("mouseleave", away); window.removeEventListener("blur", away); };
  }, []);

  useEffect(() => {
    const down = (ev: PointerEvent) => {
      const d = live.current, el = me.current, t = ev.target as Element | null;
      if (!d?.dismiss || !el || !t?.closest) return;
      const inside = d.align === "left" || d.align === "right" ? box.current?.contains(t) || foot.current?.contains(t) : el.contains(t);
      const overlay = t.closest(".modal, [role=dialog]");
      if (inside || (overlay && !overlay.contains(el)) || t.closest(".menu, .ctx, [role=menu], .toast, [data-opens-drawer]") || (d.stay && t.closest(d.stay))) return;
      d.dismiss();
    };
    document.addEventListener("pointerdown", down, true);
    return () => document.removeEventListener("pointerdown", down, true);
  }, []);

  const onKeys = (on: boolean) => { const v = on && !!tab.current?.matches(":focus-visible"); if (v !== keys.current) { keys.current = v; runRef.current(); } };
  const open = !!drawer, dW = drawer?.w || 0, dH = drawer?.h || 0, dAlign: "center" | "left" | "right" = drawer?.align || "center", body0 = drawer?.body.type || null;
  useLayoutEffect(() => {
    fitDirty.current = true;
    if (open) {
      if (dAlign !== "center") {
        if (alignMode.current !== dAlign) { if (still() || (!shownRef.current && size.current.p <= 0.01)) { alignMode.current = dAlign; resetFlat(120); setShown(drawer!); } }
        else setShown(drawer!);
      } else if (alignMode.current === "center") setShown(drawer!);
    }
    drawRef.current(); runRef.current();
  }, [open, dW, dH, dAlign, body0, say?.n]);
  useLayoutEffect(() => { if (leavingRef.current) { running.current = false; cancelAnimationFrame(raf.current); runRef.current(); } }, [body0]);

  const watched = useRef<{ el: HTMLElement; ro: ResizeObserver } | null>(null);
  useLayoutEffect(() => {
    const kid = box.current?.firstElementChild as HTMLElement | null;
    const part = kid && live.current?.h === "fit" ? (live.current.fill ? kid.querySelector<HTMLElement>("[data-fit] > *") : null) || kid : null;
    if (watched.current?.el === part) return;
    watched.current?.ro.disconnect(); watched.current = null;
    if (!part) return;
    fitDirty.current = true;
    const ro = new ResizeObserver(() => { fitDirty.current = true; runRef.current(); }); ro.observe(part); watched.current = { el: part, ro };
  });
  useEffect(() => () => { watched.current?.ro.disconnect(); watched.current = null; }, []);
  useEffect(() => { runRef.current(); }, [out]);

  const fold = () => {
    if (onPull) {onPull();return;}
    const v = !out; outRef.current = v; setOut(v); setMoving(true);
    clearTimeout(foldT.current); foldT.current = window.setTimeout(() => setMoving(false), 320);
    if (!v) onTuck?.();
    try { localStorage.setItem(keep, v ? "1" : "0"); } catch {}
  };

  const isClosingSide = alignMode.current !== "center" && (!drawer || dAlign !== alignMode.current);
  const isClosingCenter = alignMode.current === "center" && !!drawer && dAlign !== "center" && !still() && (!!shown || size.current.p > 0.01);
  const now = isClosingSide || isClosingCenter ? shown : drawer || shown, body = now?.body || null, bodyId = body ? bodyKey(body.type) : "";
  useLayoutEffect(() => { fitDirty.current = true; if (box.current) drawRef.current(); }, [bodyId]);
  const was = drawn.current;
  if (was && now && was.body.type !== now.body.type && (was.align || "center") === (now.align || "center") && opNow.current > 0.02 && !still()) leavingRef.current = { d: was, at: performance.now(), op: opNow.current, dim: dimNow.current };
  if (leavingRef.current && now && leavingRef.current.d.body.type === now.body.type) leavingRef.current = null;
  drawn.current = now;
  const lv = leavingRef.current;

  return (
    <div ref={me} data-keep={keep} class={"headfold" + (cls ? " " + cls : "") + (out ? " out" : "") + (moving || !out ? " clip" : "")}>
      {(now?.dim || lv?.d.dim) && <div class="hf-dim" ref={dimEl} onMouseDown={() => live.current?.dismiss?.()} />}
      <div class="hf-glass" ref={glass} />
      <svg class="hf-edge" aria-hidden="true"><path ref={edge} /></svg>
      <div class="hf-in" inert={!out}><div class={bar}>{children}</div></div>
      {hideTab ? (say && <span class="hf-say" ref={sayEl} aria-live="polite">{say.text}</span>) : <button class="hf-tab" style={onPull?{touchAction:"none"}:undefined}
        onPointerDown={e=>{if(onPull && e.button===0){drag.current=e.clientY;e.currentTarget.setPointerCapture(e.pointerId)}}}
        onPointerCancel={()=>{drag.current=null}}
        onPointerUp={e=>{if(drag.current!==null && e.clientY<drag.current-10)drag.current=Infinity}}
        ref={tab} aria-expanded={expanded} aria-label={(expanded ? "Tuck away " : "Show ") + what} title={(expanded ? "Tuck away " : "Show ") + what}
        onClick={e=>{if(!e.detail||drag.current!==Infinity)fold();drag.current=null}} onFocus={() => onKeys(true)} onBlur={() => onKeys(false)}>
        <TabShape w={TAB_W} h={TAB_H} />{DOWN}<span class="hf-say" ref={sayEl} aria-live="polite">{say?.text || ""}</span>
      </button>}
      <button class="hf-foot" ref={foot} tabIndex={-1} inert aria-hidden="true" aria-label="Close" title="Close" style={onPull?{touchAction:"none"}:undefined} onPointerDown={e=>{if(onPull&&e.button===0)e.currentTarget.setPointerCapture(e.pointerId)}} onClick={() => live.current?.dismiss?.()}>{UP}</button>
      {lv && <div key={"lv:" + bodyKey(lv.d.body.type)} class={"hf-drawer" + (lv.d.fill ? " fill" : "")} ref={leaveBox} inert>{lv.d.body}</div>}
      {body && <div key={bodyId} class={"hf-drawer" + (now?.fill ? " fill" : "")} ref={box} inert={!drawer || isClosingSide || isClosingCenter}>{body}</div>}
    </div>
  );
}
