import { drawerReach, still } from "./PullBar";
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { useAgain } from "../store";
import { frontTl, useTick, type Row, type Timeline as Tl } from "./chatStore";
import { RowBody } from "./Rows";
import { keep } from "./keep";

const ALL = 40, OVER = 3200, REVEAL_DY = 96, SHORT = 900, EASE = "cubic-bezier(0.33, 1, 0.68, 1)";
const scrollMax = (sc: HTMLElement) => Math.max(0, sc.scrollHeight - sc.clientHeight);

const RowView = keep(function RowView({ row }: { row: Row }) {
  const again = useAgain(), v = row.v;
  useEffect(() => { row.on = again; if (row.v !== v) again(); return () => { if (row.on === again) row.on = undefined; }; }, [row]);
  return <RowBody row={row} />;
}, (a, b) => a.row === b.row);

function tall(row: Row): number {
  if (row.h !== undefined) return row.h;
  if (row.k === "you") return 68 + 24 * Math.floor((row.text || "").length / 64) + (row.images ? 100 : 0);
  if (row.k === "turn") {
    let n = 52;
    for (const pt of row.parts) n += pt.k === "prose" ? 34 + 0.34 * (pt.text || "").length : pt.k === "steps" ? 0 : pt.k === "thinking" ? (pt.streaming ? 72 : 0) : pt.k === "app" ? 26 : pt.k === "compact" ? 34 : 64;
    return n;
  }
  return row.k === "tag" || row.k === "night" ? 22 : row.k === "hello" ? 320 : row.k === "queue" ? 60 * row.items.length : 44;
}

const away = { on: false, subs: new Set<() => void>(), go: () => {} };
const setAway = (on: boolean) => { if (away.on !== on) { away.on = on; away.subs.forEach((f) => f()); } };
export let relayout = () => {};
export let revealRow = (_row: Row, _inner?: (el: HTMLElement) => number) => {};

type ScrollCtl = { pinBottom: () => void; nudgeBy: (dy: number) => void; syncBottom: () => void };
const scrollCtls = new WeakMap<HTMLElement, ScrollCtl>();
export function followScrollBottom(sc: HTMLElement | null) {
  if (!sc) return;
  const ctl = scrollCtls.get(sc);
  if (ctl) ctl.pinBottom(); else sc.scrollTop = scrollMax(sc);
}
export function nudgeScrollBy(sc: HTMLElement | null, dy: number) {
  if (!sc || dy <= 0) return;
  const ctl = scrollCtls.get(sc);
  if (ctl) ctl.nudgeBy(dy); else sc.scrollTop = Math.min(scrollMax(sc), sc.scrollTop + dy);
}
export const syncScrollIfFollowing = (sc: HTMLElement | null) => { if (sc) scrollCtls.get(sc)?.syncBottom(); };

let unglide = () => {}, gliding = false;
function glide(sc: HTMLElement, col: HTMLElement, land: () => void) {
  unglide();
  if (!sc.clientHeight || typeof col.animate !== "function" || still()) { land(); return; }
  const from = sc.scrollTop;
  let live = true, runs: Animation[] = [];
  unglide = () => { live = false; runs.forEach((a) => a.cancel()); runs = []; unglide = () => {}; if (gliding) { gliding = false; relayout(); } };
  land();
  const drawn = (fn: () => void, k = 8) => { if (k) Promise.resolve().then(() => drawn(fn, k - 1)); else fn(); };
  drawn(() => {
    if (!live) return;
    const d = Math.min(SHORT, sc.scrollTop - from);
    if (d < 2) { unglide(); return; }
    const ms = Math.round(340 + 220 * (d / SHORT));
    gliding = true;
    const run = col.animate([{ transform: `translate3d(0, ${d}px, 0)` }, { transform: "translate3d(0, 0, 0)" }], { duration: ms, easing: EASE });
    runs = [run];
    const over = () => { if (live) unglide(); };
    run.onfinish = over; setTimeout(over, ms + 80);
  });
}

