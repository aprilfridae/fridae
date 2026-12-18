import { useRef } from "preact/hooks";
import { useStore } from "../store";
import { cssZoom } from "../util";
import { BASE, MAX, MIN, previewSideW, setSideW, sideW } from "./width";

export function Grip({ id }: { id?: string } = {}) {
  const w = useStore((s) => s.sideW), ref = useRef<HTMLDivElement>(null);
  const down = (ev: PointerEvent) => {
    const grip = ref.current!;
    if (ev.button !== 0) return;
    ev.preventDefault();
    const z = cssZoom(), cap = innerWidth * (innerWidth <= 980 ? 0.4 : 0.5) / z;
    const x0 = ev.clientX, w0 = Math.min(sideW(), cap);
    let moved = false, raf = 0, pending: number | null = null;
    grip.classList.add("drag");
    document.body.classList.add("side-drag");
    try { grip.setPointerCapture(ev.pointerId); } catch {}
    const move = (e: PointerEvent) => {
      if (!moved && Math.abs(e.clientX - x0) < 3) return;
      moved = true;
      pending = Math.min(cap, w0 + (e.clientX - x0) / z);
      if (!raf) raf = requestAnimationFrame(() => {
        raf = 0;
        if (pending !== null) {
          previewSideW(pending);
          grip.setAttribute("aria-valuenow", String(sideW()));
        }
      });
    };
    const end = () => {
      if (raf) cancelAnimationFrame(raf);
      grip.removeEventListener("pointermove", move);
      grip.removeEventListener("pointerup", end);
      grip.removeEventListener("pointercancel", end);
      grip.classList.remove("drag");
      document.body.classList.remove("side-drag");
      setSideW(pending ?? sideW(), true, false, moved);
    };
    grip.addEventListener("pointermove", move);
    grip.addEventListener("pointerup", end);
    grip.addEventListener("pointercancel", end);
  };
  const key = (ev: KeyboardEvent) => {
    const now = sideW();
    const to = ev.key === "ArrowLeft" ? now - 16 : ev.key === "ArrowRight" ? now + 16 : ev.key === "Home" ? MIN : ev.key === "End" ? MAX : ev.key === "Enter" ? BASE : null;
    if (to === null) return;
    ev.preventDefault();
    ev.stopPropagation();
    setSideW(to, true, ev.key === "Home" || ev.key === "End" || ev.key === "Enter");
  };
  return (
    <div
      class="side-grip" id={id} ref={ref} role="separator" aria-orientation="vertical"
      aria-label="Sidebar width" aria-valuemin={MIN} aria-valuemax={MAX} aria-valuenow={w} tabIndex={0}
      title="Drag to resize. Double-click to reset."
      onPointerDown={down} onDblClick={() => setSideW(BASE, true, true)} onKeyDown={key}
    />
  );
}
