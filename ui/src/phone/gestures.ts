/* The page's own gestures on a phone, beside those of a row (useRowTouch) and of what lies over the page (usePull):
   down from a top bar pulls out its menu, sideways on a screen goes back to what is under it, along tabs their highlight
   comes with the finger, sideways on what tabs show turns to the next one, and a swarm's board comes in from the right.
   One finger does one of them: what it is on offers what it could be, and the way it first moves picks one. */
import { useEffect } from "preact/hooks";
import { boardPull } from "../app/board";
import { ChangesSheet, changesClose, changesToggle, sheet } from "../changes/state";
import { closePops } from "../chat/compose";
import { toggleStrip } from "../chat/Head";
import { ProjectStrip, closeProject, stripOpen } from "../project/strip";
import { closeSidebarTray, openSidebarTray } from "../sidebar/scope";
import { clamp, cssZoom, listen, still } from "../util";
import { hand } from "./touch";
import { showsChat } from "./nav";

export type Slide = { /** whether a screen can be pushed off what is under it */ ready(): boolean; by(px: number): void; done(go: boolean): void };
type Grab = { x: boolean; /** 1: right or down, -1: left or up, 0: either */ way: number; start?(): void; by(d: number, e: Touch): void; /** `cut`: the phone took the touch away, or a second finger came: everything goes back */ done(d: number, speed: number, e: Touch, cut: boolean): void };

const one = (q: string) => document.querySelector<HTMLElement>(q);
const EASE = "cubic-bezier(0.22, 1, 0.36, 1)", EDGE = 24, SLOP = 8, HOLD = 420;

/* Words are being selected: a finger that moves sideways then is on their handles. */
const words = () => getSelection()?.isCollapsed === false;
/* Something under the finger scrolls sideways that way: a line of code, a row of chips. */
function scrollsX(from: Element | null, way: number) {
  for (let n = from; n; n = n.parentElement) {
    if (n.scrollWidth <= n.clientWidth + 1 || !/auto|scroll/.test(getComputedStyle(n).overflowX)) continue;
    if (way > 0 ? n.scrollLeft > 0 : n.scrollLeft + n.clientWidth < n.scrollWidth - 1) return true;
  }
  return false;
}

/* --- down from a top bar --- */
const chatBar = { project: () => toggleStrip(), chat: () => toggleStrip("chat"), changes: () => { closePops(); changesToggle(); } };
function barMenu(at: Element, y: number): { open(): void; shut(): void } | null {
  if (at.closest(".ph-drop, .hf-drawer, dialog")) return null;
  if (one(".ph-sky.ph-front")) return y < one(".ph-sky")!.getBoundingClientRect().bottom ? { open: () => openSidebarTray("projects"), shut: closeSidebarTray } : null;
  if (!showsChat() || !at.closest(".stage > .top")) return null;
  const which = at.closest("#b-proj") && one("#b-chat-settings") ? "project" : at.closest("#chat-changes") ? "changes" : "chat";
  return { open: () => { if (!stripOpen.get() && !sheet.get().open) chatBar[which](); }, shut: () => { closeProject(); changesClose(); } };
}
function pullOut(menu: { open(): void; shut(): void }): Grab {
  const y = (e: Touch) => e.clientY / cssZoom();
  let first = true;
  return {
    x: false, way: 1,
    by(_d, e) {
      hand.y = y(e);
      if (first) { first = false; hand.held = true; hand.by = hand.done = null; menu.open(); } else hand.by?.(hand.y);
    },
    done(_d, speed, e, cut) {
      const stay = !cut && (speed > 0.25 || (speed > -0.2 && y(e) > innerHeight / cssZoom() * 0.3)), let_go = hand.done;
      hand.held = false; hand.by = hand.done = null;
      if (let_go) let_go(stay, speed / cssZoom()); else if (!stay) menu.shut();
    },
  };
}

