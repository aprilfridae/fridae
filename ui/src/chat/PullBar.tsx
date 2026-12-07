/* A bar tucked away behind a tab at the top of a page, which slides out when the tab is pressed: a chat's (its name,
   the run's controls), and the Overview's (what is going in every project). One look
   for every page: the bar, the tab and the top bar above them are one sheet of frosted glass the page runs under, one
   lighter line runs under the bar and round the tab, and the tab is the same size everywhere (TAB_W by TAB_H). Whether
   it is out is remembered under `keep`. While it moves (and while tucked) it is clipped; once out, its menus may hang
   below it again.
   `drawer`: the tab itself grows into a small drawer holding `body` (Find in this chat), and shrinks back into the tab
   when it goes: one outline, glass and line, stretched on a spring, so the drawer is seen coming out of the tab. The
   palette (Command+K) grows out of the tab in view the same way, over whatever drawer is asked for (palette/state.ts).
   The tab itself stays out while the bar it brings down is out (pressed out, it stays in sight to tuck it away again);
   with the bar tucked away, it is out only while the pointer is on the top bar (or the tab), or the keyboard is on
   it: otherwise its outline lies flat in the line, tidy. It grows out of the line on the same spring as
   everything else, and a drawer asked for while it is flat grows straight out of the line, and goes back into it.
   `say`: the tab widens a moment round a name (what was just picked in the palette), then is a tab again.
   Jump to latest grows out of a chat's tab too, while the reader is scrolled up (Head.tsx). */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { cell } from "../store";
import { pal, palView, closePalette } from "../palette/state";
import { TabShape, drawerPaths, drawerRadius } from "./tab";

export const TAB_W = 148, TAB_H = 16;
/* the top bar's height (its glass is the bar's, reaching up behind it); the tab hangs in the middle of the page */
const TOP = 48;
/* the close tab hanging from a menu's foot */
const FOOT_W = 64, FOOT_H = 16;
const UP = <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2 5.5l2.5-2.5L7 5.5" /></svg>;
/* a drawer's outline with the close tab hanging from the middle of its foot, grown f of the way (0: none): the tab's
   own outline is spliced into the drawer's foot, so the two are one line; its fill is added to the drawer's */
function withFoot(w: number, h: number, at: { dx: number; dy?: number; k: number; flushLeft?: boolean }, f: number) {
  const p = drawerPaths(w, h, at);
  if (f < 0.01 || w < FOOT_W + 60) return p;
  const dy = at.dy || 0, r = drawerRadius(w, h);
  const fx = +(at.dx + (at.flushLeft ? (w - 2 * r - FOOT_W) / 2 : (w - FOOT_W) / 2)).toFixed(2);
  /* the drawer's foot line, half a pixel in (drawerPaths' Y at h - 0.5) */
  const yl = dy + 0.5 + (h - 1) * at.k;
  const t = drawerPaths(FOOT_W, FOOT_H, { dx: fx, dy: yl - 0.5, k: f });
  const line = p.line.replace(/H(-?[\d.]+)/, (_m, rx) => `H${fx}` + t.line.replace(/^M[^C]*/, "") + `H${rx}`);
  return { ...p, line, fill: p.fill + t.fill };
}
const DOWN = <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2 3.5l2.5 2.5L7 3.5" /></svg>;

/* `h`: its height, or "fit": as tall as what it holds, up to the room above the message box (and `most`, when given).
   `fill`: what it holds fills it as it grows and shrinks (its foot rides the drawer's edge); what it holds then marks
   the part that scrolls with data-fit, and is as tall as the rest of it and that part's own first child.
   `dim`: the page under it is dimmed while it is out, and pressing there calls `dismiss`.
   `stay`: a selector for what a press does not close it on (Find: the chat itself, whose matches it shows).
   `dismiss`: how it is closed. A drawer that has one is a menu: a press anywhere outside it closes it, and a small tab
   with an arrow hangs from its foot (one outline with it) that closes it too, for whoever doesn't think of Escape. */
