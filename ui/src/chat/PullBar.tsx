/* A bar tucked away behind a tab at the top of a page, which slides out when the tab is pressed: a chat's (its name,
   the run's controls), and the Overview's (what is going in every project). One look
   for every page: the bar, the tab and the top bar above them are one sheet of frosted glass the page runs under, one
   lighter line runs under the bar and round the tab, and the tab is the same size everywhere (TAB_W by TAB_H). Whether
   it is out is remembered under `keep`. While it moves (and while tucked) it is clipped; once out, its menus may hang
   below it again.
   `drawer`: the tab itself grows into a small drawer holding `body` (Find in this chat), and shrinks back into the tab
   when it goes: one outline, glass and line, stretched on a spring, so the drawer is seen coming out of the tab. */
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { TabShape, drawerPaths } from "./tab";

export const TAB_W = 148, TAB_H = 16;
/* the top bar's height (its glass is the bar's, reaching up behind it); the tab hangs in the middle of the page */
const TOP = 48;
const DOWN = <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2 3.5l2.5 2.5L7 3.5" /></svg>;

export type Drawer = { w: number; h: number; body: any } | null;
/* how far down the window an open drawer reaches once grown (0: none), so what it would cover is brought below it */
let reach = 0;
export const drawerReach = () => reach;

/* the spring the drawer grows and shrinks on: a little past, then back (stiffness, damping, unit mass) */
const STIFF = 380, DAMP = 30;
const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