/* --- along tabs: the highlight is under the finger, and what it is let go on is picked --- */
const TABS = ".foot-seg, .wg-tabs, .pk-ais, .pk-er-list, .pa-cat-seg", MARK = ":scope > :is(.slide-mark, .wg-tab-hi, .pk-slide)";
const PICK = ":scope > :is(button, [role=tab], [role=radio])", isOn = ":scope > :is(.on, [aria-checked=true], [aria-selected=true])";
function scrub(host: HTMLElement): Grab | null {
  if (host.scrollWidth > host.clientWidth + 1) return null; // that many tabs scroll
  const picks = [...host.querySelectorAll<HTMLButtonElement>(PICK)].filter((b) => b.offsetWidth && !b.disabled && !b.matches(".gone"));
  const on = host.querySelector<HTMLElement>(isOn), mark = host.querySelector<HTMLElement>(MARK);
  if (!on || picks.length < 2 || picks.some((b) => b.offsetTop !== picks[0].offsetTop)) return null; // or they stand in a column
  const was = on.getBoundingClientRect(), least = picks[0].getBoundingClientRect().left - was.left, most = picks[picks.length - 1].getBoundingClientRect().right - was.right;
  const under = (e: Touch) => picks.find((b) => { const r = b.getBoundingClientRect(); return e.clientX < r.right; }) || picks[picks.length - 1];
  return {
    x: true, way: 0,
    by(_d, e) {
      if (mark) { mark.style.transition = "none"; mark.style.translate = clamp(e.clientX - was.left - was.width / 2, least, most) / cssZoom() + "px 0"; }
      const at = under(e);
      picks.forEach((b) => b.classList.toggle("ph-at", b === at && b !== on));
    },
    done(_d, _s, e, cut) {
      const at = cut ? on : under(e);
      picks.forEach((b) => b.classList.remove("ph-at"));
      if (at !== on) at.click();
      if (!mark) return;
      requestAnimationFrame(() => {
        const how = still() ? "" : `transform 240ms ${EASE}, width 240ms ${EASE}, translate 240ms ${EASE}`;
        mark.style.transition = how; mark.style.translate = "";
        setTimeout(() => { mark.style.transition = ""; }, 260);
      });
    },
  };
}

/* --- sideways on what tabs show: the next tab, or the one before --- */
const after = (tabs: Element | null | undefined) => { const out: HTMLElement[] = []; for (let n = tabs?.nextElementSibling; n; n = n.nextElementSibling) if (n instanceof HTMLElement && !n.hidden) out.push(n); return out; };
const all = (q: string) => [...document.querySelectorAll<HTMLElement>(q)];
const PAGES: [string, string, () => HTMLElement[]][] = [
  [".ph-drop .changes-panel", ".ph-drop .changes-panel > .wg-tabs", () => after(one(".ph-drop .changes-panel > .wg-tabs"))],
  [".ph-drop .project-strip.issues", ".ph-drop .project-strip.issues .wg-tabs", () => after(one(".ph-drop .project-strip.issues .wg-tabs"))],
  ["#ud.ph-front", ".ph-tools .wg-tabs", () => all("#us-body > *")],
  [".ph-place #promos", ".ph-tools .wg-tabs", () => all("#promos > *")],
  [".ph-place .ov-about-wrap", ".ph-tools .wg-tabs", () => all(".ov-about-wrap > *")],
];
function turnPage(at: Element): Grab | null {
  const page = PAGES.find(([q]) => at.closest(q));
  if (!page || at.closest(TABS) || at.closest("dialog, .uc-plot")) return null;
  const host = one(page[1]), picks = host ? [...host.querySelectorAll<HTMLButtonElement>(PICK)].filter((b) => b.offsetWidth && !b.disabled) : [], i = picks.findIndex((b) => b === host!.querySelector(isOn));
  if (i < 0) return null;
  const to = (d: number) => picks[i + (d < 0 ? 1 : -1)], els = page[2]();
  const put = (x: number, ms = 0) => { if (!x) setTimeout(() => els.forEach((el) => { if (!el.style.translate) el.style.transition = ""; }), ms || 30); els.forEach((el) => { el.style.transition = ms ? `translate ${ms}ms ${EASE}, opacity ${ms}ms ease` : "none"; el.style.translate = x ? x + "px 0" : ""; el.style.opacity = x ? String(1 - Math.min(0.5, Math.abs(x) / 260)) : ""; }); };
  return {
    x: true, way: 0,
    by: (d) => put(d * (to(d) ? 0.5 : 0.14) / cssZoom()),
    done(d, speed) {
      const next = to(d), go = next && (Math.abs(d) > 90 || (Math.abs(d) > 24 && speed * d > 0 && Math.abs(speed) > 0.3));
      if (!go) { put(0, still() ? 0 : 240); return; }
      put(0);
      next.click();
      if (!still()) requestAnimationFrame(() => page[2]().forEach((el) => el.animate([{ transform: `translateX(${d < 0 ? 56 : -56}px)`, opacity: 0 }, { transform: "none", opacity: 1 }], { duration: 260, easing: EASE })));
    },
  };
}

/* --- sideways on an open short: the next one --- */
function nextShort(d: HTMLElement): Grab {
  const el = d.querySelector<HTMLElement>(".sh-stage")!;
  return {
    x: true, way: 0,
    by: (px) => { el.style.transition = "none"; el.style.translate = px * 0.4 / cssZoom() + "px 0"; },
    done(px, speed) {
      el.style.transition = still() ? "" : `translate 240ms ${EASE}`; el.style.translate = "";
      if (Math.abs(px) > 90 || (Math.abs(px) > 24 && speed * px > 0 && Math.abs(speed) > 0.3)) d.querySelector<HTMLElement>(px < 0 ? ".sh-next" : ".sh-prev")?.click();
    },
  };
}

