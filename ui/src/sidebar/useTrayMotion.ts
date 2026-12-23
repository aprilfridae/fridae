import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { clamp, listen, still } from "../util";

const RATE_OPEN = 20, RATE_CLOSE = 24, RATE_OP = 26;

/** The chat toolbar and Shorts header expand in place. Retain the outgoing view until
 * the height reaches zero, and retarget a running animation on resize or reversal. */
export function useTrayMotion(tray: string, maxHeight: (inner: HTMLElement) => number, feel: "standard" | "weighted" = "standard") {
  const [renderedTray, setRenderedTray] = useState("closed");
  const trayWrapRef = useRef<HTMLDivElement>(null);
  const trayInnerRef = useRef<HTMLDivElement>(null);
  const animRef = useRef({ h: 0, velocity: 0, op: 0, raf: 0, targetH: 0, targetOp: 0 });
  const trayRef = useRef(tray);
  trayRef.current = tray;

  // Sync renderedTray immediately on open/switch; closing waits for spring settle
  if (tray !== "closed" && renderedTray !== tray) {
    setRenderedTray(tray);
  }

  // Smooth monotonic ease-out (zero overshoot by construction)
  const animateTo = (targetH: number, targetOp: number) => {
    const st = animRef.current;
    const wrap = trayWrapRef.current;
    st.targetH = targetH;
    st.targetOp = targetOp;
    if (!wrap) return;
    if (still()) {
      cancelAnimationFrame(st.raf);
      st.raf = 0;
      st.h = targetH; st.op = targetOp; st.velocity = 0;
      wrap.style.height = targetH > 0 ? targetH + "px" : "0px";
      wrap.style.opacity = String(targetOp);
      if (targetH === 0 && trayRef.current === "closed") setRenderedTray("closed");
      return;
    }
    if (st.raf) return;
    let last = performance.now();
    const step = (now: number) => {
      st.raf = 0;
      const el = trayWrapRef.current;
      if (!el) return;
      const dt = clamp((now - last) / 1000, 0.001, 0.05);
      last = now;
      const rateH = st.targetH === 0 ? RATE_CLOSE : RATE_OPEN;
      if (feel === "weighted") {
        // A critically damped spring accelerates from rest and settles without bouncing.
        const w = st.targetH === 0 ? 32 : 26;
        const delta = st.h - st.targetH, decay = Math.exp(-w * dt);
        if (delta * st.velocity > 0) st.velocity = 0;
        const drift = st.velocity + w * delta;
        st.h = st.targetH + (delta + drift * dt) * decay;
        st.velocity = (st.velocity - w * drift * dt) * decay;
      } else {
        st.h += (st.targetH - st.h) * (1 - Math.exp(-rateH * dt));
      }
      st.op += (st.targetOp - st.op) * (1 - Math.exp(-(feel === "weighted" ? 18 : RATE_OP) * dt));
      const done = Math.abs(st.targetH - st.h) < 0.45 && Math.abs(st.targetOp - st.op) < 0.015;
      if (done) {
        st.h = st.targetH; st.op = st.targetOp; st.velocity = 0;
        el.style.height = st.targetH > 0 ? st.targetH + "px" : "0px";
        el.style.opacity = String(st.targetOp);
        if (st.targetH === 0 && trayRef.current === "closed") setRenderedTray("closed");
        return;
      }
      el.style.height = Math.max(0, st.h).toFixed(2) + "px";
      el.style.opacity = clamp(st.op).toFixed(3);
      st.raf = requestAnimationFrame(step);
    };
    st.raf = requestAnimationFrame(step);
  };

  const measureAndSpring = () => {
    const inner = trayInnerRef.current;
    if (trayRef.current === "closed") {
      animateTo(0, 0);
      return;
    }
    if (!inner) return;
    const maxH = maxHeight(inner);
    const h = Math.min(maxH, Math.ceil(inner.scrollHeight));
    animateTo(h, 1);
  };

  const measureRef = useRef(measureAndSpring);
  measureRef.current = measureAndSpring;

  useLayoutEffect(() => {
    measureRef.current();
  }, [tray, renderedTray]);

  useEffect(() => {
    const inner = trayInnerRef.current;
    if (!inner || renderedTray === "closed") return;
    const ro = new ResizeObserver(() => measureRef.current());
    ro.observe(inner);
    const again = () => measureRef.current(), offs = [listen(window, "resize", again, { passive: true }), listen(window.visualViewport, "resize", again)];
    return () => { ro.disconnect(); offs.forEach((off) => off()); };
  }, [renderedTray]);

  useEffect(() => () => { cancelAnimationFrame(animRef.current.raf); }, []);

  /** A finger that pulls the tray shut (phone/touch.ts) sets how much of it still shows; `settle` takes it on from there. */
  const pull = {
    by(px: number) {
      const st = animRef.current;
      cancelAnimationFrame(st.raf);
      st.raf = 0; st.velocity = 0; st.h = Math.max(0, st.targetH - px);
      if (trayWrapRef.current) trayWrapRef.current.style.height = st.h + "px";
    },
    settle: () => measureRef.current(),
  };

  return { renderedTray, trayWrapRef, trayInnerRef, trayRef, pull };
}
