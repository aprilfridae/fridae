/* The one thing that comes up from the bottom of a phone: a sheet of choices. Never two at once. It closes on a drag
   down, a tap beside it, its handle, or the phone's own back. */
import { render, type ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { still } from "../util";
import { sheetClosed, sheetOpened } from "./nav";

export const GLIDE = "cubic-bezier(0.32, 0.72, 0, 1)";

/** Draws its children in a box of their own at the end of the page, clear of any glass or transform they are written in. */
function Portal({ children }: { children: ComponentChildren }) {
  const box = useRef<HTMLDivElement | null>(null);
  useLayoutEffect(() => {
    box.current ||= document.body.appendChild(Object.assign(document.createElement("div"), { className: "ph-over" }));
    render(<>{children}</>, box.current);
  });
  useLayoutEffect(() => () => { if (box.current) { render(null, box.current); box.current.remove(); box.current = null; } }, []);
  return null;
}

type Props = { open: boolean; onClose: () => void; title?: ComponentChildren; label?: string; id?: string; cls?: string; children: ComponentChildren };

export function Sheet({ open, onClose, children, ...rest }: Props) {
  const [shown, setShown] = useState(open), kept = useRef({ children, rest }), close = useRef(onClose), id = useRef(0);
  close.current = onClose;
  if (open) kept.current = { children, rest };
  if (open && !shown) setShown(true);
  useEffect(() => {
    if (!open) return;
    id.current = sheetOpened(() => close.current());
    return () => sheetClosed(id.current);
  }, [open]);
  if (!open && !shown) return null;
  return <Portal><Panel {...kept.current.rest} open={open} onClose={() => close.current()} gone={() => setShown(false)}>{kept.current.children}</Panel></Portal>;
}

function Panel({ open, onClose, gone, title, label, id, cls, children }: Props & { gone: () => void }) {
  const box = useRef<HTMLDivElement>(null), veil = useRef<HTMLDivElement>(null), body = useRef<HTMLDivElement>(null), at = useRef(0);
  const opened = useRef(false), back = useRef<Element | null>(null);

  const run = (from: number, to: number, ms: number) => {
    const el = box.current!, h = el.offsetHeight || 1, how = { duration: still() ? 1 : ms, easing: GLIDE, fill: "both" as const };
    veil.current!.animate([{ opacity: 1 - from / h }, { opacity: 1 - to / h }], how);
    return el.animate([{ transform: `translateY(${from}px)` }, { transform: `translateY(${to}px)` }], how);
  };
  useLayoutEffect(() => {
    const el = box.current!;
    if (open) {
      opened.current = true; at.current = 0; back.current = document.activeElement;
      run(el.offsetHeight, 0, 360);
      el.focus({ preventScroll: true });
    } else if (opened.current) {
      const a = run(at.current, el.offsetHeight + 40, 260);
      a.onfinish = gone;
      const b = back.current as HTMLElement | null;
      if (b?.isConnected && !b.matches("textarea, input")) b.focus?.({ preventScroll: true });
    }
  }, [open]);

  /* Dragging: anywhere on it once what is under the finger is scrolled to its top, so a list still scrolls as a list. */
  useEffect(() => {
    const el = box.current!;
    let y0 = 0, x0 = 0, t0 = 0, state: "" | "maybe" | "drag" | "no" = "", grip = false, scroller: HTMLElement | null = null;
    const down = (x: number, y: number, t: Element) => {
      x0 = x; y0 = y; t0 = performance.now(); state = "maybe"; grip = !!t.closest(".ph-sheet-top"); scroller = null;
      for (let n: Element | null = t; n && n !== el; n = n.parentElement)
        if (n.scrollHeight > n.clientHeight + 1 && /auto|scroll/.test(getComputedStyle(n).overflowY)) { scroller = n as HTMLElement; break; }
    };
    const over = (x: number, y: number): boolean => {
      const dy = y - y0, dx = x - x0;
      if (state === "maybe") {
        if (Math.abs(dy) < 7 && Math.abs(dx) < 7) return false;
        state = dy > 0 && dy > Math.abs(dx) && (grip || !scroller || scroller.scrollTop <= 0) ? "drag" : "no";
        if (state === "drag") { y0 = y; el.getAnimations().forEach((a) => a.cancel()); }
      }
      if (state !== "drag") return false;
      at.current = Math.max(0, y - y0);
      el.style.transform = `translateY(${at.current}px)`;
      veil.current!.getAnimations().forEach((a) => a.cancel());
      veil.current!.style.opacity = String(1 - at.current / el.offsetHeight);
      return true;
    };
    const up = () => {
      if (state === "drag") {
        const fast = at.current / Math.max(1, performance.now() - t0) > 0.6;
        el.style.transform = ""; veil.current!.style.opacity = "";
        if (at.current > Math.min(140, el.offsetHeight * 0.35) || (fast && at.current > 24)) onClose();
        else { run(at.current, 0, 260); at.current = 0; }
      }
      state = "";
    };
    const ts = (e: TouchEvent) => { if (e.touches.length === 1) down(e.touches[0].clientX, e.touches[0].clientY, e.target as Element); };
    const tm = (e: TouchEvent) => { if (over(e.touches[0].clientX, e.touches[0].clientY) && e.cancelable) e.preventDefault(); };
    const mm = (e: MouseEvent) => { over(e.clientX, e.clientY); };
    const mu = () => { up(); removeEventListener("mousemove", mm); removeEventListener("mouseup", mu); };
    const md = (e: MouseEvent) => { if (!(e.target as Element).closest(".ph-sheet-top")) return; down(e.clientX, e.clientY, e.target as Element); addEventListener("mousemove", mm); addEventListener("mouseup", mu); };
    el.addEventListener("touchstart", ts, { passive: true }); el.addEventListener("touchmove", tm, { passive: false });
    el.addEventListener("touchend", up); el.addEventListener("touchcancel", up); el.addEventListener("mousedown", md);
    return () => { removeEventListener("mousemove", mm); removeEventListener("mouseup", mu); };
  }, []);

  const keys = (e: KeyboardEvent) => {
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); onClose(); return; }
    if (e.key !== "Tab") return;
    const stops = [...box.current!.querySelectorAll<HTMLElement>("button:not([disabled]), input:not([disabled]), textarea, select, a[href]")].filter((n) => n.offsetParent);
    const i = stops.indexOf(document.activeElement as HTMLElement), to = e.shiftKey ? i - 1 : i + 1;
    if (to < 0 || to >= stops.length) { e.preventDefault(); stops[to < 0 ? stops.length - 1 : 0]?.focus(); }
  };
  return (
    <div class={"ph-lay" + (cls ? " " + cls : "")} id={id} inert={!open}>
      <div class="ph-veil" ref={veil} onClick={onClose} />
      <div class="ph-sheet" ref={box} role="dialog" aria-modal="true" aria-label={label || (typeof title === "string" ? title : undefined)} tabIndex={-1} onKeyDown={keys}>
        <div class="ph-sheet-top">
          <button type="button" class="ph-grab" aria-label="Close" onClick={onClose}><i /></button>
          {title && <h2>{title}</h2>}
        </div>
        <div class="ph-sheet-body" ref={body}>{children}</div>
      </div>
    </div>
  );
}

