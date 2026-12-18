/* Reusable sliding-highlight segmented tabs (.wg-tabs / .wg-tab / .wg-tab-hi). */
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";

export type SlideTabItem<T extends string = string> = {
  id: T; label: ComponentChildren; text?: string; domId?: string; count?: number;
  dot?: boolean; off?: boolean; title?: string; say?: string; dataM?: string; data?: Record<string, string>;
};

export function SlideTabs<T extends string = string>({
  id, items, value, onChange, label, labelledBy, busy, disabled, cls,
}: {
  id?: string; items: SlideTabItem<T>[]; value: T | null; onChange: (id: T) => void;
  label?: string; labelledBy?: string; busy?: boolean; disabled?: boolean; cls?: string;
}) {
  const list = useRef<HTMLDivElement>(null), hi = useRef<HTMLSpanElement>(null);
  const placed = useRef(false), prevVal = useRef<T | null>(value), trRaf = useRef(0);
  useEffect(() => () => cancelAnimationFrame(trRaf.current), []);

  const place = (slide: boolean, scrollTab = false) => {
    const l = list.current, h = hi.current;
    if (!l || !h) return;
    const on = l.querySelector<HTMLElement>(".wg-tab.on");
    if (!on) { h.style.opacity = "0"; h.style.width = "0px"; return; }
    // Skip the writes when already placed: place() runs on every render and
    // resize tick, usually to the same spot. When snapping on resize, clear
    // transition on the next frame instead of forcing a synchronous reflow.
    const tw = on.offsetWidth + "px", tx = `translateX(${on.offsetLeft}px)`;
    if (h.style.width !== tw || h.style.transform !== tx) {
      if (!slide) {
        h.style.transition = "none";
        cancelAnimationFrame(trRaf.current);
        trRaf.current = requestAnimationFrame(() => {
          trRaf.current = 0;
          if (hi.current) hi.current.style.transition = "";
        });
      } else if (trRaf.current) {
        cancelAnimationFrame(trRaf.current);
        trRaf.current = 0;
        h.style.transition = "";
      }
      h.style.opacity = "";
      h.style.width = tw;
      h.style.transform = tx;
    }
    placed.current = true;
    if (scrollTab && l.scrollWidth > l.clientWidth + 1) {
      const left = on.offsetLeft, right = left + on.offsetWidth;
      if (left < l.scrollLeft) l.scrollLeft = left;
      else if (right > l.scrollLeft + l.clientWidth) l.scrollLeft = right - l.clientWidth;
    }
  };

  useLayoutEffect(() => {
    const changed = prevVal.current !== value;
    prevVal.current = value;
    place(placed.current, changed);
  });

  const sig = items.map((c) => `${c.id}:${typeof c.label === "string" ? c.label : c.text || ""}:${c.count || 0}:${c.dot ? 1 : 0}`).join("|");
  useEffect(() => {
    if (typeof ResizeObserver !== "function" || !list.current) return;
    let w = list.current.clientWidth;
    const ro = new ResizeObserver(() => {
      const now = list.current ? list.current.clientWidth : w;
      place(now === w);
      w = now;
    });
    ro.observe(list.current);
    list.current.querySelectorAll(".wg-tab").forEach((t) => ro.observe(t));
    return () => ro.disconnect();
  }, [sig]);

  const onKeyDown = (e: KeyboardEvent) => {
    if (disabled) return;
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (!step || !items.length) return;
    e.preventDefault();
    const i = items.findIndex((c) => c.id === value);
    onChange(items[((i < 0 ? 0 : i) + step + items.length) % items.length].id);
    requestAnimationFrame(() => list.current?.querySelector<HTMLElement>(".wg-tab.on")?.focus());
  };

  const hasSel = value !== null && items.some((c) => c.id === value);
  return (
    <div id={id} class={"wg-tabs" + (cls ? " " + cls : "")} role="tablist" aria-label={label} aria-labelledby={labelledBy} aria-busy={busy === undefined ? undefined : busy ? "true" : "false"} ref={list} onKeyDown={onKeyDown}>
      <span class="wg-tab-hi" ref={hi} aria-hidden="true" />
      {items.map((c, idx) => {
        const on = c.id === value, reserve = typeof c.label === "string" ? c.label : c.text;
        return (
          <button type="button" key={c.id} id={c.domId} {...(c.data || {})} class={"wg-tab" + (on ? " on" : "") + (c.off ? " off" : "")} role="tab" aria-label={c.say} aria-selected={on ? "true" : "false"} tabIndex={on || (!hasSel && idx === 0) ? 0 : -1} data-m={c.dataM} disabled={disabled} onClick={() => onChange(c.id)} title={c.title}>
            {c.dot && <span class={"wg-dot" + (c.off ? " off" : "")} aria-hidden="true" />}
            <span class="wg-tab-name" data-t={reserve}><span>{c.label}</span></span>
            {c.count ? <small class="wg-tab-count">{c.count}</small> : null}
          </button>
        );
      })}
    </div>
  );
}
