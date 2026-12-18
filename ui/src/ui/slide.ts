/* Sliding row highlight (.slide-hi) and roving keyboard focus for lists and panel navbars.
   Each move is a timed ease-out with an exact landing instead of a spring: a spring only
   approaches its target, so its last few pixels crawl in sub-pixel steps for hundreds of ms
   (the height snapping a pixel every few frames, like slowed-down footage) before a final
   snap. Here the pill's centre glides to the row on an ease-out that ends on the row
   with zero speed at a known time, and its height stretches with the move and settles back
   to the row's height early (by ~60% of the move), so the slow end of every glide is a
   pure sub-pixel transform with nothing re-laid out. Retargeting mid-flight keeps the
   current position and speed, and the speed is capped so it never overshoots the row. */
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";

type Ref<T> = { current: T | null };
const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

export function navListKey(wrap: Ref<HTMLElement>, sel: string) {
  return (e: KeyboardEvent) => {
    const t = e.target;
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || !(t instanceof HTMLElement) || !t.matches(sel)) return;
    const all = [...(wrap.current?.querySelectorAll<HTMLElement>(sel) || [])], i = all.indexOf(t);
    const next = e.key === "ArrowDown" ? Math.min(i + 1, all.length - 1) : e.key === "ArrowUp" ? Math.max(i - 1, 0) : e.key === "Home" ? 0 : e.key === "End" ? all.length - 1 : -1;
    if (next < 0) return;
    e.preventDefault();
    all[next].scrollIntoView({ block: "nearest" });
    all[next].focus({ preventScroll: true });
  };
}

function placeIn(row: HTMLElement, base: Element | null) {
  let t = 0, l = 0, el: HTMLElement | null = row;
  while (el && el !== base) {
    t += el.offsetTop; l += el.offsetLeft;
    el = el.offsetParent as HTMLElement | null;
    if (el && el !== base) { t += el.clientTop; l += el.clientLeft; }
  }
  return el ? { t, l } : { t: row.offsetTop, l: row.offsetLeft };
}

let lx = NaN, ly = NaN;
export function pointerMoved(ev: MouseEvent) {
  if (ev.screenX === lx && ev.screenY === ly) return false;
  lx = ev.screenX; ly = ev.screenY;
  return true;
}

/* One timed glide from x0 (speed v0, px/s) to x1 over d ms, landing with zero speed: a cubic
   Hermite. A fresh glide starts at v0 = K(x1-x0)/d: K = 3 would be easeOutCubic, whose last
   frames barely move; K = 2.5 keeps it visibly moving into its final frame and still brakes to
   zero exactly on the row. v0 never exceeds 3(x1-x0)/d, so it cannot overshoot x1.
   Returns [position, speed px/s] at t ms into the glide. */
const K = 2.5;
type Glide = { x0: number; x1: number; v0: number; d: number };
function glideAt(g: Glide, t: number): [number, number] {
  if (!(t < g.d)) return [g.x1, 0];
  const u = t > 0 ? t / g.d : 0, w = 1 - u, D = g.d / 1000, e = g.x0 - g.x1, k = e * (1 + 2 * u) + D * g.v0 * u;
  return [g.x1 + w * w * k, (w * w * (2 * e + D * g.v0) - 2 * w * k) / D];
}
/* Longer moves take a little longer, so speed stays readable: 32px ~230ms, 280px ~320ms. */
const span = (gap: number) => 220 + 0.35 * Math.min(Math.abs(gap), 400);
function launch(x: number, v: number, x1: number): Glide {
  const gap = x1 - x, s = Math.sign(gap);
  let d = span(gap);
  if (!s) return { x0: x, x1, v0: v, d };
  const toward = v * s, kick = (K * Math.abs(gap)) / (d / 1000);
  // Already moving away (a reversal): carry that momentum into the turn.
  if (toward < 0) return { x0: x, x1, v0: v, d };
  // Already moving toward it faster than a fresh ease-out would start: keep the speed and
  // land sooner instead of braking (or overshooting).
  if (toward > kick) { d = Math.max(120, (K * Math.abs(gap)) / toward * 1000); return { x0: x, x1, v0: (K * gap) / (d / 1000), d }; }
  return { x0: x, x1, v0: s * kick, d };
}
/* The pill's height: eases from h0 back to the row's height H, plus a stretch bump of A px that
   rises at once (so the leading edge runs ahead) and is gone with zero speed by t = d. */
type Grow = { h0: number; H: number; A: number; d: number };
function growAt(g: Grow, t: number) {
  if (!(t < g.d)) return g.H;
  const v = t > 0 ? t / g.d : 0, w = 1 - v;
  return g.H + (g.h0 - g.H) * w * w * (1 + 2 * v) + g.A * 6.75 * v * w * w;
}

