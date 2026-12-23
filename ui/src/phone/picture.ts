/* A picture opened on a phone: two fingers or a double tap enlarge it, one moves it about; at its own size it goes to the
   next one sideways, and up or down it is put away. */
import { useEffect, useRef } from "preact/hooks";
import { clamp, cssZoom, listen, still } from "../util";
import { onPhone } from "./mode";

const EASE = "cubic-bezier(0.22, 1, 0.36, 1)", MOST = 5, TWICE = 260;

export function usePicture(box: { current: HTMLElement | null }, on: boolean, src: string, act: { close(): void; step(by: 1 | -1): void; many: boolean }) {
  const a = useRef(act);
  a.current = act;
  useEffect(() => {
    const el = box.current;
    if (!el || !on || !onPhone()) return;
    let z = 1, x = 0, y = 0, z0 = 1, x0 = 0, y0 = 0, far = 0, mx = 0, my = 0, how: "" | "maybe" | "x" | "y" | "pan" | "pinch" = "", last = 0, lx = 0, ly = 0, t = 0, vx = 0, vy = 0, tapped = 0, closing = 0;
    const img = () => el.querySelector<HTMLElement>("img");
    const put = (ms = 0) => {
      const i = img();
      if (!i) return;
      i.style.transition = ms && !still() ? `translate ${ms}ms ${EASE}, scale ${ms}ms ${EASE}` : "none";
      i.style.translate = `${x / cssZoom()}px ${y / cssZoom()}px`; i.style.scale = String(z);
      el.style.background = how === "y" || closing ? `rgb(0 0 0 / ${(0.86 * (1 - Math.min(0.8, Math.abs(y) / innerHeight * 1.4))).toFixed(3)})` : "";
    };
    /* an enlarged picture is moved as far as its own edges */
    const keep = () => {
      const i = img();
      if (!i) return;
      const w = Math.max(0, (i.offsetWidth * cssZoom() * z - innerWidth) / 2), h = Math.max(0, (i.offsetHeight * cssZoom() * z - innerHeight) / 2);
      x = clamp(x, -w, w); y = clamp(y, -h, h);
    };
    const about = (to: number, cx: number, cy: number) => { // the point under the fingers stays under them
      const k = to / z, ox = cx - innerWidth / 2, oy = cy - innerHeight / 2;
      x = ox - (ox - x) * k; y = oy - (oy - y) * k; z = to;
    };
    const gap = (e: TouchEvent) => Math.hypot(e.touches[0].clientX - e.touches[1].clientX, e.touches[0].clientY - e.touches[1].clientY);
    const start = (e: TouchEvent) => {
      if ((e.target as Element).closest("a, button")) { how = ""; return; }
      if (e.touches.length === 2) { how = "pinch"; far = gap(e); z0 = z; clearTimeout(tapped); return; }
      if (e.touches.length !== 1 || closing) return;
      how = "maybe"; mx = lx = e.touches[0].clientX; my = ly = e.touches[0].clientY; x0 = x; y0 = y; t = e.timeStamp; vx = vy = 0;
    };
    const over = (e: TouchEvent) => {
      if (!how) return;
      if (e.cancelable) e.preventDefault();
      if (how === "pinch") {
        if (e.touches.length < 2) return;
        about(clamp(z0 * gap(e) / Math.max(1, far), 0.8, MOST), (e.touches[0].clientX + e.touches[1].clientX) / 2, (e.touches[0].clientY + e.touches[1].clientY) / 2);
        put(); return;
      }
      const f = e.touches[0], dx = f.clientX - mx, dy = f.clientY - my, dt = Math.max(1, e.timeStamp - t);
      vx = (f.clientX - lx) / dt; vy = (f.clientY - ly) / dt; lx = f.clientX; ly = f.clientY; t = e.timeStamp;
      if (how === "maybe") { if (Math.hypot(dx, dy) < 8) return; how = z > 1.02 ? "pan" : Math.abs(dx) > Math.abs(dy) ? "x" : "y"; }
      if (how === "x") x = a.current.many ? dx : dx * 0.15; else if (how === "y") y = dy; else { x = x0 + dx; y = y0 + dy; }
      put();
    };
    const end = (e: TouchEvent) => {
      if (!how) return;
      if (e.type === "touchcancel") { how = ""; if (z < 1.05) { z = 1; x = y = 0; } else keep(); put(220); return; }
      if (e.cancelable) e.preventDefault(); // the tap that closes it is its own, below
      if (how === "pinch") {
        if (e.touches.length) return;
        if (z < 1.05) { z = 1; x = y = 0; } else keep();
        put(220);
      } else if (how === "pan") { keep(); put(220); }
      else if (how === "y") {
        if (Math.abs(y) > 110 || (Math.abs(vy) > 0.35 && vy * y > 0)) { closing = 1; y = Math.sign(y) * innerHeight; put(220); setTimeout(() => a.current.close(), still() ? 0 : 130); }
        else { y = 0; put(220); }
      } else if (how === "x") {
        const go = a.current.many && (Math.abs(x) > innerWidth * 0.28 || (Math.abs(vx) > 0.35 && vx * x > 0)), way = x < 0 ? 1 : -1;
        if (go) { x = -way * innerWidth; put(170); setTimeout(() => { a.current.step(way as 1 | -1); }, still() ? 0 : 150); } else { x = 0; put(220); }
      } else if (e.type === "touchend") {
        if (e.timeStamp - last < TWICE) {
          clearTimeout(tapped); last = 0;
          if (z > 1.05) { z = 1; x = y = 0; } else { about(2.5, mx, my); keep(); }
          how = ""; put(240);
        } else { last = e.timeStamp; tapped = window.setTimeout(() => { if (z < 1.05) a.current.close(); }, TWICE); }
      }
      how = "";
    };
    /* a new one comes in from the side the last one left to */
    const i = img(), from = i?.style.translate ? parseFloat(i.style.translate) : 0;
    if (i) {
      put();
      if (from && !still()) i.animate([{ translate: -Math.sign(from) * 70 + "px 0", opacity: 0 }, { translate: "0 0", opacity: 1 }], { duration: 220, easing: EASE });
    }
    const offs = [listen(el, "touchstart", start, { passive: true }), listen(el, "touchmove", over, { passive: false }), listen(el, "touchend", end, { passive: false }), listen(el, "touchcancel", end, { passive: false })];
    return () => { clearTimeout(tapped); offs.forEach((off) => off()); };
  }, [on, src]);
  /* put away: as it was, once it is out of sight */
  useEffect(() => {
    if (on) return;
    const el = box.current, clear = setTimeout(() => { if (el) el.style.background = ""; const i = el?.querySelector<HTMLElement>("img"); if (i) i.style.translate = i.style.scale = i.style.transition = ""; }, 240);
    return () => clearTimeout(clear);
  }, [on]);
}