function List({ tl, standalone = false, hideHello = false, relayoutRef }: {
  tl: Tl; standalone?: boolean; hideHello?: boolean; relayoutRef?: { current: () => void };
}) {
  const again = useAgain(), col = useRef<HTMLDivElement>(null);
  const rows = hideHello ? tl.rows.filter((r) => r.k !== "hello") : tl.rows, n = rows.length;
  const w = useRef<{ a: number; b: number; top: number; bot: number } | null>(null);
  const reportAway = (on: boolean) => { if (!standalone) setAway(on); };
  const sum = (i: number, j: number) => { let s = 0; for (let k = i; k < j; k++) s += tall(rows[k]); return s; };

  const range = () => {
    const sc = col.current?.parentElement as HTMLElement | null;
    if (n <= ALL) return { a: 0, b: n - 1, top: 0, bot: 0 };
    if (!sc?.clientHeight) {
      if (w.current && w.current.b < n) return w.current;
      const at = tl.follow || !tl.anchor ? n - 1 : Math.max(0, rows.indexOf(tl.anchor.row));
      const a = Math.max(0, tl.follow || !tl.anchor ? n - ALL : at - 4), b = Math.min(n - 1, a + ALL - 1);
      return { a, b, top: sum(0, a), bot: sum(b + 1, n) };
    }
    const total = sum(0, n), view = sc.clientHeight;
    const from = (tl.follow ? total - view - 300 : sc.scrollTop - col.current!.offsetTop) - OVER, to = tl.follow ? Infinity : from + view + 2 * OVER;
    let a = -1, b = n - 1, y = 0, top = 0, bot = 0;
    for (let i = 0; i < n; i++) {
      const h = tall(rows[i]);
      if (a < 0 && (y + h > from || i === n - 1)) { a = i; top = y; }
      if (y >= to && a >= 0) { b = i - 1; bot = sum(i, n); break; }
      y += h;
    }
    return { a, b: Math.max(a, b), top, bot };
  };

  const covered = (at: { a: number; b: number }) => {
    const c = col.current, sc = c?.parentElement as HTMLElement | null;
    if (!c || !sc?.clientHeight || at.b >= n || (tl.follow && at.b !== n - 1)) return false;
    const off = at.a > 0 ? 1 : 0, f = c.children[off] as HTMLElement | undefined, l = c.children[off + at.b - at.a] as HTMLElement | undefined;
    return !!f && !!l && (at.a === 0 || f.offsetTop <= sc.scrollTop - OVER / 2) && (at.b === n - 1 || l.offsetTop + l.offsetHeight >= sc.scrollTop + sc.clientHeight + OVER / 2);
  };
  const pick = () => (n > ALL && w.current && covered(w.current) ? { a: w.current.a, b: w.current.b, top: sum(0, w.current.a), bot: sum(w.current.b + 1, n) } : range());
  const cur = (w.current = pick());

  const drawn = useRef<{ a: number; b: number } | null>(null), first = useRef(true), firstSnap = useRef(true), tries = useRef(0);
  const want = useRef<{ row: Row; left: number; inner?: (el: HTMLElement) => number } | null>(null);
  const ours = useRef(-1), last = useRef(0), followRaf = useRef(0), scrollRaf = useRef(0);
  const anchorRow = useRef<Row | null>(null), anchorTop = useRef<number | null>(null);
  const seenColH = useRef(-1), seenScH = useRef(-1), seenSnapSeq = useRef(tl.snapSeq || 0);

  const stopFollow = () => { if (followRaf.current) { cancelAnimationFrame(followRaf.current); followRaf.current = 0; } };
  const clearAnchor = () => { tl.anchor = null; anchorRow.current = null; anchorTop.current = null; };
  const markScroll = (sc: HTMLElement) => { ours.current = last.current = sc.scrollTop; };

  const grab = (c: HTMLElement, sc: HTMLElement, at: { a: number; b: number }) => {
    const kids = c.children, off = at.a > 0 ? 1 : 0, top = sc.scrollTop;
    let lo = at.a, hi = at.b, found = -1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1, el = kids[off + mid - at.a] as HTMLElement | undefined;
      if (!el) { hi = mid - 1; continue; }
      if (el.offsetTop + el.offsetHeight > top) { found = mid; hi = mid - 1; } else lo = mid + 1;
    }
    if (found < 0) return clearAnchor();
    const el = kids[off + found - at.a] as HTMLElement;
    tl.anchor = { row: rows[found], dy: el.offsetTop - top };
    anchorRow.current = rows[found]; anchorTop.current = el.offsetTop;
  };

  const fix = () => {
    const c = col.current, sc = c?.parentElement as HTMLElement | null;
    if (!c || !sc?.clientHeight) return;
    const kids = c.children, off = cur.a > 0 ? 1 : 0, isFirst = first.current;
    if (isFirst) {
      first.current = false;
      const at = tl.follow || !tl.anchor ? -1 : rows.indexOf(tl.anchor.row), el = at >= cur.a && at <= cur.b ? (kids[off + at - cur.a] as HTMLElement) : null;
      if (el) { sc.scrollTop = el.offsetTop - tl.anchor!.dy; markScroll(sc); anchorRow.current = tl.anchor!.row; anchorTop.current = el.offsetTop; }
      else { tl.follow = true; clearAnchor(); }
    }
    const was = drawn.current;
    if (was) for (let i = was.a; i <= Math.min(was.b, n - 1); i++) if (i < cur.a || i > cur.b) (rows[i] as any).el = undefined;
    drawn.current = { a: cur.a, b: cur.b };
    for (let i = cur.a; i <= cur.b; i++) {
      const el = kids[off + i - cur.a] as HTMLElement | undefined, next = kids[off + i - cur.a + 1] as HTMLElement | undefined;
      if (!el) break;
      (rows[i] as any).el = el; rows[i].h = next ? next.offsetTop - el.offsetTop : el.offsetHeight;
    }
    const now = pick();
    if ((now.a !== cur.a || now.b !== cur.b || Math.abs(now.top - cur.top) > 0.5 || Math.abs(now.bot - cur.bot) > 0.5) && tries.current++ < 8) { again(); return; }
    tries.current = 0;
    const snapFirst = isFirst || firstSnap.current; firstSnap.current = false;

    const wanted = want.current, wel = wanted && ((wanted.row as any).el as HTMLElement | undefined);
    if (wanted && wel?.parentElement === c) {
      const inner = wanted.inner ? wanted.inner(wel) : 0, pad = Math.max(REVEAL_DY, drawerReach() - sc.getBoundingClientRect().top + 16);
      sc.scrollTop = Math.max(0, wel.offsetTop - pad, wel.offsetTop + inner - Math.max(pad, sc.clientHeight / 3));
      markScroll(sc); tl.follow = false; tl.anchor = { row: wanted.row, dy: wel.offsetTop - sc.scrollTop };
      anchorRow.current = wanted.row; anchorTop.current = wel.offsetTop; seenColH.current = c.offsetHeight; seenScH.current = sc.clientHeight;
      if (--wanted.left <= 0) want.current = null;
      reportAway(true); return;
    }

    if (tl.follow) {
      anchorRow.current = anchorTop.current = null;
      const explicitSnap = (tl.snapSeq || 0) !== seenSnapSeq.current;
      if (explicitSnap) { seenSnapSeq.current = tl.snapSeq || 0; if (!standalone) unglide(); }
      const target = scrollMax(sc), rem = target - sc.scrollTop;
      if (!gliding && (rem > 0.5 || explicitSnap)) {
        if (still() || snapFirst || rem > sc.clientHeight * 2.5) { stopFollow(); sc.scrollTop = target; markScroll(sc); }
        else if (!followRaf.current) {
          let prevFollow = 0, carry = 0;
          const tickFollow = (t: number) => {
            followRaf.current = 0;
            const dt = prevFollow && t > prevFollow ? Math.min(50, Math.max(1, t - prevFollow)) : 8.333; prevFollow = t;
            const elem = col.current?.parentElement as HTMLElement | null;
            if (!elem || !tl.follow || gliding) return;
            const end = scrollMax(elem), diff = end - elem.scrollTop;
            if (diff <= 1.2 || still()) { elem.scrollTop = end; carry = 0; markScroll(elem); return; }
            const scale = dt / 16.667, delta = Math.max(1.2 * scale, diff * (1 - Math.pow(1 - 0.32, scale))) + carry, whole = Math.floor(delta);
            carry = delta - whole; if (whole > 0) elem.scrollTop += whole; markScroll(elem);
            followRaf.current = requestAnimationFrame(tickFollow);
          };
          followRaf.current = requestAnimationFrame(tickFollow);
        }
      }
    } else {
      stopFollow();
      const el = (tl.anchor?.row as any)?.el as HTMLElement | undefined;
      if (tl.anchor && el?.parentElement === c) {
        if (anchorRow.current === tl.anchor.row && anchorTop.current !== null) {
          const shift = el.offsetTop - anchorTop.current;
          if (Math.abs(shift) >= 2) { sc.scrollTop += shift; markScroll(sc); }
        }
        anchorRow.current = tl.anchor.row; anchorTop.current = el.offsetTop; tl.anchor.dy = el.offsetTop - sc.scrollTop;
      } else grab(c, sc, cur);
    }
    seenColH.current = c.offsetHeight; seenScH.current = sc.clientHeight; reportAway(!tl.follow);
  };

  const fixRef = useRef(fix); fixRef.current = fix;
  const liveRef = useRef({ rows, n, pick, grab }); liveRef.current = { rows, n, pick, grab };
  useLayoutEffect(() => { fix(); });

  useLayoutEffect(() => {
    const c = col.current!, sc = c.parentElement as HTMLElement, onChange = () => again();
    tl.subs.add(onChange);
    const leave = () => { stopFollow(); clearPressed(); if (tl.follow) { tl.follow = false; liveRef.current.grab(c, sc, w.current!); reportAway(true); } };
    const settleScroll = () => {
      scrollRaf.current = 0;
      if (!sc.clientHeight || !w.current) return;
      if (tl.follow) clearAnchor(); else liveRef.current.grab(c, sc, w.current);
      const was = w.current, now = liveRef.current.pick();
      if (now.a !== was.a || now.b !== was.b) again();
    };
    const onScroll = () => {
      if (!sc.clientHeight) return;
      const top = sc.scrollTop, mine = ours.current >= 0 && Math.abs(top - ours.current) < 1, gap = sc.scrollHeight - top - sc.clientHeight;
      const resizedClamp = seenScH.current > 0 && sc.clientHeight > seenScH.current;
      ours.current = -1;
      if (!mine && !followRaf.current && !resizedClamp) {
        if (top < last.current - 0.1) { stopFollow(); if (gap >= 2) { clearPressed(); tl.follow = false; } else if (gap < 1) tl.follow = true; }
        else if ((top > last.current + 0.5 && gap < 24) || gap < 1) tl.follow = true;
      }
      last.current = top; if (tl.follow) clearAnchor(); reportAway(!tl.follow);
      if (!scrollRaf.current) scrollRaf.current = requestAnimationFrame(settleScroll);
    };
    const onWheel = (e: WheelEvent) => { if (!standalone) unglide(); if (e.deltaY < 0 && (sc.scrollTop > 0 || sc.scrollHeight > sc.clientHeight + 2)) leave(); };
    const onKey = (e: KeyboardEvent) => { if (["PageUp", "ArrowUp", "Home"].includes(e.key) && !(e.target as HTMLElement).closest("textarea,input")) leave(); };
    const onDown = (e: PointerEvent) => { if (e.target === sc && e.offsetX >= sc.clientWidth - 14) leave(); };
    sc.addEventListener("scroll", onScroll, { passive: true }); sc.addEventListener("wheel", onWheel, { passive: true });
    sc.addEventListener("keydown", onKey); sc.addEventListener("pointerdown", onDown);
    const ro = new ResizeObserver(() => { if (c.offsetHeight !== seenColH.current || sc.clientHeight !== seenScH.current) fixRef.current(); });
    ro.observe(c); ro.observe(sc);
    const snapEnd = () => { stopFollow(); sc.scrollTop = scrollMax(sc); markScroll(sc); reportAway(false); };
    scrollCtls.set(sc, {
      pinBottom: () => { if (!standalone) unglide(); tl.follow = true; tl.anchor = null; snapEnd(); },
      nudgeBy: (dy: number) => { stopFollow(); sc.scrollTop = Math.min(scrollMax(sc), sc.scrollTop + dy); markScroll(sc); if (!tl.follow && w.current) liveRef.current.grab(c, sc, w.current); },
      syncBottom: () => { if (tl.follow) snapEnd(); },
    });
    if (relayoutRef) relayoutRef.current = () => fixRef.current();
    if (!standalone) {
      relayout = () => fixRef.current();
      revealRow = (row: Row, inner?: (el: HTMLElement) => number) => {
        const curRows = liveRef.current.rows, i = curRows.indexOf(row);
        if (i < 0) return;
        stopFollow(); unglide(); tl.follow = false;
        let y = 0; for (let k = 0; k < i; k++) y += tall(curRows[k]);
        const el = (row as any).el as HTMLElement | undefined;
        sc.scrollTop = Math.max(0, (el?.parentElement === c ? el.offsetTop : c.offsetTop + y) - REVEAL_DY);
        markScroll(sc); want.current = { row, left: 3, inner }; again();
      };
      away.go = () => { stopFollow(); glide(sc, c, () => { tl.follow = true; tl.anchor = null; again(); }); };
    }
    return () => {
      stopFollow(); if (scrollRaf.current) { cancelAnimationFrame(scrollRaf.current); scrollRaf.current = 0; }
      if (!standalone) unglide(); tl.subs.delete(onChange);
      sc.removeEventListener("scroll", onScroll); sc.removeEventListener("wheel", onWheel);
      sc.removeEventListener("keydown", onKey); sc.removeEventListener("pointerdown", onDown);
      scrollCtls.delete(sc); ro.disconnect();
      for (const r of tl.rows) (r as any).el = undefined;
      if (relayoutRef) relayoutRef.current = () => {};
      if (!standalone) { relayout = () => {}; revealRow = () => {}; setAway(false); }
    };
  }, [tl, standalone]);

  const out = [];
  for (let i = cur.a; i <= cur.b; i++) if (rows[i]) out.push(<RowView key={rows[i].id} row={rows[i]} />);
  return (
    <div class="col" ref={col}>
      {cur.a > 0 && <div key="top" aria-hidden="true" style={{ height: cur.top + "px" }} />}
      {out}
      {cur.b < n - 1 && <div key="bot" aria-hidden="true" style={{ height: cur.bot + "px" }} />}
    </div>
  );
}

