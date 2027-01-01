/* The edge between the chat and a Bot's panel: dragged, or moved with the arrow keys. */
import { useLayoutEffect, useRef } from "preact/hooks";
import { cssZoom, halt, listen } from "../util";
import { BASE, MAX, MIN, fit, keepPanelW, panelW } from "./width";

/** Changes how much room the chat has. One that is at its end stays there, without gliding after it. */
export function atOnce(body: HTMLElement, change: () => void) {
  const sc = body.querySelector<HTMLElement>(":scope > .main .scroll"), end = !!sc && sc.scrollHeight - sc.clientHeight - sc.scrollTop <= 2;
  change();
  if (sc && end) sc.scrollTop = sc.scrollHeight;
}

export function Edge() {
  const w = panelW.use(), ref = useRef<HTMLDivElement>(null);
  const bodyEl = () => ref.current!.closest<HTMLElement>(".body")!;
  const draw = (to: number) => { const b = bodyEl(); atOnce(b, () => b.style.setProperty("--cp-w", to + "px")); ref.current!.setAttribute("aria-valuenow", String(to)); };
  /* the width it has: less than the one that is kept while the window is too small for that */
  const now = () => ref.current!.parentElement!.offsetWidth;
  useLayoutEffect(() => draw(w), [w]);

  const down = (ev: PointerEvent) => {
    if (ev.button !== 0) return;
    ev.preventDefault();
    const grip = ref.current!, z = cssZoom(), room = bodyEl().clientWidth, x0 = ev.clientX, w0 = now();
    let to: number | null = null, raf = 0;
    grip.classList.add("drag");
    document.body.classList.add("side-drag");
    try { grip.setPointerCapture(ev.pointerId); } catch {}
    const move = (e: PointerEvent) => {
      if (to === null && Math.abs(e.clientX - x0) < 3) return;
      to = fit(w0 - (e.clientX - x0) / z, room);
      if (!raf) raf = requestAnimationFrame(() => { raf = 0; draw(to!); });
    };
    const end = () => {
      cancelAnimationFrame(raf);
      offs.forEach((off) => off());
      grip.classList.remove("drag");
      document.body.classList.remove("side-drag");
      if (to !== null) { draw(to); keepPanelW(to); }
    };
    const offs = [listen(grip, "pointermove", move), listen(grip, "pointerup pointercancel lostpointercapture", end)];
  };
  const key = (ev: KeyboardEvent) => {
    const to = ev.key === "ArrowLeft" ? now() + 16 : ev.key === "ArrowRight" ? now() - 16 : ev.key === "Home" ? MIN : ev.key === "End" ? MAX : ev.key === "Enter" ? BASE : null;
    if (to === null) return;
    halt(ev);
    keepPanelW(fit(to, bodyEl().clientWidth));
  };
  return (
    <div
      class="side-grip cp-edge" ref={ref} role="separator" aria-orientation="vertical" aria-label="Panel width" aria-valuemin={MIN} aria-valuemax={MAX} aria-valuenow={w}
      tabIndex={0} title="Drag to resize. Double-click to reset." onPointerDown={down} onDblClick={() => keepPanelW(BASE)} onKeyDown={key}
    />
  );
}