/** A line of a sheet or a page: the whole width is the button. */
export function Line({ icon, name, hint, value, danger, on, off, more, onClick, cls }: {
  icon?: ComponentChildren; name: ComponentChildren; hint?: ComponentChildren; value?: ComponentChildren;
  danger?: boolean; on?: boolean; off?: boolean; more?: boolean; onClick?: () => void; cls?: string;
}) {
  return (
    <button type="button" class={"ph-line" + (danger ? " danger" : "") + (cls ? " " + cls : "")} disabled={off} aria-pressed={on} onClick={onClick}>
      {icon && <span class="ph-line-i" aria-hidden="true">{icon}</span>}
      <span class="ph-line-t"><span>{name}</span>{hint && <small>{hint}</small>}</span>
      {value !== undefined && <span class="ph-line-v">{value}</span>}
      {on && CHECK}
      {more && MORE}
    </button>
  );
}
const CHECK = <svg class="ph-tick" width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.5 9.5 7.2 13 14.5 5.2" /></svg>;
const MORE = <svg class="ph-more" width="8" height="14" viewBox="0 0 8 14" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M1.5 1.5 6.5 7l-5 5.5" /></svg>;
export const Lines = ({ title, children }: { title?: ComponentChildren; children: ComponentChildren }) => <section class="ph-group">{title && <h3>{title}</h3>}<div class="ph-lines">{children}</div></section>;
