/* The conversation: the rows of the chat in front, and of them only the ones in view.

   A long chat has thousands of rows; the column holds the ones around what is seen and two empty blocks standing in
   for the rest (above and below), as tall as those rows are: measured when they were last drawn, guessed until then.
   What is seen never moves under the reader: at the end it stays at the end as the chat grows (`follow`), anywhere
   else the row at the top of the view stays where it is (`anchor`) whatever is measured or drawn above it.
   A short chat (up to ALL rows) is drawn whole, exactly as the old page drew it. */
import { drawerReach } from "./PullBar";
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { useAgain } from "../store";
import { frontTl, useTick, type Row, type Timeline as Tl } from "./chatStore";
import { RowBody } from "./Rows";
import { keep } from "./keep";
import { drawerPaths } from "./tab";

/* OVER: how far past the view, each way, rows are drawn ready. A fast flick scrolls on ahead of the page's own drawing
   (the window moves what is already drawn by itself), so this must be more than a flick covers before the next rows
   are drawn: they are drawn again once the reader is within half of it of either edge (`covered`) */
const ALL = 40, OVER = 2000;

/* one row: drawn again when touch(row) says so, and not when the list around it moves */
const RowView = keep(function RowView({ row }: { row: Row }) {
  const again = useAgain(), v = row.v;
  useEffect(() => { row.on = again; if (row.v !== v) again(); return () => { if (row.on === again) row.on = undefined; }; }, [row]);
  return <RowBody row={row} />;
}, (a, b) => a.row === b.row);

/* how tall a row is: as last measured (to the top of the next row), else a guess from what is in it */
function tall(row: Row): number {
  if (row.h !== undefined) return row.h;
  if (row.k === "you") return 82 + 24 * Math.floor((row.text || "").length / 70) + (row.images ? 100 : 0);
  if (row.k === "turn") { let n = 52; for (const pt of row.parts) n += pt.k === "prose" ? 34 + 0.34 * pt.text.length : pt.k === "steps" ? 26 : 64; return n; }
  return row.k === "tag" || row.k === "night" ? 22 : row.k === "hello" ? 320 : row.k === "queue" ? 60 * row.items.length : 44;
}

/* whether the reader is away from the end of the chat in front: the way back shows then */
const away = { on: false, subs: new Set<() => void>(), go: () => {} };
function setAway(on: boolean) { if (away.on !== on) { away.on = on; away.subs.forEach((f) => f()); } }
/* what is seen is put right again: after the message box changed height, or the page came back into view */
export let relayout = () => {};
/* a row is brought into view, a little below the top (find in this chat goes to its matches this way): far rows are
   not drawn, so the column first scrolls to where their guessed heights put it, then, once drawn, to the row itself */
export let revealRow = (_row: Row, _inner?: (el: HTMLElement) => number) => {};
const REVEAL_DY = 96;

/* Motion blur: the chat smeared up and down only (the way it moves), never sideways, as a fast-moving page looks. A few
   strengths are made once (a blur of 0 by N px, in plain sRGB, which is the quick way to work it out) and the chat is
   switched between them as its speed changes: nothing is made again while it moves. Measured in Safari's engine on a
   chat-sized view, it keeps 60 frames a second at every strength, and while switching between them. */
const MB = [2, 4, 6, 8, 11, 14];
function mbFilters() {
  if (document.getElementById("tl-mb2")) return;
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("aria-hidden", "true"); svg.setAttribute("width", "0"); svg.setAttribute("height", "0"); svg.style.position = "absolute";
  svg.innerHTML = MB.map((n) => `<filter id="tl-mb${n}" x="0" y="0" width="1" height="1" color-interpolation-filters="sRGB"><feGaussianBlur stdDeviation="0 ${n}" edgeMode="duplicate" /></filter>`).join("");
  document.body.appendChild(svg);
}
/* the strongest made strength no more than `px` (0: none) */
function mbFor(px: number) { let n = 0; for (const m of MB) if (m <= px) n = m; return n; }
/* The smear goes on the still frame round the scrolling box (Timeline), never on the scrolling box itself: on that,
   Safari's engine (the Mac app's) works out where to draw the smear from where the chat has scrolled to, not from
   where the box is on the screen, so once scrolled it drew nothing at all, and the chat went blank while it moved. */
