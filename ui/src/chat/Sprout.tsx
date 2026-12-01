/* Something that grows up out of the message box's top edge: the commands offered for "/" (Composer.tsx) and the
   answer to a /btw question (Btw.tsx). One outline with the box, the way Find grows out of the chat bar's tab
   (PullBar.tsx): it rises out of the box's edge on a spring, a little past and back, with a hollow curve at each foot
   where it joins the edge (tab.tsx drawerPaths, standing up), and sinks back into the edge when it goes. What it holds
   rides its top edge and shows once it has mostly grown; it stays drawn while it sinks away.
   Its glass is the message box's own, cut to the outline, and the box's line runs on round it: the stretch of the
   box's edge it stands on is covered, so the two read as one shape. With reduced motion it is simply there or not. */
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { drawerPaths } from "./tab";

/* the spring (stiffness, damping, unit mass): a little past, then back */
const STIFF = 560, DAMP = 30;
/* the room each foot's hollow curve takes beside what it holds */
export const FOOT = 12;

export function Sprout({ open, id, cls, children, onGone }: { open: boolean; id?: string; cls?: string; children: any; onGone?(): void }) {
  const box = useRef<HTMLDivElement>(null), body = useRef<HTMLDivElement>(null), glass = useRef<HTMLDivElement>(null);
  const shape = useRef<SVGPathElement>(null), seam = useRef<SVGPathElement>(null), svg = useRef<SVGSVGElement>(null);
  /* k: how far it has grown out of the edge, 0 to 1 (past 1 on the spring); v: how fast it is changing */
  const k = useRef(0), v = useRef(0), raf = useRef(0), size = useRef({ w: 0, h: 0 });
  /* what it holds, kept while it sinks away after `open` went false */
  const kept = useRef<any>(children);
  if (open) kept.current = children;
  const [shown, setShown] = useState(open);
  if (open && !shown) setShown(true);
  /* drawn from the render that opens it, so what it holds is there for whoever measures it in that same render */
  const drawn = open || shown;

  const draw = () => {
    const { w, h } = size.current, el = box.current;
    if (!el || !w || !h) return;
    const g = Math.max(0, k.current), p = drawerPaths(w, h, { up: true, k: g });
    el.style.width = w + "px"; el.style.height = h + "px";
    svg.current!.setAttribute("viewBox", `0 0 ${w} ${h + 1}`);
    svg.current!.setAttribute("width", String(w)); svg.current!.setAttribute("height", String(h + 1));
    shape.current!.setAttribute("d", p.line);
    /* the stretch of the box's edge it stands on (from its left foot to its right), covered: its own line runs on */
    const top = (h - 0.5 - 0.5 * Math.min(g, 1)).toFixed(2), bottom = (h - 0.5 + 0.5 * Math.min(g, 1) + 0.25).toFixed(2);
    seam.current!.setAttribute("d", `M0 ${top}H${w}V${bottom}H0Z`);
    glass.current!.style.clipPath = `path('${p.fill}')`;
    /* what it holds rides the top edge, and is seen once it has mostly grown */
    body.current!.style.transform = `translateY(${((1 - Math.min(g, 1)) * (h - 1)).toFixed(2)}px)`;
    body.current!.style.opacity = String(Math.max(0, Math.min(1, (g - 0.55) / 0.35)));
  };

  const run = () => {
    cancelAnimationFrame(raf.current);
    const goal = open ? 1 : 0;
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
      k.current = goal; v.current = 0; draw();
      if (!open) { setShown(false); onGone && onGone(); }
      return;
    }
    let last = performance.now();
    const step = (now: number) => {
      const dt = Math.min(0.032, (now - last) / 1000); last = now;
      const a = -STIFF * (k.current - goal) - DAMP * v.current;
      v.current += a * dt; k.current += v.current * dt;
      /* sinking back, it stops at the edge rather than dipping through it */
      if (!open && k.current < 0) { k.current = 0; v.current = 0; }
      draw();
      if (Math.abs(k.current - goal) < 0.002 && Math.abs(v.current) < 0.01) {
        k.current = goal; v.current = 0; draw();
        if (!open) { setShown(false); onGone && onGone(); }
        return;
      }
      raf.current = requestAnimationFrame(step);
    };
    raf.current = requestAnimationFrame(step);
  };

  /* its size: what it holds, laid out on its own, and a foot's room each side */
  useLayoutEffect(() => {
    const b = body.current;
    if (!b || !drawn) return;
    const measure = () => { size.current = { w: Math.ceil(b.offsetWidth) + FOOT * 2, h: Math.ceil(b.offsetHeight) }; draw(); };
    measure();
    const ro = new ResizeObserver(measure); ro.observe(b);
    return () => ro.disconnect();
  }, [drawn]);
  useLayoutEffect(() => { if (drawn) run(); return () => cancelAnimationFrame(raf.current); }, [open, drawn]);

  if (!drawn) return null;
  return (
    <div class={"sprout" + (cls ? " " + cls : "") + (open ? " on" : "")} id={id} ref={box}>
      <div class="sp-glass" ref={glass} aria-hidden="true" />
      <svg class="sp-shape" ref={svg} aria-hidden="true"><path class="f" ref={seam} /><path class="s" ref={shape} /></svg>
      <div class="sp-body" ref={body} inert={!open} aria-hidden={open ? undefined : "true"}>{open ? children : kept.current}</div>
    </div>
  );
}
