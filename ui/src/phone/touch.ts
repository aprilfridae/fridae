/* What a finger can do besides pressing: hold or swipe a chat in the list, and pull away what lies over the screen. */
import { useEffect, useRef } from "preact/hooks";
import { cssZoom, listen, still } from "../util";
import { settleChats } from "../sidebar/org";
import { openRowMenu } from "../sidebar/ProjectMenu";
import { onPhone } from "./mode";

const OPEN = 92, HOLD = 420, SLOP = 5, EASE = "cubic-bezier(0.22, 1, 0.36, 1)";

type Finger = { /** how far it has pulled, px */ by: (px: number) => void; /** it let go: fold, or go back. `speed` in px/ms, down is more than 0 */ done: (fold: boolean, speed: number) => void };

/** A drop-down that is being pulled out of a top bar: the bar sets where the finger is, the drop-down that opens takes it
 *  from there (Drop.tsx). */
export const hand = { held: false, y: 0, by: null as null | ((y: number) => void), done: null as null | ((stay: boolean, speed: number) => void) };

/* Whether what is under the finger has more to scroll that way: that comes first. `long`: it scrolls at all. */
function scrolls(from: Element | null, top: Element, up: boolean) {
  let long = false;
  for (let n = from; n; n = n === top ? null : n.parentElement) {
    if (n.scrollHeight <= n.clientHeight + 1 || !/auto|scroll/.test(getComputedStyle(n).overflowY)) continue;
    if (up ? n.scrollTop + n.clientHeight < n.scrollHeight - 1.5 : n.scrollTop > 0) return { more: true, long: true };
    long = true;
  }
  return { more: false, long };
}

/** While `on`, what `box` is goes away with the finger: a tray or a menu down, or `up` for what hangs from the top. Pulled
 *  a part of the way, or flicked, it folds. At the end of a long list only a real pull counts, not one flick too many. */
export function usePull(box: { current: HTMLElement | null }, on: boolean, finger: Finger, up = false) {
  const f = useRef(finger);
  f.current = finger;
  useEffect(() => {
    const el = box.current;
    if (!el || !on || !onPhone()) return;
    let state: "" | "maybe" | "pull" = "", x0 = 0, y0 = 0, at = 0, tall = 0, y = 0, t = 0, speed = 0, long = false;
    const way = up ? -1 : 1;
    let let_go = () => {};
    const start = (e: TouchEvent) => {
      const to = e.target as Element, near = to.closest(".ph-drop");
      let_go(); // a second finger: it goes back to where it was
      if (e.touches.length !== 1 || (near && near !== el && !near.contains(el)) || to.closest("input[type=range], textarea, [role=slider], video[controls]") || (to === document.activeElement && to.matches("input"))) return;
      const s = scrolls(to, el, up);
      if (s.more) return;
      long = s.long; state = "maybe"; x0 = e.touches[0].clientX; y0 = y = e.touches[0].clientY; t = e.timeStamp; at = speed = 0; tall = el.offsetHeight;
      /* on what it touches: that can leave the page before the finger does, and then `el` hears no more of it */
      const offs = [listen(to, "touchmove", over, { passive: false }), listen(to, "touchend", end, { passive: false }), listen(to, "touchcancel", end)];
      let_go = () => { offs.forEach((off) => off()); let_go = () => {}; if (state === "pull") f.current.done(false, 0); state = ""; };
    };
    const over = (e: TouchEvent) => {
      if (!state || e.defaultPrevented) return;
      const now = e.touches[0].clientY, dx = Math.abs(e.touches[0].clientX - x0), dy = (now - y0) * way;
      if (state === "maybe" && (dx > SLOP || Math.abs(dy) > SLOP)) state = dy > dx * 1.2 ? "pull" : "";
      if (state !== "pull") return;
      if (e.cancelable) e.preventDefault();
      speed = speed * 0.3 + 0.7 * (now - y) / Math.max(1, e.timeStamp - t); y = now; t = e.timeStamp;
      f.current.by(at = Math.max(0, dy - SLOP) / cssZoom());
    };
    const end = (e: TouchEvent) => {
      if (state === "pull") {
        if (at > 3 && e.cancelable) e.preventDefault(); /* what is under the finger is not pressed */
        const v = e.timeStamp - t > 90 ? 0 : speed, fast = v * way;
        f.current.done(e.type === "touchend" && fast > -0.2 && (at > Math.min(tall / 3, 140) || (!long && at > 16 && fast > 0.3)), v / cssZoom());
      }
      state = "";
      let_go();
    };
    const off = listen(el, "touchstart", start, { passive: true });
    return () => { off(); state = ""; let_go(); };
  }, [on]);
}

/** What lies over the page and is flicked away: it comes along with the finger, down or `up`, and is gone or goes back. */
export function useFlick(box: { current: HTMLElement | null }, on: boolean, shut: () => void, up = false) {
  const way = up ? -1 : 1;
  const put = (px: number, ms = 0, gone = false) => {
    const el = box.current;
    if (!el) return;
    el.style.transition = ms ? `translate ${ms}ms ${EASE}, opacity ${ms}ms ease` : "none";
    el.style.translate = px ? `0 ${way * px}px` : ""; el.style.opacity = gone ? "0" : "";
    if (!px || (ms && !gone)) setTimeout(() => { if (!el.style.translate) el.style.transition = ""; }, ms || 30);
  };
  usePull(box, on, {
    by: (px) => put(px),
    done(fold) {
      if (!fold) { put(0, still() ? 0 : 240); return; }
      const over = () => { shut(); setTimeout(() => put(0, 0), 260); };
      if (still()) { over(); return; }
      put(box.current!.offsetHeight + 40, 200, true);
      setTimeout(over, 170);
    },
  }, up);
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
      setTimeout(() => { if (!state) eat = false; }, 350); // the press this was meant for has come by then, or never does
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