export type Drawer = { w: number; h: number | "fit"; body: any; most?: number; fill?: boolean; dim?: boolean; align?: "center" | "left" | "right"; noFoot?: boolean; dismiss?(): void; stay?: string } | null;
/* how far down the window an open drawer reaches once grown (0: none), so what it would cover is brought below it */
const reaches = new Map<HTMLElement, number>();
/* (two bars can be on the page, the chat's and the Overview's: only the one in view answers) */
export const drawerReach = () => { let r = 0; reaches.forEach((v, el) => { if (el.offsetParent) r = Math.max(r, v); }); return r; };
/* a name held a moment by the tab of the bar kept under `keep` */
const said = cell<{ keep: string; text: string; n: number } | null>(null);
let sayN = 0;
export function sayInTab(keep: string, text: string) { said.set({ keep, text, n: ++sayN }); }

/* the height of what a "fill" drawer holds, as laid out on its own */
function fitOf(kid: HTMLElement): number {
  const part = kid.querySelector<HTMLElement>("[data-fit]");
  if (!part || part.parentElement !== kid) return kid.offsetHeight;
  const cs = getComputedStyle(part), inner = part.firstElementChild as HTMLElement | null;
  let h = 0;
  for (const c of Array.from(kid.children) as HTMLElement[])
    h += c === part ? (inner ? inner.offsetHeight : 0) + parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom) + parseFloat(cs.borderTopWidth) + parseFloat(cs.borderBottomWidth) : c.offsetHeight;
  return h;
}

/* each kind of thing a drawer holds, by one name: what keeps it the same while it fades out under another */
const bodyKeys = new WeakMap<object, string>();
let bodyN = 0;
const bodyKey = (t: any) => { if (!t || (typeof t !== "object" && typeof t !== "function")) return "b:" + String(t); let k = bodyKeys.get(t); if (!k) { k = "b" + ++bodyN; bodyKeys.set(t, k); } return k; };

/* the spring the drawer grows and shrinks on: a little past, then back (stiffness, damping, unit mass). What grows out
   of the message box (Sprout.tsx) moves on the same one, so the two feel alike. */
export const STIFF = 380, DAMP = 30;
/* how long what a drawer held takes to fade out under another's */
export const SWAP_FADE = 140;
const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
/* a screen with no pointer to hover with (a phone): the tab stays out, or there would be no way to it */
const noHover = () => typeof matchMedia === "function" && matchMedia("(hover: none)").matches;