function mbShow(sc: HTMLElement, n: number) { const el = sc.parentElement || sc, f = n ? `url(#tl-mb${n})` : ""; if (el.style.filter !== f) el.style.filter = f; }

/* Jump to latest: the chat runs down to its end fast and settles, smeared while it moves fast and sharp again as it
   slows. Only the rows near what is seen are drawn, so the end is drawn first, in the same moment as the press
   (before anything is shown), and then the end comes in from below, at most SHORT away, and slows to a stop. The move
   is one animation the browser plays by itself; each frame only looks how fast it is going now and picks the smear
   for that speed (most at the start, none by the time it creeps). With reduced motion it just jumps. */
const SHORT = 900, GLIDE_B = 2.4;
/* ease-out (cubic): where it is at `p` of the way through is 1 - (1 - p)^3, so its speed is 3 (1 - p)^2 */
const EASE = "cubic-bezier(0.33, 1, 0.68, 1)";
/* while it runs, the moved column makes the chat seem taller than it is, so the chat does not keep itself at the end
   then (it would go past it); it catches up once the run is over */
let unglide = () => {}, gliding = false;
function glide(sc: HTMLElement, col: HTMLElement, land: () => void) {
  unglide();
  if (!sc.clientHeight || typeof col.animate !== "function" || matchMedia("(prefers-reduced-motion: reduce)").matches) { land(); return; }
  mbFilters();
  const from = sc.scrollTop;
  let live = true, runs: Animation[] = [];
  unglide = () => { live = false; runs.forEach((a) => a.cancel()); runs = []; mbShow(sc, 0); unglide = () => {}; if (gliding) { gliding = false; relayout(); } };
  land();
  /* once the chat has been drawn at its end (that may take a few rounds, each queued after the last): still before the
     screen is drawn, so the jump itself is never seen */
  const drawn = (fn: () => void, k = 8) => { if (k) Promise.resolve().then(() => drawn(fn, k - 1)); else fn(); };
  drawn(() => {
    if (!live) return;
    const d = Math.min(SHORT, sc.scrollTop - from);
    if (d < 2) { unglide(); return; }
    /* longer ways take a little longer */
    const ms = Math.round(340 + 220 * (d / SHORT));
    gliding = true;
    const run = col.animate([{ transform: `translate3d(0, ${d}px, 0)` }, { transform: "translate3d(0, 0, 0)" }], { duration: ms, easing: EASE });
    runs = [run];
    /* the smear for how fast it is going now (px a millisecond, from the ease-out above) */
    const smear = () => {
      if (!live) return;
      const p = Math.min(1, Number(run.currentTime || 0) / ms), speed = 3 * (1 - p) * (1 - p) * d / ms;
      mbShow(sc, mbFor(speed * GLIDE_B));
      if (p < 1) requestAnimationFrame(smear);
    };
    mbShow(sc, mbFor(3 * d / ms * GLIDE_B)); requestAnimationFrame(smear);
    /* over when it finishes, or by the clock if the window is hidden (it is not played then, so never finishes) */
    const over = () => { if (live) unglide(); };
    run.onfinish = over; setTimeout(over, ms + 80);
  });
}

/* The reader's own fast scroll smears the chat as a run to the end does: none at a reading pace, more the faster it
   goes (past FAST px a millisecond), less as it slows and none the moment it stops. The speed is smoothed over a few
   frames so one big step does not flash it; the list's own moves (keeping to the end, keeping a row still) do not
   count. */