const KeptList = keep(List, (a: { tl: Tl; standalone?: boolean; hideHello?: boolean; relayoutRef?: { current: () => void } }, b) => a.tl === b.tl && a.standalone === b.standalone && a.hideHello === b.hideHello);

export function Timeline() {
  useTick();
  const tl = frontTl();
  return <div class="scroll-frame"><div class="scroll" id="scroll">{tl && <KeptList key={tl.id} tl={tl} />}</div></div>;
}
export function ChatTimeline({ tl, empty, banner, relayoutRef }: { tl: Tl | null; empty?: any; banner?: any; relayoutRef?: { current: () => void } }) {
  const hasVisible = !!tl && tl.rows.some((r) => r.k !== "hello");
  return <div class="scroll-frame"><div class="scroll">{banner}{hasVisible && tl ? <KeptList key={tl.id} tl={tl} standalone hideHello relayoutRef={relayoutRef} /> : empty}</div></div>;
}

let pressed = false, pressT = 0;
const tell = () => away.subs.forEach((f) => f());
const clearPressed = () => { if (pressed) { pressed = false; clearTimeout(pressT); tell(); } };
export function useLatest() {
  const again = useAgain();
  useEffect(() => { away.subs.add(again); return () => { away.subs.delete(again); }; }, []);
  if (!away.on) pressed = false;
  return away.on && !pressed;
}
export function jumpToLatest() {
  pressed = true; tell(); clearTimeout(pressT);
  pressT = window.setTimeout(() => { if (pressed && away.on) { pressed = false; tell(); } }, 1600);
  away.go();
}
