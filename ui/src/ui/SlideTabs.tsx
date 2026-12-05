/* Reusable sliding-highlight segmented tabs (shared across Settings, Usage, Unified Memory, Director
   Jobs | Plans, and every Segmented control): uses .wg-tabs / .wg-tab / .wg-tab-hi in settings.css
   so look, spacing, anti-jitter bold width reserve, keyboard arrows, and sliding motion are 1:1. */
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";

export type SlideTabItem<T extends string = string> = {
  id: T;
  label: ComponentChildren;
  text?: string;
  domId?: string;
  count?: number;
  dot?: boolean;
  off?: boolean;
  title?: string;
  say?: string;
  dataM?: string;
  data?: Record<string, string>;
};

export function SlideTabs<T extends string = string>({
  id,
  items,
  value,
  onChange,
  label,
  labelledBy,
  busy,
  disabled,
  cls,
}: {
  id?: string;
  items: SlideTabItem<T>[];
  value: T | null;
  onChange: (id: T) => void;
  label?: string;
  labelledBy?: string;
  busy?: boolean;
  disabled?: boolean;
  cls?: string;
}) {
  const list = useRef<HTMLDivElement>(null);
  const hi = useRef<HTMLSpanElement>(null);
  const placed = useRef(false);
  const prevVal = useRef<T | null>(value);

  /* slid to a tab picked; put straight there the first time, and when the container's width changes */
  const place = (slide: boolean, scrollTab = false) => {
    const l = list.current;
    const h = hi.current;
    if (!l || !h) return;
    const on = l.querySelector(".wg-tab.on") as HTMLElement | null;
    if (!on) {
      h.style.opacity = "0";
      h.style.width = "0px";
      return;
    }
    if (!slide) h.style.transition = "none";
    h.style.opacity = "";
    h.style.width = on.offsetWidth + "px";
    h.style.transform = "translateX(" + on.offsetLeft + "px)";
    if (!slide) {
      void h.offsetWidth;
      h.style.transition = "";
    }
    placed.current = true;
    /* Scroll ONLY this horizontal tab strip (never scrollIntoView, which would yank ancestor pages like Settings) */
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
    /* container width changed: jump straight there; a tab's own size changed (dot/count): slide with it */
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
    const i = items.findIndex((c) => c.id === value);
    const step = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0;
    if (!step || !items.length) return;
    e.preventDefault();
    const base = i < 0 ? 0 : i;
    const next = items[(base + step + items.length) % items.length];
    onChange(next.id);
    requestAnimationFrame(() => {
      const b = list.current && (list.current.querySelector(".wg-tab.on") as HTMLElement | null);
      if (b) b.focus();
    });
  };

  const hasSel = value !== null && items.some((c) => c.id === value);

  return (
    <div
      id={id}
      class={"wg-tabs" + (cls ? " " + cls : "")}
      role="tablist"
      aria-label={label}
      aria-labelledby={labelledBy}
      aria-busy={busy === undefined ? undefined : busy ? "true" : "false"}
      ref={list}
      onKeyDown={onKeyDown}
    >
      <span class="wg-tab-hi" ref={hi} aria-hidden="true"></span>
      {items.map((c, idx) => {
        const on = c.id === value;
        const reserve = typeof c.label === "string" ? c.label : c.text;
        return (
          <button
            type="button"
            key={c.id}
            id={c.domId}
            {...(c.data || {})}
            class={"wg-tab" + (on ? " on" : "") + (c.off ? " off" : "")}
            role="tab"
            aria-label={c.say}
            aria-selected={on ? "true" : "false"}
            tabIndex={on || (!hasSel && idx === 0) ? 0 : -1}
            data-m={c.dataM}
            disabled={disabled}
            onClick={() => onChange(c.id)}
            title={c.title}
          >
            {c.dot && <span class={"wg-dot" + (c.off ? " off" : "")} aria-hidden="true"></span>}
            {reserve !== undefined ? (
              <span class="wg-tab-name" data-t={reserve}><span>{c.label}</span></span>
            ) : (
              <span class="wg-tab-name"><span>{c.label}</span></span>
            )}
            {c.count ? <small class="wg-tab-count">{c.count}</small> : null}
          </button>
        );
      })}
    </div>
  );
}
