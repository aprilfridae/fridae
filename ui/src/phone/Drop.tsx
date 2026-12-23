/* A phone's drop-down. Every menu that a button opens comes down from the top edge and covers the screen, and hangs its
   pull tab (the one the desktop's drawers have) over the foot of it. The whole of it moves with the finger: the tab, or
   the menu itself once there is no more of it to scroll, flicks it back up; and pulled down out of a top bar
   (gestures.ts) it starts in the hand. It lies in the browser's top layer, so where it is written decides nothing about
   what it covers, and the styles of the menu in it stay as they are. */
import type { ComponentChildren } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { drawerPaths } from "../chat/tab";
import { setClipPath } from "../chat/PullBar";
import { Skyline } from "../project/Skyline";
import { clamp, halt, still } from "../util";
import { stroke } from "../ui/icons";
import { hand, usePull } from "./touch";

const TAB_W = 92, TAB_H = 24, OPEN = 23, CLOSE = 27; // the last two: how quickly it settles, 1/s
const UP = stroke(13, 9, 1.4, "M2 5.5l2.5-2.5L7 5.5");

/** What a menu is, over what it offers: the starry heading of the chat's and the project's settings. */
export const DropHead = ({ mark, title, sub }: { mark: ComponentChildren; title: ComponentChildren; sub?: ComponentChildren }) => (
  <Skyline>
    {mark}
    <div class="sky-title"><h2>{title}</h2>{sub && <div class="sky-sub">{sub}</div>}</div>
  </Skyline>
);
export const DropMark = ({ children }: { children: ComponentChildren }) => <span class="chat-setting-mark">{children}</span>;