function useSlideCore(list: Ref<HTMLElement>, pill: Ref<HTMLElement>, row: string) {
  const s = useRef({
    on: false, cg: { x0: 0, x1: 0, v0: 0, d: 0 } as Glide, ct: 0, hg: { h0: 0, H: 0, A: 0, d: 0 } as Grow, ht: 0,
    until: 0, raf: 0, lastO: "", lastL: "", lastW: "", lastT: "", lastH: "", lastAD: "", lastS: "",
  });
  useEffect(() => () => cancelAnimationFrame(s.current.raf), []);
  const writePill = (el: HTMLElement, r: HTMLElement, at: { t: number; l: number }, rw: number, c: number, hh: number, cv: number) => {
    const h = s.current;
    // Write only what changed: rewriting identical styles each frame churns
    // style recalc for no visible gain.
    if (h.lastO !== "1") { el.style.opacity = "1"; h.lastO = "1"; }
    const lf = at.l + "px"; if (h.lastL !== lf) { el.style.left = lf; h.lastL = lf; }
    const wd = rw + "px"; if (h.lastW !== wd) { el.style.width = wd; h.lastW = wd; }
    const tr = `translateY(${(c - hh / 2).toFixed(2)}px)`; if (h.lastT !== tr) { el.style.transform = tr; h.lastT = tr; }
    const ht = Math.max(10, hh).toFixed(2) + "px"; if (h.lastH !== ht) { el.style.height = ht; h.lastH = ht; }
    /* The screen-switch fade-in ("on") is timed to this row's own stagger slot
       (screen.ts numbers rows --i; rows animate at 40ms + --i*28ms over 300ms),
       so the pill arrives with its row instead of floating there ahead of it. */
    let ii = -1;
    for (let n: HTMLElement | null = r; n && n !== list.current; n = n.parentElement) {
      const v = n.style?.getPropertyValue("--i");
      if (v) { ii = parseInt(v, 10); break; }
    }
    const ad = ii >= 0 ? `${40 + Math.min(ii, 12) * 28}ms` : "60ms";
    if (h.lastAD !== ad) { el.style.animationDelay = ad; h.lastAD = ad; }
    // Speed 0..1 (a long jump starts near 2000px/s): slide.css fades a faint glow in with it.
    const sp = Math.min(1, Math.abs(cv) / 1600).toFixed(2);
    if (h.lastS !== sp) { el.style.setProperty("--spd", sp); h.lastS = sp; }
  };
  const hidePill = (el: HTMLElement) => {
    const h = s.current;
    if (h.lastO !== "0") { el.style.opacity = "0"; el.style.height = "0px"; el.style.transform = "none"; }
    h.lastO = "0"; h.lastL = h.lastW = h.lastT = h.lastH = ""; h.lastAD = h.lastS = ""; h.on = false;
  };
  const step = (now: number) => {
    const h = s.current; h.raf = 0;
    const el = pill.current, r = list.current?.querySelector<HTMLElement>(row);
    if (!el) return;
    if (!r || !r.offsetHeight) { hidePill(el); return; }
    const at = placeIn(r, el.offsetParent), H = r.offsetHeight, C = at.t + H / 2, rw = r.offsetWidth;
    if (!h.on || still()) {
      h.cg = { x0: C, x1: C, v0: 0, d: 0 }; h.hg = { h0: H, H, A: 0, d: 0 }; h.ct = h.ht = now; h.on = true;
    } else {
      const [c, cv] = glideAt(h.cg, now - h.ct), hh = growAt(h.hg, now - h.ht);
      if (Math.abs(C - h.cg.x1) > 0.5) {
        h.cg = launch(c, cv, C); h.ct = now;
        // Stretch with the move (about 30% of the distance, capped), minus any stretch already there.
        const A = Math.max(0, Math.min(0.3 * Math.abs(C - c), 2.5 * H, 120) - Math.max(0, hh - H));
        h.hg = { h0: hh, H, A, d: h.cg.d * 0.62 }; h.ht = now;
      } else h.cg.x1 = C; // sub-half-pixel drift: follow it without restarting the glide
      if (Math.abs(H - h.hg.H) > 0.5) { h.hg = { h0: hh, H, A: 0, d: 220 }; h.ht = now; }
      else h.hg.H = H;
    }
    const [c, cv] = glideAt(h.cg, now - h.ct), hh = growAt(h.hg, now - h.ht);
    const moving = now - h.ct < h.cg.d || now - h.ht < h.hg.d;
    writePill(el, r, at, rw, c, hh, cv);
    if (moving || now < h.until) h.raf = requestAnimationFrame(step);
  };
  /* Snap directly inside a ResizeObserver callback (when layout is already clean)
     so resizing the sidebar never forces a synchronous layout or kicks off a
     450ms polling rAF loop. */
  const syncNow = (r: HTMLElement | null) => {
    const h = s.current, el = pill.current;
    if (!el) return;
    if (!r || !r.offsetHeight) {
      if (h.raf) { cancelAnimationFrame(h.raf); h.raf = 0; }
      h.until = 0;
      hidePill(el);
      return;
    }
    const at = placeIn(r, el.offsetParent), H = r.offsetHeight, C = at.t + H / 2, rw = r.offsetWidth;
    const now = performance.now();
    const moving = h.on && (now - h.ct < h.cg.d || now - h.ht < h.hg.d);
    if (moving) {
      const lf = at.l + "px"; if (h.lastL !== lf) { el.style.left = lf; h.lastL = lf; }
      const wd = rw + "px"; if (h.lastW !== wd) { el.style.width = wd; h.lastW = wd; }
      return;
    }
    if (h.raf) { cancelAnimationFrame(h.raf); h.raf = 0; }
    h.until = 0;
    h.cg = { x0: C, x1: C, v0: 0, d: 0 };
    h.hg = { h0: H, H, A: 0, d: 0 };
    h.ct = h.ht = now;
    h.on = true;
    writePill(el, r, at, rw, C, H, 0);
  };
  /* dir is no longer needed (the glide reads the direction from the move); kept for callers. */
  const slide = (fresh: boolean, _dir?: number) => {
    const h = s.current;
    if (fresh) { h.on = false; h.until = 0; }
    else h.until = performance.now() + 450;
    if (!h.raf) h.raf = requestAnimationFrame(step);
  };
  return { slide, syncNow };
}