export function useGestures(on: boolean, slide: Slide) {
  useEffect(() => {
    if (!on) return;
    /* Safari only lets a touch be held back if the page listened for that before it began */
    const early = listen(window, "touchmove", () => {}, { passive: false });
    /* what a pull opens is there when the finger is */
    const soon = setTimeout(() => { ProjectStrip.first(() => {}); ChangesSheet.first(() => {}); }, 2500);
    let off = () => {};
    const start = (e: TouchEvent) => {
      off();
      const at = e.target as HTMLElement, t0 = e.touches[0];
      if (e.touches.length !== 1 || !(at instanceof Element) || at.closest("#light, .dlg-wrap, input[type=range], video[controls], :is(input, textarea, [contenteditable]):focus")) return;
      const could: Grab[] = [], short = at.closest(".ph-drop, [role=slider]") ? null : at.closest<HTMLElement>(".sh-focus:not(.details)"), bar = barMenu(at, t0.clientY), tabs = at.closest<HTMLElement>(TABS), dropped = !!at.closest(".ph-drop");
      if (bar) could.push(pullOut(bar));
      const along = tabs && scrub(tabs), page = short ? null : turnPage(at);
      if (short?.querySelector(".sh-next")) could.push(nextShort(short));
      if (along) could.push(along);
      if (page) could.push(page);
      if (!dropped && !tabs && !at.closest("dialog, [role=slider], .uc-plot")) {
        if (showsChat() && boardPull.ready()) could.push({ x: true, way: boardPull.open() ? 1 : -1, by: (d) => boardPull.by(d / cssZoom()), done: (d, s) => boardPull.done(d, s) });
        if (t0.clientX > EDGE && slide.ready() && !(boardPull.ready() && boardPull.open())) could.push({ x: true, way: 1, by: (d) => slide.by(Math.max(0, d) / cssZoom()), done: (d, s) => slide.done(s > 0.3 || (s > -0.2 && d > innerWidth * 0.36)) });
      }
      /* the keyboard goes down with the finger, from the message box or the chat over it */
      if (document.documentElement.classList.contains("ph-keys") && at.closest(".stage") && !dropped) could.push({ x: false, way: 0, by: (d) => { if (d > 26) (document.activeElement as HTMLElement | null)?.blur(); }, done: () => {} });
      const row = at.closest<HTMLElement>(".pm-row-wrap");
      if (!could.length && !row) return;

      let grab: Grab | null = null, soft = false, last = t0, t = e.timeStamp, speed = 0, eat = false;
      const timer = row ? window.setTimeout(() => { eat = true; could.length = 0; navigator.vibrate?.(8); row.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true })); }, HOLD) : 0;
      const move = (ev: TouchEvent) => {
        const f = ev.touches[0], dx = f.clientX - t0.clientX, dy = f.clientY - t0.clientY;
        if (!grab) {
          if (ev.defaultPrevented) { off(); return; } // what lies over the page took it
          if (Math.max(Math.abs(dx), Math.abs(dy)) < SLOP) return;
          clearTimeout(timer);
          const x = Math.abs(dx) > Math.abs(dy) * 1.4, y = !x && Math.abs(dy) > Math.abs(dx) * 1.2, d = x ? dx : dy;
          grab = x || y ? could.find((g) => g.x === x && (!g.way || g.way * d > 0) && (!g.x || !scrollsX(at, d)) && (!words() || !!at.closest(".ph-drop") || g === along)) || null : null;
          if (!grab) { off(); return; }
          soft = !grab.x && !grab.way; // the chat goes on scrolling
          grab.start?.();
        }
        if (!soft && ev.cancelable) ev.preventDefault();
        const now = grab.x ? f.clientX - last.clientX : f.clientY - last.clientY;
        speed = speed * 0.3 + 0.7 * now / Math.max(1, ev.timeStamp - t); last = f; t = ev.timeStamp;
        grab.by(grab.x ? dx : dy, f);
      };
      const end = (ev: TouchEvent) => {
        const g = grab;
        grab = null; off();
        if ((eat || (g && !soft)) && ev.cancelable) ev.preventDefault(); // no press on what is under it
        if (!g) return;
        const cut = ev.type !== "touchend", d = g.x ? last.clientX - t0.clientX : last.clientY - t0.clientY;
        g.done(cut ? 0 : d, cut || ev.timeStamp - t > 90 ? 0 : speed, last, cut);
      };
      /* on what it touches, not the page: that can leave the page before the finger does */
      const offs = [listen(at, "touchmove", move, { passive: false }), listen(at, "touchend", end, { passive: false }), listen(at, "touchcancel", end)];
      off = () => { clearTimeout(timer); offs.forEach((f) => f()); off = () => {}; const g = grab; grab = null; g?.done(0, 0, last, true); };
    };
    const stop = listen(document, "touchstart", start, { passive: true });
    return () => { stop(); early(); clearTimeout(soon); off(); };
  }, [on]);
}
