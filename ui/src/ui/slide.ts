/* Spring-sliding row highlight (.slide-hi) and roving keyboard focus for lists and panel navbars. */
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

export function useSlide(list: Ref<HTMLElement>, pill: Ref<HTMLElement>, row: string) {
  const s = useRef({ t: 0, b: 0, vt: 0, vb: 0, on: false, dir: 1, until: 0, raf: 0, then: 0 });
  useEffect(() => () => cancelAnimationFrame(s.current.raf), []);
  const step = (now: number) => {
    const h = s.current; h.raf = 0;
    const el = pill.current, r = list.current?.querySelector<HTMLElement>(row);
    if (!el) return;
    if (!r || !r.offsetHeight) { el.style.opacity = "0"; el.style.height = "0px"; el.style.transform = "none"; h.on = false; return; }
    const at = placeIn(r, el.offsetParent), T = at.t, B = T + r.offsetHeight, rw = r.offsetWidth;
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
    el.style.opacity = "1"; el.style.left = at.l + "px"; el.style.width = rw + "px";
    el.style.transform = `translateY(${h.t.toFixed(2)}px)`; el.style.height = Math.max(10, h.b - h.t).toFixed(2) + "px";
    if (moving || now < h.until) h.raf = requestAnimationFrame(step);
  };
  return (fresh: boolean, dir?: number) => {
    const h = s.current;
    if (fresh) h.on = false;
    if (dir) h.dir = dir;
    h.until = performance.now() + 450;
    if (!h.raf) { h.then = performance.now(); h.raf = requestAnimationFrame(step); }
  };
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
  const open = opts?.open ?? true, slide = useSlide(list, pill, row);
  const prev = useRef({ key: null as string | null, top: 0, h: 0, w: 0, fresh: opts?.freshKey });

  useEffect(() => {
    if (!open) { prev.current.key = null; return; }
    const el = list.current;
    if (!el) return;
    let lastW = el.clientWidth, lastH = el.scrollHeight, rafId = 0;
    const snap = () => {
      cancelAnimationFrame(rafId);
      rafId = requestAnimationFrame(() => {
        rafId = 0;
        const cur = list.current;
        if (!cur) return;
        lastW = cur.clientWidth;
        lastH = cur.scrollHeight;
        const activeRow = cur.querySelector<HTMLElement>(row);
        if (activeRow) {
          prev.current.top = placeIn(activeRow, pill.current ? pill.current.offsetParent : cur).t;
          prev.current.h = activeRow.offsetHeight;
          prev.current.w = activeRow.offsetWidth;
        }
        slide(true);
      });
    };
    const ro = typeof ResizeObserver === "function" ? new ResizeObserver(() => {
      const cur = list.current;
      if (!cur) return;
      if (cur.clientWidth !== lastW || cur.scrollHeight !== lastH) snap();
    }) : null;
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