export function PullBar({ keep, what, bar, cls, start, onTuck, drawer, children }: { keep: string; what: string; bar: string; cls?: string; start?: boolean; onTuck?(): void; drawer?: Drawer; children: any }) {
  /* out or tucked as it was left; `start` says which until it has been pressed once */
  const [out, setOut] = useState(() => { try { const v = localStorage.getItem(keep); return v === null ? !!start : v === "1"; } catch (e) { return !!start; } });
  const [moving, setMoving] = useState(false);
  const me = useRef<HTMLDivElement>(null), glass = useRef<HTMLDivElement>(null), edge = useRef<SVGPathElement>(null), tab = useRef<HTMLButtonElement>(null), box = useRef<HTMLDivElement>(null);
  /* the drawer's size now and how fast it is changing; the body kept while it shrinks away */
  const size = useRef({ w: TAB_W, h: TAB_H, vw: 0, vh: 0 }), last = useRef<Drawer>(null), raf = useRef(0);
  const [shown, setShown] = useState<Drawer>(null);
  if (drawer) last.current = drawer;
  const want = () => {
    const d = drawer || null, W = me.current ? me.current.getBoundingClientRect().width : 800;
    return d ? { w: Math.max(TAB_W, Math.min(d.w, W - 32)), h: d.h } : { w: TAB_W, h: TAB_H };
  };
  const wantRef = useRef(want); wantRef.current = want;

  /* the glass is cut to the top bar, the bar and the tab (or the drawer it grew into) as one shape, drawn again as the
     bar slides and as the drawer grows (over the page, which stays still under it) */
  const draw = () => {
    const el = me.current, g = glass.current;
    if (!el || !g) return;
    const b = el.getBoundingClientRect(), w = b.width, h = b.height, s = size.current;
    const dw = Math.max(TAB_W * 0.6, s.w), dh = Math.max(TAB_H * 0.6, s.h), x = +((w - dw) / 2).toFixed(2);
    if (tab.current) tab.current.style.left = Math.round((w - TAB_W) / 2) + "px";
    const p = drawerPaths(dw, dh, { dx: x });
    if (edge.current) edge.current.setAttribute("d", `M0 0.5H${x}L` + p.line.slice(1) + `H${w.toFixed(2)}`);
    g.style.bottom = -(dh - 1) + "px";
    g.style.clipPath = `path('M0 0H${w}V${(TOP + h).toFixed(2)}H0Z${drawerPaths(dw, dh, { dx: x, dy: TOP + h - 1 }).fill}')`;
    /* what the drawer holds: in its shape, seen once it has mostly grown; the tab's arrow goes as it grows */
    const full = last.current ? last.current.h : TAB_H, k = Math.max(0, Math.min(1, (dh - TAB_H) / Math.max(1, full - TAB_H)));
    if (box.current) { const st = box.current.style; st.left = x + "px"; st.width = dw + "px"; st.height = dh + "px"; st.opacity = String(Math.max(0, (k - 0.55) / 0.45)); }
    if (tab.current) { tab.current.style.opacity = String(Math.max(0, 1 - k * 2.5)); tab.current.style.pointerEvents = k > 0.05 ? "none" : ""; }
    reach = drawer ? b.bottom - 1 + want().h : 0;
  };
  const drawRef = useRef(draw); drawRef.current = draw;

  useLayoutEffect(() => {
    drawRef.current();
    const ro = new ResizeObserver(() => drawRef.current()); ro.observe(me.current!);
    return () => { ro.disconnect(); cancelAnimationFrame(raf.current); reach = 0; };
  }, []);

  /* the drawer asked for (or let go): sprung to its size, then the body is let go once it is a tab again */
  const open = !!drawer, dW = drawer ? drawer.w : 0, dH = drawer ? drawer.h : 0;
  useLayoutEffect(() => {
    if (open) setShown(drawer!);
    cancelAnimationFrame(raf.current);
    const s = size.current;
    if (still()) { const t = wantRef.current(); s.w = t.w; s.h = t.h; s.vw = s.vh = 0; drawRef.current(); if (!open) setShown(null); return; }
    let then = performance.now();
    const step = (now: number) => {
      /* in small steps of real time, so it takes as long on a slow frame rate as on a fast one */
      let left = Math.min(0.25, Math.max(0, (now - then) / 1000)); then = now;
      const t = wantRef.current();
      while (left > 0) {
        const dt = Math.min(0.004, left); left -= dt;
        s.vw += (STIFF * (t.w - s.w) - DAMP * s.vw) * dt; s.w += s.vw * dt;
        s.vh += (STIFF * (t.h - s.h) - DAMP * s.vh) * dt; s.h += s.vh * dt;
      }
      const done = Math.abs(t.w - s.w) < 0.3 && Math.abs(t.h - s.h) < 0.3 && Math.abs(s.vw) < 2 && Math.abs(s.vh) < 2;
      if (done) { s.w = t.w; s.h = t.h; s.vw = s.vh = 0; }
      drawRef.current();
      if (!done) raf.current = requestAnimationFrame(step);
      else if (!open) setShown(null);
    };
    raf.current = requestAnimationFrame(step);
  }, [open, dW, dH]);

  const fold = () => {
    const v = !out; setOut(v); setMoving(true); setTimeout(() => setMoving(false), 320);
    if (!v && onTuck) onTuck();
    try { localStorage.setItem(keep, v ? "1" : "0"); } catch (e) {}
  };
  const body = drawer ? drawer.body : shown ? shown.body : null;
  return (
    <div ref={me} class={"headfold" + (cls ? " " + cls : "") + (out ? " out" : "") + (moving || !out ? " clip" : "")}>
      <div class="hf-glass" ref={glass} />
      <svg class="hf-edge" aria-hidden="true"><path ref={edge} /></svg>
      <div class="hf-in" inert={!out}><div class={bar}>{children}</div></div>
      <button class="hf-tab" ref={tab} aria-expanded={out ? "true" : "false"} aria-label={(out ? "Tuck away " : "Show ") + what} title={(out ? "Tuck away " : "Show ") + what} onClick={fold}><TabShape w={TAB_W} h={TAB_H} />{DOWN}</button>
      {body && <div class="hf-drawer" ref={box}>{body}</div>}
    </div>
  );
}
