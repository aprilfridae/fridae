/* Reusable height-morphing list pane (extracted from Settings › Connections):
   Smoothly transitions height via ResizeObserver when content changes, and fades only rows whose text or
   key changed when switching views (`k`), avoiding full-tree flash or height jumps. */
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";

const reduced = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

export function MorphPane({
  k,
  cls,
  role = "region",
  children,
}: {
  k: string;
  cls?: string;
  role?: "region" | "tabpanel" | "list" | "group";
  children: ComponentChildren;
}) {
  const box = useRef<HTMLDivElement>(null);
  const inner = useRef<HTMLDivElement>(null);
  const last = useRef(0);
  const t = useRef<number>(0);
  const morphUntil = useRef(0);
  const seen = useRef<Map<string, string>>(new Map());
  const was = useRef<string | null>(null);
  const prevCount = useRef<number | null>(null);

  const free = () => {
    clearTimeout(t.current);
    if (box.current) box.current.style.height = "";
  };

  const grow = (to: number, allowMorph: boolean) => {
    const b = box.current;
    if (!b) return;
    if (allowMorph && b.style.height && Math.abs(parseFloat(b.style.height) - to) < 0.5) {
      last.current = to;
      return;
    }
    const from = b.style.height ? b.getBoundingClientRect().height : last.current;
    last.current = to;
    if (!allowMorph || !from || Math.abs(from - to) < 0.5 || reduced()) {
      free();
      return;
    }
    b.style.transition = "none";
    b.style.height = from + "px";
    void b.offsetHeight;
    b.style.transition = "";
    b.style.height = to + "px";
    clearTimeout(t.current);
    t.current = setTimeout(free, 360) as unknown as number;
  };

  useEffect(() => {
    const b = box.current;
    if (!b) return;
    const end = (e: TransitionEvent) => {
      if (e.target === b && e.propertyName === "height") free();
    };
    b.addEventListener("transitionend", end);
    return () => {
      b.removeEventListener("transitionend", end);
      clearTimeout(t.current);
    };
  }, []);

  useLayoutEffect(() => {
    const i = inner.current;
    if (!i) return;
    const rows = Array.from(i.children) as HTMLElement[];
    const keyOf = (r: HTMLElement, n: number) => r.dataset.k || r.dataset.ai || r.className + ":" + n;
    const switched = was.current !== null && was.current !== k;
    const countChanged = prevCount.current !== null && prevCount.current !== rows.length;
    if (switched || countChanged) morphUntil.current = performance.now() + 260;
    if (switched && !reduced()) {
      rows.forEach((r, n) => {
        if (seen.current.get(keyOf(r, n)) === r.textContent) return;
        r.classList.remove("wg-fresh");
        void r.offsetWidth;
        r.classList.add("wg-fresh");
        r.addEventListener("animationend", () => r.classList.remove("wg-fresh"), { once: true });
      });
    }
    was.current = k;
    prevCount.current = rows.length;
    seen.current = new Map(rows.map((r, n) => [keyOf(r, n), r.textContent || ""]));
    grow(i.offsetHeight, performance.now() <= morphUntil.current);
  });

  useLayoutEffect(() => {
    const i = inner.current;
    if (!i || typeof ResizeObserver !== "function") return;
    const ro = new ResizeObserver(() => {
      if (!inner.current) return;
      grow(inner.current.offsetHeight, performance.now() <= morphUntil.current);
    });
    ro.observe(i);
    return () => ro.disconnect();
  }, []);

  return (
    <div class={"wg-pane" + (cls ? " " + cls : "")} ref={box}>
      <div class="wg-list" ref={inner} role={role}>
        {children}
      </div>
    </div>
  );
}
