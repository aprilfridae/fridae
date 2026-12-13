import { useLayoutEffect, useRef } from "preact/hooks";
import type { ComponentChildren } from "preact";
import "./skyline.css";

import { createRidge } from "./ridge";

export function SkylineArt() {
  const ref = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    const canvas = ref.current!;
    const reduce = matchMedia("(prefers-reduced-motion: reduce)");
    let visible = false,
      frame = 0,
      elapsed = 0,
      previous = 0;
    let draw: ((seconds: number) => void) | undefined;
    function tick(now: number) {
      if (now - previous >= 32) {
        if (previous) elapsed += Math.min(80, now - previous) / 1000;
        previous = now;
        draw?.(elapsed);
      }
      frame = requestAnimationFrame(tick);
    }
    function refresh() {
      cancelAnimationFrame(frame);
      previous = 0;
      if (!visible || document.hidden || !canvas.clientWidth || !canvas.clientHeight) return;
      draw = createRidge(canvas);
      if (reduce.matches) elapsed = 0;
      draw?.(elapsed);
      if (draw && !reduce.matches) frame = requestAnimationFrame(tick);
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
    reduce.addEventListener("change", refresh);
    return () => {
      view.disconnect();
      resize.disconnect();
      window.removeEventListener("themechange", refresh);
      document.removeEventListener("visibilitychange", refresh);
      reduce.removeEventListener("change", refresh);
      cancelAnimationFrame(frame);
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