/** `kind` names what is in it: when that changes while it is down, the new contents come in in place. */
export function Drop({ open, shut, id, cls, kind = "", children }: { open: boolean; shut: () => void; id?: string; cls?: string; kind?: string; children: ComponentChildren }) {
  const root = useRef<HTMLDivElement>(null), panel = useRef<HTMLDivElement>(null), dim = useRef<HTMLDivElement>(null), inner = useRef<HTMLDivElement>(null);
  const glass = useRef<HTMLDivElement>(null), edge = useRef<SVGPathElement>(null);
  const s = useRef({ y: 0, v: 0, raf: 0, tall: 0 }), live = useRef(open), from = useRef<HTMLElement | null>(null), kept = useRef<{ kind: string; node: ComponentChildren }>({ kind, node: children });
  const [shown, setShown] = useState(open);
  live.current = open;
  if (open) kept.current = { kind, node: children };
  if (open && !shown) setShown(true);

  const put = () => {
    const { y, tall } = s.current;
    /* nothing in it, or under it, takes a press while it moves past: a second tap on what opened it does nothing */
    const pass = y < -40 ? "none" : "";
    if (panel.current) { panel.current.style.transform = y < 0 ? `translate3d(0, ${y.toFixed(2)}px, 0)` : ""; panel.current.style.pointerEvents = pass; }
    /* what is in it stands still, as in the desktop's drawers: the edge with the tab uncovers it, and covers it again */
    if (inner.current) inner.current.style.transform = y < 0 ? `translate3d(0, ${(-y).toFixed(2)}px, 0)` : "";
    if (dim.current) { dim.current.style.opacity = clamp(1 + y / Math.max(1, tall)).toFixed(3); dim.current.style.pointerEvents = pass; }
  };
  const hold = () => { cancelAnimationFrame(s.current.raf); s.current.raf = 0; s.current.v = 0; };
  /* A critically damped spring takes it on from wherever the finger, or the last movement, left it. It never overshoots. */
  const go = () => {
    const S = s.current;
    cancelAnimationFrame(S.raf); S.raf = 0;
    const over = () => {
      S.v = 0; put();
      if (live.current) return;
      const el = root.current, at = document.activeElement;
      if (from.current?.isConnected && (!at || at === document.body || el?.contains(at))) from.current.focus({ preventScroll: true });
      S.tall = 0; el?.hidePopover?.(); setShown(false);
    };
    if (still()) { S.y = live.current ? 0 : -S.tall; over(); return; }
    let last = performance.now();
    const step = (now: number) => {
      const to = live.current ? 0 : -S.tall, w = live.current ? OPEN : CLOSE, dt = clamp((now - last) / 1000, 0.001, 0.1);
      last = now;
      const off = S.y - to, drift = S.v + w * off, decay = Math.exp(-w * dt);
      S.y = Math.min(0, to + (off + drift * dt) * decay); S.v = (S.v - w * drift * dt) * decay;
      if (S.y < -S.tall || Math.abs(S.y - to) < 0.8) { S.y = to; S.raf = 0; over(); return; }
      put();
      S.raf = requestAnimationFrame(step);
    };
    S.raf = requestAnimationFrame(step);
  };
  const by = (px: number) => { hold(); s.current.y = -clamp(px, 0, s.current.tall); put(); };

  useLayoutEffect(() => {
    const el = root.current, S = s.current;
    if (!shown || !el) return;
    if (!S.tall) {
      const at = document.activeElement as HTMLElement | null;
      if (at?.matches("input, textarea") && !el.contains(at)) at.blur(); // the keyboard makes room for it
      from.current = at && at !== document.body && !at.matches("input, textarea") ? at : null;
      el.showPopover?.();
      if (!el.contains(document.activeElement)) panel.current?.focus({ preventScroll: true });
      S.y = -(S.tall = el.offsetHeight); S.v = 0; put();
    }
    if (open && hand.held) {
      /* its lower edge is where the finger is */
      hand.by = (y) => by(S.tall - y);
      hand.done = (stay, speed) => { S.v = speed * 1000; if (stay) go(); else shut(); };
      hand.by(hand.y);
    } else go();
  }, [open, shown]);
  useEffect(() => () => cancelAnimationFrame(s.current.raf), []);

  /* the lower edge, with the tab hanging from it */
  useLayoutEffect(() => {
    const el = root.current, box = panel.current;
    if (!shown || !el || !box) return;
    const draw = () => {
      const w = box.offsetWidth, h = box.offsetHeight, x = (w - TAB_W) / 2;
      if (!w || !h) return;
      const line = (dy: number) => `H${x}` + drawerPaths(TAB_W, TAB_H, { dx: x, dy }).line.replace(/^M[^C]*/, "") + `H${w}`;
      edge.current!.setAttribute("d", "M0 0.5" + line(0));
      setClipPath(glass.current!, `path('M0 0V${h - 0.5}${line(h - 1)}V0Z')`);
      if (s.current.tall) s.current.tall = el.offsetHeight;
    };
    draw();
    const ro = new ResizeObserver(draw);
    ro.observe(box);
    return () => ro.disconnect();
  }, [shown]);

  usePull(root, open, { by, done: (fold, speed) => { s.current.v = speed * 1000; if (fold) shut(); else go(); } }, true);

  /* it stands for the page while it is down: its name, Escape, and Tab that goes round in it */
  useLayoutEffect(() => { panel.current?.setAttribute("aria-label", panel.current.querySelector("h2, .ps-name, .pd-title")?.textContent || "Menu"); });
  const keys = (e: KeyboardEvent) => {
    if (e.defaultPrevented || e.isComposing) return;
    if (e.key === "Escape") { halt(e); shut(); return; }
    if (e.key !== "Tab") return;
    const all = [...panel.current!.querySelectorAll<HTMLElement>("button, input, select, textarea, a[href], [tabindex='0']")].filter((el) => el.offsetWidth && !(el as HTMLButtonElement).disabled && el.tabIndex >= 0);
    const end = all[e.shiftKey ? 0 : all.length - 1];
    if (!all.length || (document.activeElement !== end && document.activeElement !== panel.current)) return;
    e.preventDefault(); all[e.shiftKey ? all.length - 1 : 0].focus();
  };

  if (!shown) return null;
  return (
    <div class={"ph-drop" + (cls ? " " + cls : "") + (open ? " on" : "")} id={id} ref={root} popover="manual">
      <div class="drop-dim" ref={dim} aria-hidden="true" onClick={shut} />
      <div class="drop-panel" ref={panel} inert={!open} role="dialog" aria-modal="true" tabIndex={-1} onKeyDown={keys}>
        <div class="hf-glass" ref={glass} />
        <div class="drop-clip"><div class="drop-still" ref={inner}><div class="drop-in" key={kept.current.kind}>{open ? children : kept.current.node}</div></div></div>
        <svg class="hf-edge" aria-hidden="true"><path ref={edge} /></svg>
        <button type="button" class="hf-foot" aria-label="Close" title="Close" onClick={shut}>{UP}</button>
      </div>
    </div>
  );
}