export function PullBar({ keep, what, bar, cls, start, onTuck, drawer, children }: { keep: string; what: string; bar: string; cls?: string; start?: boolean; onTuck?(): void; drawer?: Drawer; children: any }) {
  /* out or tucked as it was left; `start` says which until it has been pressed once */
  const [out, setOut] = useState(() => { try { const v = localStorage.getItem(keep); return v === null ? !!start : v === "1"; } catch (e) { return !!start; } });
  const [moving, setMoving] = useState(false);
  const outRef = useRef(out); outRef.current = out;
  const me = useRef<HTMLDivElement>(null), glass = useRef<HTMLDivElement>(null), edge = useRef<SVGPathElement>(null), tab = useRef<HTMLButtonElement>(null), box = useRef<HTMLDivElement>(null);
  const dimEl = useRef<HTMLDivElement>(null), sayEl = useRef<HTMLSpanElement>(null), foot = useRef<HTMLButtonElement>(null);
  /* whether the drawer out (or the last one, shrinking away) is a menu, with a close tab */
  const menu = useRef(false);
  /* alignment of the active (or closing) drawer: center (default), left (flush-left), or right (top-right ··· menu) */
  const alignMode = useRef<"center" | "left" | "right">("center");
  /* the palette, when it is this bar's tab it grows out of: over any other drawer asked for */
  const ps = pal.use(), P = palView.Body;
  if (ps.open && ps.host === keep && P) drawer = { w: 660, h: "fit", most: 560, fill: true, dim: true, dismiss: () => closePalette(true), body: <P drawer /> };
  const sy = said.use(), say = sy && sy.keep === keep ? sy : null;
  const sayRef = useRef(say); sayRef.current = say;
  /* the drawer's size now and how fast it is changing; the body kept while it shrinks away */
  /* p: how far out of the line the tab (or the drawer it grew into) stands, 0 flat to 1 out */
  const size = useRef({ w: TAB_W, h: TAB_H, vw: 0, vh: 0, p: noHover() || out ? 1 : 0, vp: 0 }), raf = useRef(0), running = useRef(false), peak = useRef(TAB_H + 1);
  /* whether the pointer is on the top bar (hov), and the keyboard on the tab (keys) */
  const foldT = useRef(0), hov = useRef(false), keys = useRef(false), leaveT = useRef(0);
  const [shown, setShown] = useState<Drawer>(null);
  const shownRef = useRef<Drawer>(null); shownRef.current = shown;
  const live = useRef<Drawer>(null); live.current = drawer || null;
  /* one drawer taking another's place (the palette closing onto Jump to latest, say): what the old one held stays as it
     was drawn, fading out over the new, rather than vanishing in one frame; `op` and `dim` are where it was fading
     from. `drawn`: the drawer drawn last; `op`: how much of what the drawer holds is seen now */
  const leavingRef = useRef<{ d: NonNullable<Drawer>; at: number; op: number; dim: number } | null>(null), [, redraw] = useState(0);
  const drawn = useRef<Drawer>(null), opNow = useRef(0), dimNow = useRef(0), leaveBox = useRef<HTMLDivElement>(null);
  /* the drawer, once its outline has reached its size (crossed it, coming from a bigger one or from the tab), stays seen
     while the outline settles: its bounce dipping short of its size would otherwise read as going back into the tab, and
     what it holds would vanish a moment and come back. `watch`: the kind of thing it holds now; `arrived`: whether that
     has; `side`: which side of its size the outline was on last */
  const watch = useRef<any>(null), arrived = useRef(false), side = useRef(0);
  /* cached layout bounds updated on ResizeObserver / window resize so pointermove and rAF never force reflow */
  const layout = useRef({ left: 0, right: 0, top: 0, bottom: 0, width: 800, height: 0, dockTop: 0, ready: false });
  const measureLayout = () => {
    const el = me.current, main = el && el.parentElement;
    if (!el || !main) return;
    const b = el.getBoundingClientRect();
    if (b.width <= 0) return;
    const dock = main.querySelector(":scope > .dock, .dir-chat-pane > .dock") as HTMLElement | null;
    const bottom = dock ? dock.getBoundingClientRect().top : main.getBoundingClientRect().bottom;
    layout.current = { left: b.left, right: b.right, top: b.top, bottom: b.bottom, width: b.width, height: b.height, dockTop: bottom, ready: true };
  };
  /* the room under the bar, above the message box (the chat's dock), with a little air */
  const room = () => {
    if (!layout.current.ready) measureLayout();
    const top = layout.current.bottom - 1, bottom = layout.current.dockTop;
    return Math.max(120, bottom - top - 14);
  };
  /* the size wanted now: the drawer asked for (what it holds measured, for "fit"), or the tab; and whether it stands
     out of the line (a drawer or a name held always do, and the tab while its bar is out; else while pointed at or on
     the keyboard) */
  const want = () => {
    if (!layout.current.ready) measureLayout();
    const d = live.current, W = layout.current.width || 800;
    const mode = alignMode.current;
    const targetAlign: "center" | "left" | "right" = (d && d.align) || "center";
    const closingSide = mode !== "center" && (!d || targetAlign !== mode);
    if (closingSide) {
      /* shrink smoothly from full height down to a small tab first (p=1), then flatten cleanly into the line (p=0)
         so oh = dh * out never collapses quadratically in two frames */
      return { w: 120, h: TAB_H, p: size.current.h < 38 ? 0 : 1 };
    }
    const closingCenter = mode === "center" && !!d && targetAlign !== "center";
    if (closingCenter) {
      /* retract any active centered drawer or visible center tab in center coordinates before side alignment opens */
      return { w: TAB_W, h: TAB_H, p: size.current.h < 38 ? 0 : 1 };
    }
    if (!d) {
      const p = sayRef.current || outRef.current || hov.current || keys.current || noHover() ? 1 : 0;
      return sayRef.current && sayEl.current ? { w: Math.max(TAB_W, Math.min(W - 32, sayEl.current.offsetWidth + 44)), h: TAB_H, p } : { w: TAB_W, h: TAB_H, p };
    }
    let h = d.h as number;
    if (d.h === "fit") {
      const kid = box.current && (box.current.firstElementChild as HTMLElement | null);
      h = Math.min(room(), d.most || Infinity, Math.max(60, kid ? (d.fill ? fitOf(kid) : kid.offsetHeight) + 1 : 200));
    }
    const pad = targetAlign === "center" ? 32 : 24;
    return { w: Math.max(TAB_W, Math.min(d.w, W - pad)), h, p: 1 };
  };

  /* the glass is cut to the top bar, the bar and the tab (or the drawer it grew into) as one shape, drawn again as the
     bar slides and as the drawer grows (over the page, which stays still under it) */
  const draw = (prefit?: { w: number; h: number; p: number }) => {
    const el = me.current, g = glass.current;
    if (!el || !g) return;
    if (!layout.current.ready) measureLayout();
    if (!layout.current.ready) return;
    /* Read target dimensions before any DOM style writes to avoid mid-frame layout thrash at 120Hz. */
    const t = prefit ?? want();
    const b = layout.current, w = b.width, h = b.height, s = size.current;
    const dw = Math.max(TAB_W * 0.6, s.w), dh = Math.max(TAB_H * 0.6, s.h);
    const mode = alignMode.current;
    const flushLeft = mode === "left";
    const x = flushLeft ? 0 : mode === "right" ? Math.max(8, +(w - dw - 12).toFixed(2)) : +((w - dw) / 2).toFixed(2);
    /* how far out of the line it stands (flat while the top bar is not pointed at), and so how tall it is now */
    const out = Math.max(0, s.p), oh = dh * out;
    /* the tab follows the outline: wider when it holds a name, and as tall as it is now, so its arrow rides the
       spring with it (dipping and coming back up as a drawer goes back into it, rising out of the line) */
    if (tab.current) { tab.current.style.left = x + "px"; tab.current.style.width = dw + "px"; tab.current.style.height = oh.toFixed(2) + "px"; }
    /* what the drawer holds: in its shape, seen once it has mostly grown; the tab's arrow goes as it grows */
    /* (shrinking away, it fades against the height it had grown to) */
    const targetAlign: "center" | "left" | "right" = (live.current && live.current.align) || "center";
    const closingSide = mode !== "center" && (!live.current || targetAlign !== mode);
    const closingCenter = mode === "center" && !!live.current && targetAlign !== "center";
    const closing = closingSide || closingCenter;
    if (live.current && !closing) peak.current = t.h;
    const full = peak.current;
    const kind = closing ? null : live.current ? live.current.body.type : null;
    if (watch.current !== kind) { watch.current = kind; arrived.current = false; side.current = 0; }
    if (kind && !arrived.current) {
      const sd = Math.abs(dh - t.h) < 0.5 ? 0 : Math.sign(dh - t.h);
      if (sd === 0 || (side.current && sd !== side.current)) arrived.current = true; else side.current = sd;
    }
    const there = !!kind && arrived.current;
    const k = there ? 1 : Math.max(0, Math.min(1, (dh - TAB_H) / Math.max(1, full - TAB_H)));
    /* a menu's close tab: out once it has mostly grown, back in as it shrinks away */
    if (live.current && !closing) menu.current = !!live.current.dismiss && !live.current.noFoot;
    const f = menu.current && dw >= FOOT_W + 60 ? Math.max(0, Math.min(1, (k - 0.6) / 0.4)) * out : 0;
    const r = drawerRadius(dw, dh);
    const p = withFoot(dw, dh, { dx: x, k: out, flushLeft }, f);
    if (edge.current) edge.current.setAttribute("d", (flushLeft ? p.line : `M0 0.5H${x}L` + p.line.slice(1)) + `H${w.toFixed(2)}`);
    g.style.bottom = -Math.ceil(Math.max(0, oh + FOOT_H * f + 2)) + "px";
    const gEdge = withFoot(dw, dh, { dx: x, dy: TOP + h - 1, k: out, flushLeft }, f);
    const bottomLine = (flushLeft ? gEdge.line : `M0 ${(TOP + h - 0.5).toFixed(2)}H${x}L` + gEdge.line.slice(1)) + `H${w.toFixed(2)}`;
    const cut = `path('${bottomLine}V0H0Z')`;
    g.style.clipPath = cut;
    (g.style as any).webkitClipPath = cut;
    if (foot.current) {
      const st = foot.current.style;
      st.left = (x + (flushLeft ? (dw - 2 * r - FOOT_W) / 2 : (dw - FOOT_W) / 2)) + "px"; st.top = `calc(100% + ${(oh - 1.5).toFixed(2)}px)`; st.height = (FOOT_H * f).toFixed(2) + "px";
      st.opacity = String(Math.max(0, (f - 0.4) / 0.6)); st.pointerEvents = f > 0.6 ? "" : "none";
      foot.current.tabIndex = f > 0.6 ? 0 : -1;
      /* while it is not there, it is not for the keyboard or a screen reader either */
      const hidden = f <= 0.6; foot.current.toggleAttribute("inert", hidden); foot.current.setAttribute("aria-hidden", hidden ? "true" : "false");
    }
    const boxLeft = mode === "right" ? x + r : x;
    const innerW = flushLeft ? Math.max(0, dw - r - 1) : mode === "right" ? Math.max(0, dw - 2 * r) : dw;
    const cornerR = flushLeft ? `${Math.max(0, r - 0.5).toFixed(2)}px ${Math.max(0, (r - 0.5) * out).toFixed(2)}px` : "";
    if (box.current) {
      /* (shrinking onto a smaller drawer, what it holds comes only as the outline nears its size) */
      const op = (there ? 1 : Math.max(0, Math.min((k - 0.55) / 0.45, live.current && !closing ? 1 - Math.max(0, dh - t.h) / 40 : 1))) * (closing ? out : 1);
      const st = box.current.style; st.left = boxLeft + "px"; st.width = innerW + "px"; st.height = oh + "px"; st.borderBottomRightRadius = cornerR; st.opacity = String(op); opNow.current = op;
      const kid = box.current.firstElementChild as HTMLElement | null;
      if (kid && live.current && !closing) kid.style.maxHeight = live.current.h === "fit" && !live.current.fill ? Math.min(room(), live.current.most || Infinity) + "px" : "";
    }
    /* what the drawer it took the place of held, fading out in the same shape */
    const lv = leavingRef.current, gone = lv ? Math.max(0, 1 - (performance.now() - lv.at) / SWAP_FADE) : 0;
    if (lv && leaveBox.current) { const st = leaveBox.current.style; st.left = boxLeft + "px"; st.width = innerW + "px"; st.height = oh + "px"; st.borderBottomRightRadius = cornerR; st.opacity = String(lv.op * gone); }
    if (lv && !gone) { leavingRef.current = null; redraw((n) => n + 1); }
    if (tab.current) {
      const hideTab = mode !== "center";
      tab.current.style.opacity = hideTab ? "0" : String(Math.max(0, 1 - k * 2.5) * Math.min(1, Math.max(0, out - 0.3) / 0.6));
      tab.current.style.pointerEvents = hideTab || k > 0.05 || out < 0.5 ? "none" : "";
      tab.current.classList.toggle("saying", !hideTab && !!sayRef.current && !live.current && dh < TAB_H + 6);
    }
    /* the page dimmed under a drawer that asks for it; one going away for another that does not lightens with it */
    const dimOp = live.current && live.current.dim ? k : lv && lv.d.dim ? lv.dim * gone : k;
    if (dimEl.current) { dimEl.current.style.opacity = String(dimOp); dimEl.current.classList.toggle("on", !!(live.current && live.current.dim)); }
    dimNow.current = dimOp;
    if (live.current) reaches.set(el, b.bottom - 1 + t.h); else reaches.delete(el);
  };
  const drawRef = useRef(draw); drawRef.current = draw;

  /* the spring, run until the drawer is the size wanted (started again whenever that changes) */
  const run = () => {
    const s = size.current;
    if (still()) {
      alignMode.current = (live.current && live.current.align) || "center";
      leavingRef.current = null;
      const t = want(); s.w = t.w; s.h = t.h; s.p = t.p; s.vw = s.vh = s.vp = 0; drawRef.current(t);
      setShown(live.current);
      return;
    }
    if (running.current) return;
    running.current = true;
    let then = performance.now();
    const step = (now: number) => {
      /* in small steps of real time, so it takes as long on a slow frame rate as on a fast one; but a frame held up
         (the page busy, as when Jump to latest draws the end of a long chat) moves it a 30th of a second at most, so
         it is seen slowing for a moment rather than jumping to its end */
      let left = Math.min(1 / 30, Math.max(0, (now - then) / 1000)); then = now;
      const t = want();
      while (left > 0) {
        const dt = Math.min(0.004, left); left -= dt;
        s.vw += (STIFF * (t.w - s.w) - DAMP * s.vw) * dt; s.w += s.vw * dt;
        s.vh += (STIFF * (t.h - s.h) - DAMP * s.vh) * dt; s.h += s.vh * dt;
        s.vp += (STIFF * (t.p - s.p) - DAMP * s.vp) * dt; s.p += s.vp * dt;
      }
      const mode = alignMode.current;
      const targetAlign: "center" | "left" | "right" = (live.current && live.current.align) || "center";
      const closingSide = mode !== "center" && (!live.current || targetAlign !== mode);
      const closingCenter = mode === "center" && !!live.current && targetAlign !== "center";
      const flatEnough = (closingSide || closingCenter) && t.p === 0 && s.p <= 0.005;
      const done = flatEnough || (Math.abs(t.w - s.w) < 0.3 && Math.abs(t.h - s.h) < 0.3 && Math.abs(s.vw) < 2 && Math.abs(s.vh) < 2 && Math.abs(t.p - s.p) < 0.01 && Math.abs(s.vp) < 0.1);
      if (done) { s.w = t.w; s.h = t.h; s.p = t.p; s.vw = s.vh = s.vp = 0; }
      const fading = !!leavingRef.current;
      drawRef.current(t);
      if (!done || fading) raf.current = requestAnimationFrame(step);
      else {
        running.current = false;
        if (closingSide) {
          alignMode.current = live.current ? targetAlign : "center";
          leavingRef.current = null;
          if (live.current) {
            setShown(live.current);
            s.w = targetAlign === "center" ? TAB_W : 120; s.h = TAB_H; s.p = 0; s.vw = s.vh = s.vp = 0;
            drawRef.current();
            runRef.current();
            return;
          }
          setShown(() => (live.current ? live.current : null));
          s.w = TAB_W; s.h = TAB_H; s.p = 0; s.vw = s.vh = s.vp = 0;
          drawRef.current();
          if (outRef.current || hov.current || keys.current || noHover()) runRef.current();
          return;
        }
        if (closingCenter) {
          alignMode.current = targetAlign;
          leavingRef.current = null;
          setShown(live.current);
          s.w = 120; s.h = TAB_H; s.p = 0; s.vw = s.vh = s.vp = 0;
          drawRef.current();
          runRef.current();
          return;
        }
        if (!live.current) setShown(() => (live.current ? live.current : null));
        /* a name held by the tab: a moment, then a tab again */
        const sy = sayRef.current;
        if (sy && !live.current) setTimeout(() => { if (said.get() === sy) said.set(null); }, 1400);
      }
    };
    raf.current = requestAnimationFrame(step);
  };
  const runRef = useRef(run); runRef.current = run;

  useLayoutEffect(() => {
    measureLayout();
    drawRef.current();
    const onResize = () => { measureLayout(); if (layout.current.ready) drawRef.current(); if (live.current) runRef.current(); };
    const ro = new ResizeObserver(onResize);
    const el = me.current!, main = el.parentElement, dock = main && main.querySelector(":scope > .dock, .dir-chat-pane > .dock");
    ro.observe(el);
    if (main) ro.observe(main);
    if (dock) ro.observe(dock);
    window.addEventListener("resize", onResize, { passive: true });
    return () => { ro.disconnect(); window.removeEventListener("resize", onResize); cancelAnimationFrame(raf.current); running.current = false; if (me.current) reaches.delete(me.current); clearTimeout(foldT.current); };
  }, []);

  /* the tab comes out while the pointer is on the top bar, the bar it brings down, or the tab itself, and goes back
     into the line a moment after it leaves (so passing over the edge does not make it flicker) */
  useEffect(() => {
    if (noHover()) return;
    const set = (on: boolean) => {
      clearTimeout(leaveT.current);
      if (on) { if (!hov.current) { hov.current = true; runRef.current(); } }
      else if (hov.current) leaveT.current = window.setTimeout(() => { hov.current = false; runRef.current(); }, 260);
    };
    const move = (ev: PointerEvent) => {
      const el = me.current;
      if (!el || !el.offsetParent) { set(false); return; }
      if (!layout.current.ready) measureLayout();
      const b = layout.current, s = size.current;
      /* the tab hanging under the bar counts while it is out */
      const foot = b.bottom + (s.p > 0.3 ? Math.max(TAB_H, s.h) * s.p + 4 : 0);
      set(ev.clientX >= b.left && ev.clientX <= b.right && ev.clientY >= b.top - TOP && ev.clientY <= foot);
    };
    const away = () => set(false);
    document.addEventListener("pointermove", move, { passive: true });
    document.documentElement.addEventListener("mouseleave", away);
    window.addEventListener("blur", away);
    return () => { clearTimeout(leaveT.current); document.removeEventListener("pointermove", move); document.documentElement.removeEventListener("mouseleave", away); window.removeEventListener("blur", away); };
  }, []);
  /* a menu out of the bar closes on a press anywhere outside it (the bar, its drawer, its close tab); a press on what it
     put up elsewhere (a menu of its own, a dialog) does not count */
  useEffect(() => {
    const down = (ev: PointerEvent) => {
      const d = live.current, el = me.current, t = ev.target as Element | null;
      if (!d || !d.dismiss || !el || !t || !t.closest) return;
      const inside = d.align === "left" || d.align === "right"
        ? (box.current && box.current.contains(t)) || (foot.current && foot.current.contains(t))
        : el.contains(t);
      const overlay = t.closest(".modal, [role=dialog]");
      if (inside || (overlay && !overlay.contains(el)) || t.closest(".menu, .ctx, [role=menu], .toast, [data-opens-drawer]")) return;
      if (d.stay && t.closest(d.stay)) return;
      d.dismiss();
    };
    document.addEventListener("pointerdown", down, true);
    return () => document.removeEventListener("pointerdown", down, true);
  }, []);
  /* the keyboard on the tab (Tab key, not a press) brings it out too */
  const onKeys = (on: boolean) => { const t = tab.current, v = on && !!t && t.matches(":focus-visible"); if (v !== keys.current) { keys.current = v; runRef.current(); } };

  /* the drawer asked for (or let go, or another in its place): sprung to its size, then the body is let go once it is a
     tab again. One that fits what it holds grows again as that changes (its files arrive, a fold opens). */
  const open = !!drawer, dW = drawer ? drawer.w : 0, dH = drawer ? drawer.h : 0, dAlign: "center" | "left" | "right" = drawer ? drawer.align || "center" : "center", body0 = drawer ? drawer.body.type : null;
  useLayoutEffect(() => {
    if (open) {
      if (dAlign !== "center") {
        if (alignMode.current !== dAlign) {
          const s = size.current;
          if (still() || (!shownRef.current && s.p <= 0.01)) {
            alignMode.current = dAlign;
            s.w = 120; s.h = TAB_H; s.p = 0; s.vw = s.vh = s.vp = 0;
            setShown(drawer!);
          }
          /* otherwise let the active drawer or visible center tab retract cleanly first; `step()` switches
             into dAlign and sprouts this drawer once flat */
        } else {
          setShown(drawer!);
        }
      } else if (alignMode.current === "center") {
        setShown(drawer!);
      }
    }
    drawRef.current();
    runRef.current();
  }, [open, dW, dH, dAlign, body0, say && say.n]);
  /* (a drawer fading out keeps the spring's frames coming until it has gone) */
  useLayoutEffect(() => { if (leavingRef.current) { running.current = false; cancelAnimationFrame(raf.current); runRef.current(); } }, [body0]);
  /* (watched again only when what it holds is another element: watching anew on every drawing of the bar made the
     watcher report at once each time, and each report started the spring's frames) */
  const watched = useRef<{ el: HTMLElement; ro: ResizeObserver } | null>(null);
  useLayoutEffect(() => {
    const kid = box.current && (box.current.firstElementChild as HTMLElement | null);
    /* (a drawer it fills: what it holds as laid out on its own, not the drawer's own size as it springs) */
    const part = kid && live.current && live.current.h === "fit" ? (live.current.fill ? kid.querySelector<HTMLElement>("[data-fit] > *") : null) || kid : null;
    if (watched.current && watched.current.el === part) return;
    if (watched.current) { watched.current.ro.disconnect(); watched.current = null; }
    if (!part) return;
    const ro = new ResizeObserver(() => runRef.current()); ro.observe(part); watched.current = { el: part, ro };
  });
  useEffect(() => () => { if (watched.current) watched.current.ro.disconnect(); watched.current = null; }, []);

  /* the bar out or tucked away: the tab stands out with it, or lies back in the line once the pointer has gone */
  useEffect(() => { runRef.current(); }, [out]);
  const fold = () => {
    const v = !out; outRef.current = v; setOut(v); setMoving(true); clearTimeout(foldT.current); foldT.current = window.setTimeout(() => setMoving(false), 320);
    if (!v && onTuck) onTuck();
    try { localStorage.setItem(keep, v ? "1" : "0"); } catch (e) {}
  };
  const isClosingSide = alignMode.current !== "center" && (!drawer || (drawer.align || "center") !== alignMode.current);
  const isClosingCenter = alignMode.current === "center" && !!drawer && (drawer.align || "center") !== "center" && !still() && (!!shown || size.current.p > 0.01);
  const now = isClosingSide || isClosingCenter ? shown : drawer || shown;
  const body = now ? now.body : null;
  const bodyId = body ? bodyKey(body.type) : "";
  useLayoutEffect(() => {
    if (box.current) drawRef.current();
  }, [bodyId]);
  /* another drawer in the place of the one drawn (seen at all, in the same alignment): the old one goes on being drawn, as it was, fading out */
  const was = drawn.current;
  if (was && now && was.body.type !== now.body.type && (was.align || "center") === (now.align || "center") && opNow.current > 0.02 && !still()) leavingRef.current = { d: was, at: performance.now(), op: opNow.current, dim: dimNow.current };
  if (leavingRef.current && now && leavingRef.current.d.body.type === now.body.type) leavingRef.current = null;
  drawn.current = now;
  const lv = leavingRef.current;
  return (
    <div ref={me} data-keep={keep} class={"headfold" + (cls ? " " + cls : "") + (out ? " out" : "") + (moving || !out ? " clip" : "")}>
      {((now && now.dim) || (lv && lv.d.dim)) && <div class="hf-dim" ref={dimEl} onMouseDown={() => { const d = live.current; if (d && d.dismiss) d.dismiss(); }} />}
      <div class="hf-glass" ref={glass} />
      <svg class="hf-edge" aria-hidden="true"><path ref={edge} /></svg>
      <div class="hf-in" inert={!out}><div class={bar}>{children}</div></div>
      <button class="hf-tab" ref={tab} aria-expanded={out ? "true" : "false"} aria-label={(out ? "Tuck away " : "Show ") + what} title={(out ? "Tuck away " : "Show ") + what} onClick={fold} onFocus={() => onKeys(true)} onBlur={() => onKeys(false)}><TabShape w={TAB_W} h={TAB_H} />{DOWN}<span class="hf-say" ref={sayEl} aria-live="polite">{say ? say.text : ""}</span></button>
      <button class="hf-foot" ref={foot} tabIndex={-1} inert aria-hidden="true" aria-label="Close" title="Close" onClick={() => { const d = live.current; if (d && d.dismiss) d.dismiss(); }}>{UP}</button>
      {lv && <div key={"lv:" + bodyKey(lv.d.body.type)} class={"hf-drawer" + (lv.d.fill ? " fill" : "")} ref={leaveBox} inert>{lv.d.body}</div>}
      {body && <div key={bodyId} class={"hf-drawer" + (now && now.fill ? " fill" : "")} ref={box}>{body}</div>}
    </div>
  );
}
