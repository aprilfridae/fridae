/* What a finger can do besides pressing: hold or swipe a chat in the list, and pull down what grew up out of the foot. */
import { useEffect, useRef } from "preact/hooks";
import { cssZoom, listen, still } from "../util";
import { settleChats } from "../sidebar/org";
import { openRowMenu } from "../sidebar/ProjectMenu";
import { onPhone } from "./mode";

const OPEN = 92, HOLD = 420, EASE = "cubic-bezier(0.22, 1, 0.36, 1)";

type Finger = { /** how far it has pulled, px */ by: (px: number) => void; /** it let go: fold, or go back up */ done: (fold: boolean) => void };

/** While `on`, a tray or a menu goes back down with the finger: pulled a third of the way, or flicked, it folds. A list
 *  in it scrolls to its top first. */
export function usePullDown(box: { current: HTMLElement | null }, on: boolean, finger: Finger) {
  const f = useRef(finger);
  f.current = finger;
  useEffect(() => {
    const el = box.current;
    if (!el || !on || !onPhone()) return;
    let state: "" | "maybe" | "pull" = "", x0 = 0, y0 = 0, at = 0, tall = 0, y = 0, t = 0, speed = 0;
    const start = (e: TouchEvent) => {
      state = "";
      if (e.touches.length !== 1) return;
      for (let n = e.target as Element | null; n && n !== el.parentElement; n = n.parentElement) if (n.scrollTop > 0 || n.matches("input")) return;
      state = "maybe"; x0 = e.touches[0].clientX; y0 = y = e.touches[0].clientY; t = e.timeStamp; at = speed = 0; tall = el.offsetHeight;
    };
    const over = (e: TouchEvent) => {
      if (!state) return;
      const now = e.touches[0].clientY, dx = Math.abs(e.touches[0].clientX - x0), dy = now - y0;
      if (state === "maybe" && (dx > 8 || Math.abs(dy) > 8)) state = dy > dx * 1.3 ? "pull" : "";
      if (state !== "pull") return;
      if (e.cancelable) e.preventDefault();
      speed = (now - y) / Math.max(1, e.timeStamp - t); y = now; t = e.timeStamp;
      f.current.by(at = Math.max(0, dy - 8) / cssZoom());
    };
    const end = (e: TouchEvent) => {
      if (state === "pull") {
        if (e.cancelable) e.preventDefault(); /* what is under the finger is not pressed */
        f.current.done(e.type === "touchend" && speed > -0.2 && (at > Math.min(tall / 3, 140) || (at > 20 && speed > 0.35)));
      }
      state = "";
    };
    const offs = [
      listen(el, "touchstart", start, { passive: true }), listen(el, "touchmove", over, { passive: false }),
      listen(el, "touchend", end, { passive: false }), listen(el, "touchcancel", end),
    ];
    return () => offs.forEach((off) => off());
  }, [on]);
}

/* On a row of the chat list a hold brings up its menu, a swipe to the left uncovers Settle, and a long swipe settles it at
   once (it can be undone). A tap stays the row's own press. */
export function useRowTouch(list: { current: HTMLElement | null }) {
  useEffect(() => {
    const el = list.current;
    if (!el || !onPhone()) return;
    let row: HTMLElement | null = null, open: HTMLElement | null = null, x0 = 0, y0 = 0, from = 0, at = 0, timer = 0;
    let state: "" | "maybe" | "slide" | "held" | "no" = "", eat = false;

    const put = (r: HTMLElement, x: number, ms = 0) => {
      at = x;
      const wrap = r.parentElement!, how = ms && !still() ? `transform ${ms}ms ${EASE}` : "none";
      r.style.transition = how; r.style.transform = x ? `translateX(${x}px)` : "";
      wrap.style.setProperty("--pull", -x + "px");
      wrap.classList.toggle("pulled", x < 0);
      wrap.classList.toggle("easing-back", !!ms);
      open = x < 0 ? r : open === r ? null : open;
    };
    const go = (r: HTMLElement) => {
      const id = r.dataset.k!.slice(2), wrap = r.parentElement!, h = wrap.offsetHeight;
      open = null;
      if (still()) { settleChats([id]); put(r, 0); return; }
      wrap.classList.add("easing-back");
      wrap.style.setProperty("--pull", wrap.offsetWidth + "px");
      r.style.transition = `transform 200ms ${EASE}`; r.style.transform = `translateX(${-wrap.offsetWidth - 20}px)`;
      const a = wrap.animate([{ height: h + "px", marginBottom: "0px", opacity: 1 }, { height: "0px", marginBottom: "-4px", opacity: 0 }], { duration: 220, delay: 90, easing: EASE, fill: "both" });
      a.onfinish = () => { settleChats([id]); put(r, 0); requestAnimationFrame(() => a.cancel()); };
    };

    const start = (e: TouchEvent) => {
      const t = e.target as Element, hit = t.closest<HTMLElement>(".s-row, .t3-pull");
      eat = false;
      if (open && open.parentElement !== hit?.parentElement) { put(open, 0, 220); eat = true; }
      if (e.touches.length !== 1 || !hit || hit.classList.contains("t3-pull")) { row = null; state = ""; return; }
      row = hit; x0 = e.touches[0].clientX; y0 = e.touches[0].clientY; from = open === row ? at : 0; state = eat ? "no" : "maybe";
      clearTimeout(timer);
      if (state === "maybe") timer = window.setTimeout(() => {
        if (state !== "maybe" || !row) return;
        state = "held"; eat = true;
        navigator.vibrate?.(8);
        openRowMenu(row.dataset.k || "", row);
      }, HOLD);
    };
    const over = (e: TouchEvent) => {
      if (!row) return;
      const dx = e.touches[0].clientX - x0, dy = e.touches[0].clientY - y0;
      if (state === "maybe" && (Math.abs(dx) > 9 || Math.abs(dy) > 9)) {
        clearTimeout(timer);
        state = row.classList.contains("can-act") && Math.abs(dx) > Math.abs(dy) * 1.3 && (dx < 0 || from < 0) ? "slide" : "no";
      }
      if (state !== "slide") return;
      if (e.cancelable) e.preventDefault();
      eat = true;
      put(row, Math.min(0, from + dx / cssZoom()));
      row.parentElement!.classList.toggle("far", -at > row.offsetWidth * 0.55);
    };
    const end = (e: TouchEvent) => {
      clearTimeout(timer);
      if (state === "held" && e.cancelable) e.preventDefault(); /* no press on what came up under the finger */
      if (state === "slide" && row) {
        const far = row.parentElement!.classList.contains("far");
        row.parentElement!.classList.remove("far");
        if (far) go(row); else put(row, at < -OPEN / 2 ? -OPEN : 0, 240);
      }
      state = ""; row = null;
    };
    /* the press a swipe, a hold, or putting an open row back would otherwise end in */
    const press = (e: MouseEvent) => {
      const act = (e.target as Element).closest<HTMLElement>(".t3-pull");
      if (act) { e.stopPropagation(); go(act.parentElement!.querySelector<HTMLElement>(".s-row")!); return; }
      if (eat || open) { e.preventDefault(); e.stopPropagation(); if (open) put(open, 0, 220); eat = false; }
    };
    const offs = [
      listen(el, "touchstart", start, { passive: true }), listen(el, "touchmove", over, { passive: false }),
      listen(el, "touchend", end, { passive: false }), listen(el, "touchcancel", end), listen(el, "click", press, true),
    ];
    return () => { clearTimeout(timer); offs.forEach((off) => off()); };
  }, []);
}
