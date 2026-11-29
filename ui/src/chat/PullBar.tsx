/* A bar tucked away behind a tab at the top of a page, which slides out when the tab is pressed: a chat's (its name,
   the run's controls), the Overview's (what is going in every project) and Review's (which project to look at). One look
   for every page: the bar, the tab and the top bar above them are one sheet of frosted glass the page runs under, one
   lighter line runs under the bar and round the tab, and the tab is the same size everywhere (TAB_W by TAB_H). Whether
   it is out is remembered under `keep`. While it moves (and while tucked) it is clipped; once out, its menus may hang
   below it again. */
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { TabShape, tabPaths } from "./tab";

export const TAB_W = 148, TAB_H = 16;
/* the top bar's height (its glass is the bar's, reaching up behind it) and how far in the tab sits */
const TOP = 48, TAB_X = 24;
const DOWN = <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M2 3.5l2.5 2.5L7 3.5" /></svg>;

export function PullBar({ keep, what, bar, cls, start, onTuck, children }: { keep: string; what: string; bar: string; cls?: string; start?: boolean; onTuck?(): void; children: any }) {
  /* out or tucked as it was left; `start` says which until it has been pressed once */
  const [out, setOut] = useState(() => { try { const v = localStorage.getItem(keep); return v === null ? !!start : v === "1"; } catch (e) { return !!start; } });
  const [moving, setMoving] = useState(false);
  const me = useRef<HTMLDivElement>(null), glass = useRef<HTMLDivElement>(null), edge = useRef<SVGPathElement>(null), tab = useRef<HTMLButtonElement>(null);
  /* the glass is cut to the top bar, the bar and the tab as one shape, drawn again as the bar slides (over the page,
     which stays still under it). The tab hangs in one place on every page: under the middle of the word "Overview"
     where the top bar's name starts (where Overview's own name is), even if that takes part of it past the left edge;
     TAB_X in when there is no top bar name to go by. */
  useLayoutEffect(() => {
    const el = me.current!, g = glass.current!;
    const title = () => document.querySelector<HTMLElement>("#top .pname");
    const draw = () => {
      const box = el.getBoundingClientRect(), w = box.width, h = box.height, t = title();
      let x = TAB_X;
      if (t && t.offsetParent) {
        /* where the name's words start (not its button's padding), and how wide "Overview" is in its font */
        const r = document.createRange(); r.selectNodeContents(t); const start = r.getBoundingClientRect().left;
        const cx = document.createElement("canvas").getContext("2d");
        if (cx) {
          const cs = getComputedStyle(t), ls = parseFloat(cs.letterSpacing) || 0;
          cx.font = `${cs.fontStyle} ${cs.fontWeight} ${cs.fontSize} ${cs.fontFamily}`;
          x = Math.round(start - box.left + (cx.measureText("Overview").width + ls * 8) / 2 - TAB_W / 2);
        }
      }
      if (tab.current) tab.current.style.left = x + "px";
      /* the line under the bar and round the tab, drawn as one line so its pieces meet exactly */
      if (edge.current) edge.current.setAttribute("d", `M${Math.min(0, x)} 0.5H${x}L` + tabPaths(TAB_W, TAB_H, false, { dx: x }).line.slice(1) + `H${w.toFixed(2)}`);
      g.style.clipPath = `path('M0 0H${w}V${(TOP + h).toFixed(2)}H0Z${tabPaths(TAB_W, TAB_H, false, { dx: x, dy: TOP + h - 1 }).fill}')`;
    };
    draw();
    const ro = new ResizeObserver(draw); ro.observe(el);
    const t = title(); if (t) ro.observe(t);
    return () => ro.disconnect();
  }, []);
  const fold = () => {
    const v = !out; setOut(v); setMoving(true); setTimeout(() => setMoving(false), 320);
    if (!v && onTuck) onTuck();
    try { localStorage.setItem(keep, v ? "1" : "0"); } catch (e) {}
  };
  return (
    <div ref={me} class={"headfold" + (cls ? " " + cls : "") + (out ? " out" : "") + (moving || !out ? " clip" : "")}>
      <div class="hf-glass" ref={glass} />
      <svg class="hf-edge" aria-hidden="true"><path ref={edge} /></svg>
      <div class="hf-in" inert={!out}><div class={bar}>{children}</div></div>
      <button class="hf-tab" ref={tab} aria-expanded={out ? "true" : "false"} aria-label={(out ? "Tuck away " : "Show ") + what} title={(out ? "Tuck away " : "Show ") + what} onClick={fold}><TabShape w={TAB_W} h={TAB_H} />{DOWN}</button>
    </div>
  );
}
