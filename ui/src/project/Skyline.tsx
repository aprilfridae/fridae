import { useLayoutEffect, useRef } from "preact/hooks";
import type { ComponentChildren } from "preact";
import { BUSY_MS, Pace, onStill, still } from "../motion";
import "./skyline.css";

import { createRidge } from "./ridge";

export function SkylineArt() {
  const ref = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    const canvas = ref.current!;
    const pace = new Pace(BUSY_MS);
    let visible = false,
      elapsed = 0,
      previous = 0;
    let draw: ((seconds: number) => void) | undefined;
    function tick(now: number) {
      if (previous) elapsed += Math.min(80, now - previous) / 1000;
      previous = now;
      draw?.(elapsed);
      pace.ask(tick);
    }
    function refresh() {
      pace.stop();
      previous = 0;
      if (!visible || document.hidden || !canvas.clientWidth || !canvas.clientHeight) return;
      draw = createRidge(canvas);
      if (still()) elapsed = 0;
      draw?.(elapsed);
      if (draw && !still()) pace.ask(tick);
    }
    const view = new IntersectionObserver(([entry]) => {
      visible = entry.isIntersecting;
      refresh();
    });
    const resize = new ResizeObserver(refresh);
    view.observe(canvas);
    resize.observe(canvas);
    window.addEventListener("themechange", refresh);
    document.addEventListener("visibilitychange", refresh);
    const unwatch = onStill(refresh);
    return () => {
      view.disconnect();
      resize.disconnect();
      window.removeEventListener("themechange", refresh);
      document.removeEventListener("visibilitychange", refresh);
      unwatch();
      pace.stop();
    };
  }, []);
  return (
    <div class="sky-art" aria-hidden="true">
      <canvas ref={ref} />
    </div>
  );
}

export function Skyline({ children }: { children: ComponentChildren }) {
  return (
    <div class="sky-heading">
      <SkylineArt />
      {children}
    </div>
  );
}