const FAST = 2, SCROLL_B = 1.6;
const still = matchMedia("(prefers-reduced-motion: reduce)");
function speedBlur(sc: HTMLElement, ours: () => boolean) {
  let y0 = sc.scrollTop, t0 = performance.now(), v = 0, idle = 0;
  const onScroll = () => {
    const t = performance.now(), y = sc.scrollTop, fast = ours() ? 0 : Math.abs(y - y0) / Math.max(4, t - t0);
    y0 = y; t0 = t; v = v * 0.55 + fast * 0.45;
    clearTimeout(idle); idle = window.setTimeout(() => { v = 0; if (!gliding) mbShow(sc, 0); }, 80);
    if (gliding) return;
    if (still.matches) { mbShow(sc, 0); return; }
    mbFilters(); mbShow(sc, mbFor((v - FAST) * SCROLL_B));
  };
  sc.addEventListener("scroll", onScroll, { passive: true });
  return () => { sc.removeEventListener("scroll", onScroll); clearTimeout(idle); mbShow(sc, 0); };
}

function List({ tl }: { tl: Tl }) {
  const again = useAgain(), col = useRef<HTMLDivElement>(null);
  const rows = tl.rows, n = rows.length;
  const w = useRef<{ a: number; b: number; top: number; bot: number } | null>(null);
  /* the rows to draw, from where the reader is; before anything is laid out, the end (or around the kept row) */
  const range = () => {
    const sc = col.current && (col.current.parentElement as HTMLElement);
    if (n <= ALL) return { a: 0, b: n - 1, top: 0, bot: 0 };
    if (!sc || !sc.clientHeight) {
      if (w.current && w.current.b < n) return w.current;
      const at = tl.follow || !tl.anchor ? n - 1 : Math.max(0, rows.indexOf(tl.anchor.row));
      const a = Math.max(0, tl.follow || !tl.anchor ? n - ALL : at - 4), b = Math.min(n - 1, a + ALL - 1);
      let top = 0, bot = 0; for (let i = 0; i < a; i++) top += tall(rows[i]); for (let i = b + 1; i < n; i++) bot += tall(rows[i]);
      return { a, b, top, bot };
    }
    let total = 0; for (let i = 0; i < n; i++) total += tall(rows[i]);
    const view = sc.clientHeight, from = (tl.follow ? total - view - 300 : sc.scrollTop - col.current!.offsetTop) - OVER, to = tl.follow ? Infinity : from + view + 2 * OVER;
    let a = -1, b = n - 1, y = 0, top = 0, bot = 0;
    for (let i = 0; i < n; i++) {
      const h = tall(rows[i]);
      if (a < 0 && (y + h > from || i === n - 1)) { a = i; top = y; }
      if (y >= to && a >= 0) { b = i - 1; for (let j = i; j < n; j++) bot += tall(rows[j]); break; }
      y += h;
    }
    if (b < a) b = a;
    return { a, b, top, bot };
  };
  /* The rows drawn now stay drawn while they still cover what is seen with room to spare: a new set is worked out
     only once the reader nears an edge of them. Working it out on every move made the guessed heights of rows not yet
     drawn decide it, and two sets could take turns frame after frame (the view shook between them). */
  const sum = (i: number, j: number) => { let s = 0; for (let k = i; k < j; k++) s += tall(rows[k]); return s; };
  const covered = (at: { a: number; b: number }) => {
    const c = col.current, sc = c && (c.parentElement as HTMLElement);
    if (!c || !sc || !sc.clientHeight || at.b >= n || (tl.follow && at.b !== n - 1)) return false;
    const off = at.a > 0 ? 1 : 0, f = c.children[off] as HTMLElement | undefined, l = c.children[off + at.b - at.a] as HTMLElement | undefined;
    if (!f || !l) return false;
    return (at.a === 0 || f.offsetTop <= sc.scrollTop - OVER / 2) && (at.b === n - 1 || l.offsetTop + l.offsetHeight >= sc.scrollTop + sc.clientHeight + OVER / 2);
  };
  const pick = () => {
    const was = w.current;
    if (n > ALL && was && covered(was)) return { a: was.a, b: was.b, top: sum(0, was.a), bot: sum(was.b + 1, n) };
    return range();
  };
  const cur = pick(); w.current = cur;
  const first = useRef(true), tries = useRef(0), want = useRef<{ row: Row; left: number; inner?: (el: HTMLElement) => number } | null>(null);
  /* where this list last put the scroll itself (its own moves are not the reader's), and where the reader last was */
  const ours = useRef(-1), last = useRef(0);
  /* the row at the top of what is seen, and how far down it sits: what is kept still while the chat changes around it */
  const grab = (c: HTMLElement, sc: HTMLElement, at: { a: number; b: number }) => {
    const kids = c.children, off = at.a > 0 ? 1 : 0;
    for (let i = at.a; i <= at.b; i++) {
      const el = kids[off + i - at.a] as HTMLElement | undefined;
      if (el && el.offsetTop + el.offsetHeight > sc.scrollTop) { tl.anchor = { row: tl.rows[i], dy: el.offsetTop - sc.scrollTop }; return; }
    }
  };
  const fix = () => {
    const c = col.current, sc = c && (c.parentElement as HTMLElement);
    if (!c || !sc || !sc.clientHeight) return;
    const kids = c.children, off = cur.a > 0 ? 1 : 0;
    /* a chat shown again: back to where the reader was in it */
    if (first.current) {
      first.current = false;
      const at = tl.follow || !tl.anchor ? -1 : rows.indexOf(tl.anchor.row), el = at >= cur.a && at <= cur.b ? (kids[off + at - cur.a] as HTMLElement) : null;
      if (el) sc.scrollTop = el.offsetTop - tl.anchor!.dy; else { tl.follow = true; tl.anchor = null; }
    }
    /* measure: a row's height is the way to the top of the next one (the space between them is part of it) */
    for (let i = cur.a; i <= cur.b; i++) {
      const el = kids[off + i - cur.a] as HTMLElement | undefined, next = kids[off + i - cur.a + 1] as HTMLElement | undefined;
      if (!el) break;
      (rows[i] as any).el = el;
      if (i < cur.b && next) rows[i].h = next.offsetTop - el.offsetTop;
      else if (i === n - 1) rows[i].h = el.offsetHeight;
    }
    const now = pick();
    if ((now.a !== cur.a || now.b !== cur.b || Math.abs(now.top - cur.top) > 0.5 || Math.abs(now.bot - cur.bot) > 0.5) && tries.current++ < 8) { again(); return; }
    tries.current = 0;
    /* a row asked for (revealRow): put it in place once it is drawn, for the next few rounds while heights settle */
    const wanted = want.current, wel = wanted && ((wanted.row as any).el as HTMLElement | undefined);
    if (wanted && wel && wel.parentElement === c) {
      /* a place inside a tall row (a match far down an agent's turn) is brought a third of the way down the view */
      const inner = wanted.inner ? wanted.inner(wel) : 0;
      /* clear of an open drawer over the chat's top (Find, grown out of the bar's tab) */
      const pad = Math.max(REVEAL_DY, drawerReach() - sc.getBoundingClientRect().top + 16);
      sc.scrollTop = Math.max(0, wel.offsetTop - pad, wel.offsetTop + inner - Math.max(pad, sc.clientHeight / 3)); ours.current = sc.scrollTop;
      tl.follow = false; tl.anchor = { row: wanted.row, dy: wel.offsetTop - sc.scrollTop };
      if (--wanted.left <= 0) want.current = null;
      setAway(true); return;
    }
    if (tl.follow) { if (!gliding && sc.scrollHeight - sc.scrollTop - sc.clientHeight > 0.5) { sc.scrollTop = sc.scrollHeight; ours.current = sc.scrollTop; } }
    else if (tl.anchor) {
      const el = (tl.anchor.row as any).el as HTMLElement | undefined;
      if (el && el.parentElement === c) { const d = el.offsetTop - sc.scrollTop - tl.anchor.dy; if (Math.abs(d) >= 1) { sc.scrollTop += d; ours.current = sc.scrollTop; } }
      else grab(c, sc, cur);   /* the reader jumped far (the scrollbar): the kept row is one of those now drawn */
    } else grab(c, sc, cur);
    setAway(!tl.follow);
  };
  const fixRef = useRef(fix); fixRef.current = fix;
  useLayoutEffect(() => { fix(); });
  useLayoutEffect(() => {
    const c = col.current!, sc = c.parentElement as HTMLElement;
    const onChange = () => again();
    tl.subs.add(onChange);
    /* the reader scrolled: any move up lets go of the end at once (a wheel scrolls smoothly, a little at a time, and
       the chat must not pull it back while it grows); moving down to near the end follows it again */
    const leave = () => { if (tl.follow) { tl.follow = false; grab(c, sc, w.current!); setAway(true); } };
    const onScroll = () => {
      if (!sc.clientHeight) return;
      const top = sc.scrollTop, mine = Math.abs(top - ours.current) < 1, gap = sc.scrollHeight - top - sc.clientHeight;
      if (!mine) {
        if (top < last.current - 0.5) tl.follow = gap < 2;
        else if (gap < 80) tl.follow = true;
      }
      last.current = top;
      if (tl.follow) tl.anchor = null;
      else grab(c, sc, w.current!);
      setAway(!tl.follow);
      const was = w.current!, now = pick();
      if (now.a !== was.a || now.b !== was.b) again();
    };
    /* the reader's own scroll stops a run to the end at once */
    const onWheel = (e: WheelEvent) => { unglide(); if (e.deltaY < 0) leave(); };
    const onKey = (e: KeyboardEvent) => { if (["PageUp", "ArrowUp", "Home"].includes(e.key) && !(e.target as HTMLElement).closest("textarea,input")) leave(); };
    /* a press on the scrollbar (the column's own edge, not a row) */
    const onDown = (e: PointerEvent) => { if (e.target === sc && e.offsetX > sc.clientWidth) leave(); };
    sc.addEventListener("scroll", onScroll, { passive: true });
    const offBlur = speedBlur(sc, () => Math.abs(sc.scrollTop - ours.current) < 1);
    sc.addEventListener("wheel", onWheel, { passive: true });
    sc.addEventListener("keydown", onKey);
    sc.addEventListener("pointerdown", onDown);
    const ro = new ResizeObserver(() => fixRef.current());
    ro.observe(c); ro.observe(sc);
    relayout = () => fixRef.current();
    revealRow = (row: Row, inner?: (el: HTMLElement) => number) => {
      const i = tl.rows.indexOf(row);
      if (i < 0) return;
      unglide(); tl.follow = false;
      let y = 0; for (let k = 0; k < i; k++) y += tall(tl.rows[k]);
      const el = (row as any).el as HTMLElement | undefined;
      sc.scrollTop = Math.max(0, (el && el.parentElement === c ? el.offsetTop : c.offsetTop + y) - REVEAL_DY); ours.current = sc.scrollTop; last.current = sc.scrollTop;
      want.current = { row, left: 3, inner };
      again();
    };
    away.go =() => glide(sc, c, () => { tl.follow = true; tl.anchor = null; again(); });
    return () => { unglide(); offBlur(); tl.subs.delete(onChange); sc.removeEventListener("scroll", onScroll); sc.removeEventListener("wheel", onWheel); sc.removeEventListener("keydown", onKey); sc.removeEventListener("pointerdown", onDown); ro.disconnect(); for (let i = 0; i < tl.rows.length; i++) (tl.rows[i] as any).el = undefined; relayout = () => {}; revealRow = () => {}; setAway(false); };
  }, [tl]);
  const out = [];
  for (let i = cur.a; i <= cur.b; i++) out.push(<RowView key={rows[i].id} row={rows[i]} />);
  return (
    <div class="col" ref={col}>
      {cur.a > 0 && <div key="top" aria-hidden="true" style={{ height: cur.top + "px" }} />}
      {out}
      {cur.b < n - 1 && <div key="bot" aria-hidden="true" style={{ height: cur.bot + "px" }} />}
    </div>
  );
}