export function useSlide(list: Ref<HTMLElement>, pill: Ref<HTMLElement>, row: string) {
  return useSlideCore(list, pill, row).slide;
}

export function useSlideOn(list: Ref<HTMLElement>, pill: Ref<HTMLElement>, row: string, sel: number, items: unknown) {
  const slide = useSlide(list, pill, row), was = useRef(sel);
  useLayoutEffect(() => slide(true), [items]);
  useLayoutEffect(() => {
    slide(false, sel > was.current ? 1 : sel < was.current ? -1 : 0); was.current = sel;
    list.current?.querySelector<HTMLElement>(row)?.scrollIntoView({ block: "nearest" });
  }, [sel]);
  return slide;
}

export function useNavSlide(
  list: Ref<HTMLElement>, pill: Ref<HTMLElement>, row: string, activeKey?: string | null,
  opts?: { open?: boolean; freshKey?: unknown; track?: boolean | (() => boolean); onRow?: (el: HTMLElement | null) => void },
) {
  const open = opts?.open ?? true, { slide, syncNow } = useSlideCore(list, pill, row);
  const prev = useRef({ key: null as string | null, top: 0, h: 0, w: 0, fresh: opts?.freshKey });

  useEffect(() => {
    if (!open) { prev.current.key = null; return; }
    const el = list.current;
    if (!el) return;
    let lastW = el.clientWidth, lastH = el.scrollHeight, rafId = 0;
    const applyResize = (force: boolean) => {
      const cur = list.current;
      if (!cur) return;
      const cw = cur.clientWidth, ch = cur.scrollHeight;
      if (!force && cw === lastW && ch === lastH) return;
      lastW = cw;
      lastH = ch;
      const activeRow = cur.querySelector<HTMLElement>(row);
      if (activeRow) {
        prev.current.top = placeIn(activeRow, pill.current ? pill.current.offsetParent : cur).t;
        prev.current.h = activeRow.offsetHeight;
        prev.current.w = activeRow.offsetWidth;
      }
      syncNow(activeRow);
    };
    const snap = () => {
      cancelAnimationFrame(rafId);
      rafId = requestAnimationFrame(() => {
        rafId = 0;
        applyResize(true);
      });
    };
    const ro = typeof ResizeObserver === "function" ? new ResizeObserver(() => applyResize(false)) : null;
    ro?.observe(el);
    window.addEventListener("themechange", snap);
    window.addEventListener("usertheme", snap);
    window.addEventListener("resize", snap, { passive: true });
    return () => {
      cancelAnimationFrame(rafId);
      ro?.disconnect();
      window.removeEventListener("themechange", snap);
      window.removeEventListener("usertheme", snap);
      window.removeEventListener("resize", snap);
    };
  }, [open]);

  useLayoutEffect(() => {
    const el = list.current;
    if (!open || !el) { prev.current = { key: null, top: 0, h: 0, w: 0, fresh: opts?.freshKey }; return; }
    const activeRow = el.querySelector<HTMLElement>(row);
    opts?.onRow?.(activeRow);
    const p = prev.current, freshChanged = p.fresh !== opts?.freshKey;
    if (!activeRow) {
      if (p.key !== null || freshChanged) slide(true);
      prev.current = { key: null, top: 0, h: 0, w: 0, fresh: opts?.freshKey };
      return;
    }
    const key = activeKey ?? activeRow.dataset.k ?? activeRow.id ?? "__on__";
    const top = placeIn(activeRow, pill.current ? pill.current.offsetParent : el).t;
    const h = activeRow.offsetHeight, w = activeRow.offsetWidth;
    const dir = top > p.top ? 1 : top < p.top ? -1 : 0;
    const tracking = typeof opts?.track === "function" ? opts.track() : !!opts?.track;
    if (freshChanged || p.key === null) slide(true);
    else if (key !== p.key) slide(false, dir);
    else if (Math.abs(w - p.w) > 0.5 && Math.abs(top - p.top) <= 0.5 && Math.abs(h - p.h) <= 0.5) slide(true);
    else if (tracking || Math.abs(top - p.top) > 0.5 || Math.abs(h - p.h) > 0.5) slide(false, dir);
    prev.current = { key, top, h, w, fresh: opts?.freshKey };
  });

  return slide;
}
