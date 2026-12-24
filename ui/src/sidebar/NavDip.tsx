/* The mark on the panel button in front (Foot.tsx) where layout.css lays the page out: the header's line runs on across
   the sidebar and dips round that button, the way it opens into a menu in the header. The line and its dip are one
   drawing, longer than the sidebar to both sides, and only its place changes. So the browser can slide it on its own, and
   it stays smooth while the panel that was pressed for is still being set up. */
import type { RefObject } from "preact";
import { useLayoutEffect, useRef } from "preact/hooks";
import { drawerPaths } from "../chat/tab";
import { cssZoom } from "../util";

const R = 8; // the corners of the search box under it

/** Where the dip stands round a button `w` wide whose middle is at `mid`: its left end, and its width with the curves it
 * leaves the line by. Round a narrow button it keeps up to 34px between its walls and reaches past it. Its walls stand on
 * whole pixels, and it never starts left of the sidebar. */
export function dipRound(mid: number, w: number) {
  const wide = Math.max(w, Math.min(34 + 2 * R, w + 18));
  return { x: Math.max(0.5, Math.round(mid - wide / 2) + 0.5), w: Math.round(wide) - 1 };
}

export function NavDip({ seg, here }: { seg: RefObject<HTMLElement>; here: string }) {
  const box = useRef<HTMLDivElement>(null), art = useRef<SVGSVGElement>(null), was = useRef({ here: "", d: "" });
  useLayoutEffect(() => {
    const on = seg.current?.querySelector<HTMLElement>("button.on"), svg = art.current;
    if (!on || !svg || !box.current) return;
    const place = () => {
      const all = box.current!.getBoundingClientRect(), b = on.getBoundingClientRect(), z = cssZoom();
      if (!all.width) return;
      const to = dipRound((b.left + b.width / 2 - all.left) / z, b.width / z), p = drawerPaths(to.w, b.height / z, { r: R });
      if (p.line !== was.current.d) {
        const [fill, line] = svg.children;
        fill.setAttribute("d", p.fill); line.setAttribute("d", `M-2000 0.5H0L${p.line.slice(1)}H2000`); was.current.d = p.line;
      }
      svg.style.transform = `translateX(${to.x}px)`;
    };
    /* To another button it slides. When its own moves (the sidebar's width, Shorts' button beside it) it stays round it. */
    if (was.current.here && was.current.here !== here) svg.classList.add("go");
    was.current.here = here;
    place();
    const ro = new ResizeObserver(place);
    ro.observe(box.current); ro.observe(on);
    return () => ro.disconnect();
  }, [here]);
  const still = () => art.current?.classList.remove("go");
  return <div class="nav-dip" ref={box} aria-hidden="true"><svg ref={art} onTransitionEnd={still}><path class="f" /><path class="s" /></svg></div>;
}