export function Timeline() {
  useTick();
  const tl = frontTl();
  /* the frame stays still round the scrolling box: the motion blur is put on it (mbShow) */
  return <div class="scroll-frame"><div class="scroll" id="scroll">{tl && <List key={tl.id} tl={tl} />}</div></div>;
}

/* the way back to the end of a chat the reader has scrolled up in */
/* `tab`: a tab standing on the message box's top edge (tab.tsx), the box's line running round it; without the box (an
   expert's chat, read only) it floats over the dock as a pill. The tab has no glass of its own: the box's glass
   (.composer::before) reaches up over it, cut to the box and the tab as one shape (boxAndTab), so the blur behind them
   is one and the same. The shape is kept on the box as --cm-clip, follows the box's size, and morphs as the tab grows */
/* the tab's size (the chat bar's tab's); it stands in the middle of the box, under the chat bar's tab */
const TL_W = 148, TL_H = 16;
/* where it stands from the left of the box's glass and outline, both measured from the box's outer edge (w wide,
   border and all), as the tab itself is placed (the middle of the box) */
const tabX = (w: number) => n((w - TL_W) / 2);
const n = (v: number) => +v.toFixed(2);
/* the glass's shape: the box (w by h, corners r) and the tab on it, k grown (0 to 1), as one outline. The glass starts
   TL_H above the box's outer edge, so the box starts at TL_H and the tab (standing on the box's inner edge, 1px lower)
   at 1, its foot overlapping the box's top row. Each part runs the same way round, so where they overlap they add up */
