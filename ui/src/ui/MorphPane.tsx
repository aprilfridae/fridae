/* Shared height-morphing pane (MorphPane), grid accordion (Grow), and avatar hue helpers. */
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";

const reduced = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
const HUES = ["a1", "a2", "a3", "a4"];
export const hueOf = (k: string) => HUES[[...k].reduce((n, c) => (n * 31 + c.charCodeAt(0)) >>> 0, 7) % HUES.length];
export const initialOf = (who: string) => (who.match(/[a-z0-9]/i) || ["?"])[0].toUpperCase();

export function Grow({ open, cls, children }: { open?: boolean; cls?: string; children?: any }) {
  const has = open !== undefined ? open : children !== null && children !== undefined && children !== false;
  const kept = useRef<any>(null), [, redo] = useState(0);
  if (has) kept.current = children;
  const shut = (e: Event) => { if (e.target === e.currentTarget && !has && kept.current) { kept.current = null; redo((n) => n + 1); } };
  return (
    <div class={"wg-grow" + (cls ? " " + cls : "") + (has ? " open" : "")} onTransitionEnd={shut}>
      <div class="wg-grow-in">{has ? children : kept.current}</div>
    </div>
  );
}

export function MorphPane({ k, cls, role = "region", always, children }: {
  k: string; cls?: string; role?: "region" | "tabpanel" | "list" | "group"; always?: boolean; children: ComponentChildren;
}) {
  const box = useRef<HTMLDivElement>(null), inner = useRef<HTMLDivElement>(null);
  const last = useRef(0), t = useRef(0), morphUntil = useRef(0);
  const seen = useRef<Map<string, string>>(new Map()), was = useRef<string | null>(null), prevCount = useRef<number | null>(null);

  const free = () => { clearTimeout(t.current); if (box.current) box.current.style.height = ""; };
  const grow = (to: number, allow: boolean) => {
    const b = box.current; if (!b) return;
    if (allow && b.style.height && Math.abs(parseFloat(b.style.height) - to) < 0.5) { last.current = to; return; }
    const from = b.style.height ? b.getBoundingClientRect().height : last.current;
    last.current = to;
    if (!allow || !from || Math.abs(from - to) < 0.5 || reduced()) { free(); return; }
    b.style.transition = "none"; b.style.height = from + "px"; void b.offsetHeight;
    b.style.transition = ""; b.style.height = to + "px";
    clearTimeout(t.current); t.current = setTimeout(free, always ? 700 : 360) as unknown as number;
  };

  useEffect(() => {
    const b = box.current; if (!b) return;
    const end = (e: TransitionEvent) => { if (e.target === b && e.propertyName === "height") free(); };
    b.addEventListener("transitionend", end);
    return () => { b.removeEventListener("transitionend", end); clearTimeout(t.current); };
  }, []);

  useLayoutEffect(() => {
    const i = inner.current; if (!i) return;
    const rows = Array.from(i.children) as HTMLElement[];
    const keyOf = (r: HTMLElement, n: number) => r.dataset.k || r.dataset.ai || r.className + ":" + n;
    const switched = was.current !== null && was.current !== k;
    if (switched || (prevCount.current !== null && prevCount.current !== rows.length)) morphUntil.current = performance.now() + 260;
    if (switched && !reduced()) {
      rows.forEach((r, n) => {
        if (seen.current.get(keyOf(r, n)) === r.textContent) return;
        r.classList.remove("wg-fresh"); void r.offsetWidth; r.classList.add("wg-fresh");
        r.addEventListener("animationend", () => r.classList.remove("wg-fresh"), { once: true });
      });
    }
    was.current = k; prevCount.current = rows.length;
    seen.current = new Map(rows.map((r, n) => [keyOf(r, n), r.textContent || ""]));
    grow(i.offsetHeight, !!always || performance.now() <= morphUntil.current);
  });

  useLayoutEffect(() => {
    const i = inner.current; if (!i || typeof ResizeObserver !== "function") return;
    const ro = new ResizeObserver(() => { if (inner.current) grow(inner.current.offsetHeight, !!always || performance.now() <= morphUntil.current); });
    ro.observe(i);
    return () => ro.disconnect();
  }, []);

  return <div class={"wg-pane" + (cls ? " " + cls : "")} ref={box}><div class="wg-list" ref={inner} role={role}>{children}</div></div>;
}
