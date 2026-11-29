/* The highlight that slides from row to row in every list the keyboard moves through: Command+K's, Find a note's,
   Settings' search and the message box's "/" commands. One pill under the rows (a `.slide-hi` element inside the list,
   which is positioned), on a spring: the edge leading the way moves fast, the other follows, so it stretches toward
   the next row and settles there. With reduced motion it just moves. `row` picks the row the keyboard is on. */
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import "./slide.css";

type Ref<T> = { current: T | null };
const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

/* where the row is in the pill's own box (offsets added up to it, borders and all, so the page's zoom does not matter) */
function placeIn(row: HTMLElement, base: Element | null) {
  let t = 0, l = 0, el: HTMLElement | null = row;
  while (el && el !== base) {
    t += el.offsetTop; l += el.offsetLeft;
    el = el.offsetParent as HTMLElement | null;
    if (el && el !== base) { t += el.clientTop; l += el.clientLeft; }
  }
  return el ? { t, l } : { t: row.offsetTop, l: row.offsetLeft };
}

/* whether the pointer really moved: the browser also reports a move when the list scrolls or a row grows under a
   pointer held still, and taking that as the pointer choosing a row would pull the selection away from the keyboard */
let lx = NaN, ly = NaN;
export function pointerMoved(ev: MouseEvent) {
  if (ev.screenX === lx && ev.screenY === ly) return false;
  lx = ev.screenX; ly = ev.screenY;
  return true;
}

export function useSlide(list: Ref<HTMLElement>, pill: Ref<HTMLElement>, row: string) {
  const s = useRef({ t: 0, b: 0, vt: 0, vb: 0, on: false, dir: 1, until: 0, raf: 0, then: 0 });
  useEffect(() => () => cancelAnimationFrame(s.current.raf), []);
  const step = (now: number) => {
    const h = s.current; h.raf = 0;
    const el = pill.current, r = list.current && (list.current.querySelector(row) as HTMLElement | null);
    if (!el) return;
    if (!r) { el.style.opacity = "0"; h.on = false; return; }
    const at = placeIn(r, el.offsetParent), T = at.t, B = T + r.offsetHeight;
    /* (a frame held up moves it a 30th of a second at most, so it slides rather than jumps) */
    let left = Math.min(1 / 30, Math.max(0, (now - h.then) / 1000)); h.then = now;
    if (!h.on || still()) { h.t = T; h.b = B; h.vt = h.vb = 0; h.on = true; }
    else while (left > 0) {
      const dt = Math.min(0.004, left); left -= dt;
      const kt = h.dir < 0 ? 900 : 260, kb = h.dir > 0 ? 900 : 260;
      h.vt += (kt * (T - h.t) - 2 * Math.sqrt(kt) * 0.78 * h.vt) * dt; h.t += h.vt * dt;
      h.vb += (kb * (B - h.b) - 2 * Math.sqrt(kb) * 0.78 * h.vb) * dt; h.b += h.vb * dt;
    }
    const moving = Math.abs(T - h.t) > 0.3 || Math.abs(B - h.b) > 0.3 || Math.abs(h.vt) > 2 || Math.abs(h.vb) > 2;
    if (!moving) { h.t = T; h.b = B; h.vt = h.vb = 0; }
    el.style.opacity = "1"; el.style.left = at.l + "px"; el.style.width = r.offsetWidth + "px";
    el.style.transform = `translateY(${h.t.toFixed(2)}px)`; el.style.height = Math.max(10, h.b - h.t).toFixed(2) + "px";
    /* (kept going a moment after a change: a row opening in place grows) */
    if (moving || now < h.until) h.raf = requestAnimationFrame(step);
  };
  /* `fresh`: the list itself changed, so the pill is put on its row at once; `dir`: which way the keyboard went */
  return (fresh: boolean, dir?: number) => {
    const h = s.current;
    if (fresh) h.on = false;
    if (dir) h.dir = dir;
    h.until = performance.now() + 450;
    if (!h.raf) { h.then = performance.now(); h.raf = requestAnimationFrame(step); }
  };
}

/* the usual wiring: put on its row afresh when the list changes (`items`), slid when the selection (`sel`) moves, and
   the row kept in view */
export function useSlideOn(list: Ref<HTMLElement>, pill: Ref<HTMLElement>, row: string, sel: number, items: unknown) {
  const slide = useSlide(list, pill, row), was = useRef(sel);
  useLayoutEffect(() => slide(true), [items]);
  useLayoutEffect(() => {
    slide(false, sel > was.current ? 1 : sel < was.current ? -1 : 0); was.current = sel;
    const r = list.current && (list.current.querySelector(row) as HTMLElement | null);
    if (r) r.scrollIntoView({ block: "nearest" });
  }, [sel]);
  return slide;
}