function boxAndTab(w: number, h: number, r: number, k: number) {
  const B = TL_H, E = B + h;
  const box = `M0 ${n(B + r)}V${n(E - r)}A${r} ${r} 0 0 0 ${n(r)} ${E}H${n(w - r)}A${r} ${r} 0 0 0 ${w} ${n(E - r)}V${n(B + r)}A${r} ${r} 0 0 0 ${n(w - r)} ${B}H${n(r)}A${r} ${r} 0 0 0 0 ${n(B + r)}Z`;
  return "path('" + box + drawerPaths(TL_W, TL_H, { dx: tabX(w), dy: 1, up: true, k }).fill + "')";
}
/* the spring it grows and sinks on: growing, a little past and back (as the chat bar's tab does); sinking, settling
   flat into the box's line without dipping below it */
const TL_STIFF = 420, TL_DAMP_UP = 28, TL_DAMP_DOWN = 42;
const stillMotion = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;
export function ToLatest({ tab }: { tab?: boolean }) {
  const again = useAgain(), me = useRef<HTMLButtonElement>(null), edge = useRef<SVGPathElement>(null), line = useRef<SVGPathElement>(null);
  /* k: how far the tab stands out of the box's line now (0 flat, 1 grown) and how fast it is moving; `pressed`: it was
     pressed, so it sinks back into the box at once, while the chat runs down to its end */
  const spring = useRef({ k: 0, v: 0 }), raf = useRef(0), pressed = useRef(false), pressTimer = useRef(0);
  useEffect(() => { away.subs.add(again); return () => { away.subs.delete(again); cancelAnimationFrame(raf.current); clearTimeout(pressTimer.current); }; }, []);
  if (!away.on) pressed.current = false;
  const up = away.on && !pressed.current;
  /* the tab, the box's glass and its line, drawn for k: one shape, so the tab is seen growing out of the box and sinking
     back into it */
  const put = () => {
    const box = tab && me.current && (me.current.parentElement as HTMLElement | null);
    if (!box) return;
    const k = Math.max(0, spring.current.k), r = parseFloat(getComputedStyle(box).borderTopLeftRadius) || 0;
    const w = box.offsetWidth, h = box.offsetHeight, x0 = tabX(w), x1 = n(x0 + TL_W);
    box.style.setProperty("--cm-clip", boxAndTab(w, h, r, Math.max(0.001, k)));
    /* the box's outline is one drawn line (not a border, which the screen rounds to whole pixels differently from the
       tab's drawn outline, so the two never quite met): round the box, open where the tab stands while it stands out
       at all, closed again once it is flat. The tab's own outline is drawn for the same k, so the two always meet. */
    const q = 0.5, R = n(Math.max(0, r - q)), open = k > 0.004;
    if (edge.current) edge.current.setAttribute("d", `M${open ? x0 : x1} ${q}H${n(q + R)}A${R} ${R} 0 0 0 ${q} ${n(q + R)}V${n(h - q - R)}A${R} ${R} 0 0 0 ${n(q + R)} ${n(h - q)}`
      + `H${n(w - q - R)}A${R} ${R} 0 0 0 ${n(w - q)} ${n(h - q - R)}V${n(q + R)}A${R} ${R} 0 0 0 ${n(w - q - R)} ${q}H${x1}${open ? "" : "Z"}`);
    if (line.current) line.current.setAttribute("d", drawerPaths(TL_W, TL_H, { up: true, k: Math.max(0.001, k) }).line);
    if (me.current) {
      me.current.classList.toggle("gone", !open);
      /* its words and arrow come once it has mostly grown, and go first as it sinks */
      me.current.style.setProperty("--tl-k", String(Math.max(0, Math.min(1, (k - 0.45) / 0.55))));
    }
  };
  const putRef = useRef(put); putRef.current = put;
  /* sprung toward standing out (away from the end, not pressed) or flat */
  useLayoutEffect(() => {
    if (!tab) return;
    const s = spring.current, to = up ? 1 : 0;
    cancelAnimationFrame(raf.current);
    if (stillMotion()) { s.k = to; s.v = 0; putRef.current(); return; }
    let then = performance.now();
    const step = (now: number) => {
      let left = Math.min(0.25, Math.max(0, (now - then) / 1000)); then = now;
      while (left > 0) { const dt = Math.min(0.004, left); left -= dt; s.v += (TL_STIFF * (to - s.k) - (to ? TL_DAMP_UP : TL_DAMP_DOWN) * s.v) * dt; s.k += s.v * dt; }
      if (!to && s.k < 0) { s.k = 0; s.v = 0; }
      const done = Math.abs(to - s.k) < 0.002 && Math.abs(s.v) < 0.02;
      if (done) { s.k = to; s.v = 0; }
      putRef.current();
      if (!done) raf.current = requestAnimationFrame(step);
    };
    raf.current = requestAnimationFrame(step);
  }, [up, tab]);
  /* kept to the box's size */
  useLayoutEffect(() => {
    const box = tab && me.current && (me.current.parentElement as HTMLElement | null);
    if (!box) return;
    putRef.current();
    const ro = new ResizeObserver(() => putRef.current()); ro.observe(box);
    return () => ro.disconnect();
  }, [tab]);
  const press = () => {
    if (tab) {
      /* it sinks back into the box now; should the run to the end be stopped (the reader scrolls), it comes back */
      pressed.current = true; again(); clearTimeout(pressTimer.current);
      pressTimer.current = window.setTimeout(() => { if (pressed.current && away.on) { pressed.current = false; again(); } }, 1600);
    }
    away.go();
  };
  const flat = drawerPaths(TL_W, TL_H, { up: true, k: 0.001 });
  return (
    <>
    {tab && <svg class="cm-edge" aria-hidden="true"><path ref={edge} /></svg>}
    <button ref={me} class={"to-latest" + (tab ? " tl-tab" : "") + (away.on ? " on" : "")} tabIndex={up || (!tab && away.on) ? 0 : -1} aria-hidden={up || (!tab && away.on) ? undefined : "true"} title="Go to the newest message" onClick={press}>
      {tab && <svg class="tab-shape" width={TL_W} height={TL_H} viewBox={`0 0 ${TL_W} ${TL_H}`} aria-hidden="true"><path class="s" ref={line} d={flat.line} /></svg>}
      <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M5 1.5v7M1.5 5.5 5 9l3.5-3.5" /></svg><span class="tl-t">Jump to latest</span>
    </button>
    </>
  );
}
