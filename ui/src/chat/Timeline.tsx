/* The conversation: the rows of the chat in front, and of them only the ones in view.

   A long chat has thousands of rows; the column holds the ones around what is seen and two empty blocks standing in
   for the rest (above and below), as tall as those rows are: measured when they were last drawn, guessed until then.
   What is seen never moves under the reader: at the end it stays at the end as the chat grows (`follow`), anywhere
   else the row at the top of the view stays where it is (`anchor`) whatever is measured or drawn above it.
   A short chat (up to ALL rows) is drawn whole, exactly as the old page drew it. */
import { hasWork } from "./work";
import { drawerReach } from "./PullBar";
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { useAgain } from "../store";
import { frontTl, useTick, type Row, type Timeline as Tl } from "./chatStore";
import { RowBody } from "./Rows";
import { keep } from "./keep";
import { H } from "./host";
import { SelectionBar } from "./SelectionBar";

/* OVER: how far past the view, each way, rows are drawn ready. A fast flick scrolls on ahead of the page's own drawing
   (the window moves what is already drawn by itself), so this must be more than a flick covers before the next rows
   are drawn: they are drawn again once the reader is within half of it of either edge (`covered`) */
const ALL = 40, OVER = 3200;

/* one row: drawn again when touch(row) says so, and not when the list around it moves */
const RowView = keep(function RowView({ row }: { row: Row }) {
  const again = useAgain(), v = row.v;
  useEffect(() => { row.on = again; if (row.v !== v) again(); return () => { if (row.on === again) row.on = undefined; }; }, [row]);
  return <RowBody row={row} />;
}, (a, b) => a.row === b.row);

/* how tall a row is: as last measured (to the top of the next row), else a cached guess from what is in it */
function tall(row: Row): number {
  if (row.h !== undefined) return row.h;
  if (row._estV === row.v && row._estH !== undefined) return row._estH;
  let est: number;
  if (row.k === "you") est = 68 + 24 * Math.floor((row.text || "").length / 64) + (row.images ? 100 : 0);
  else if (row.k === "turn") {
    let n = 52;
    for (const pt of row.parts) {
      if (pt.k === "prose") {
        n += 34 + 0.34 * (pt.text || "").length;
        if (pt.pics) {
          let picCount = 0;
          for (const _ in pt.pics) picCount++;
          n += 294 * picCount;
        }
      } else if (pt.k === "shots") n += 212 * Math.ceil(pt.urls.length / 2);
      else if (pt.k === "steps") n += 0;
      else if (pt.k === "thinking") n += pt.streaming ? 72 : 0;
      else if (pt.k === "apptool" || pt.k === "appgroup") n += pt.status === "failed" ? 64 : 26;
      else if (pt.k === "compact") n += 34;
      else n += 64;
    }
    if (row.took || hasWork(row.parts)) n += row.logOpen ? 300 : 40;
    est = n;
  } else est = row.k === "tag" || row.k === "night" ? 22 : row.k === "hello" ? 320 : row.k === "queue" ? 60 * row.items.length : 44;
  row._estV = row.v;
  row._estH = est;
  return est;
}

/* whether the reader is away from the end of the chat in front: the way back shows then */
const away = { on: false, subs: new Set<() => void>(), go: () => {} };
function setAway(on: boolean) { if (away.on !== on) { away.on = on; away.subs.forEach((f) => f()); } }
/* what is seen is put right again: after the message box changed height, or the page came back into view */
export let relayout = () => {};
/* a row is brought into view, a little below the top (find in this chat goes to its matches this way): far rows are
   not drawn, so the column first scrolls to where their guessed heights put it, then, once drawn, to the row itself */
type Reveal = (row: Row, inner?: (el: HTMLElement) => number) => void;
export function revealRow(scrollId: string, row: Row, inner?: (el: HTMLElement) => number) {
  const sc = document.getElementById(scrollId);
  if (sc) scrollCtls.get(sc)?.reveal(row, inner);
}
const REVEAL_DY = 96;

/* Per-container scroll helpers so expanding cards (e.g. LearnedChip) advance scroll in lockstep with
   their spring without breaking `tl.follow` or triggering "Jump to latest". */
type ScrollCtl = { reveal: Reveal; wheel: (e: WheelEvent) => void; pinBottom: () => void; nudgeBy: (dy: number) => void; syncBottom: () => void };
const scrollCtls = new WeakMap<HTMLElement, ScrollCtl>();
// The bars sit over the timeline as siblings. WebKit drops wheels here,
// while Chromium may scroll behind them. Handle once, only on the bars.
export function scrollFromBar(e: WheelEvent) {
  if (!e.deltaY || e.ctrlKey || e.metaKey || e.shiftKey || e.defaultPrevented || !(e.target instanceof Element)) return;
  if (e.target.closest("textarea,input,[contenteditable],.sprout,.menu")) return;
  const pane = e.target.closest(".dir-chat-pane, .main") ?? e.target.closest(".stage")?.querySelector("#chat-main");
  const sc = pane?.querySelector<HTMLElement>(":scope > .scroll-frame > .scroll");
  const ctl = sc && scrollCtls.get(sc);
  if (!ctl || sc.scrollHeight <= sc.clientHeight || pane?.querySelector(".sprout.on:not(.feedback), .hf-dim.on")) return;
  e.preventDefault();
  ctl.wheel(e);
}
export function followScrollBottom(sc: HTMLElement | null) {
  if (!sc) return;
  const ctl = scrollCtls.get(sc);
  if (ctl) ctl.pinBottom();
  else sc.scrollTop = Math.max(0, sc.scrollHeight - sc.clientHeight);
}
export function nudgeScrollBy(sc: HTMLElement | null, dy: number) {
  if (!sc || dy <= 0) return;
  const ctl = scrollCtls.get(sc);
  if (ctl) ctl.nudgeBy(dy);
  else sc.scrollTop = Math.min(Math.max(0, sc.scrollHeight - sc.clientHeight), sc.scrollTop + dy);
}
export function syncScrollIfFollowing(sc: HTMLElement | null) {
  if (!sc) return;
  scrollCtls.get(sc)?.syncBottom();
}

/* Jump to latest: the chat runs down to its end smoothly and settles. Only the rows near what is seen are drawn, so
   the end is drawn first, in the same moment as the press (before anything is shown), and then the end comes in from
   below, at most SHORT away, and slows to a stop. With reduced motion it just jumps. */
const SHORT = 900;
/* ease-out (cubic): where it is at `p` of the way through is 1 - (1 - p)^3 */
const EASE = "cubic-bezier(0.33, 1, 0.68, 1)";
/* while it runs, the moved column makes the chat seem taller than it is, so the chat does not keep itself at the end
   then (it would go past it); it catches up once the run is over */
let unglide = () => {}, gliding = false;
function glide(sc: HTMLElement, col: HTMLElement, land: () => void) {
  unglide();
  if (!sc.clientHeight || typeof col.animate !== "function" || matchMedia("(prefers-reduced-motion: reduce)").matches) { land(); return; }
  const from = sc.scrollTop;
  let live = true, runs: Animation[] = [];
  unglide = () => { live = false; runs.forEach((a) => a.cancel()); runs = []; unglide = () => {}; if (gliding) { gliding = false; relayout(); } };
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
    /* over when it finishes, or by the clock if the window is hidden (it is not played then, so never finishes) */
    const over = () => { if (live) unglide(); };
    run.onfinish = over; setTimeout(over, ms + 80);
  });
}

const still = matchMedia("(prefers-reduced-motion: reduce)");

function List({ tl, standalone = false, hideHello = false, relayoutRef }: { tl: Tl; standalone?: boolean; hideHello?: boolean; relayoutRef?: { current: () => void } }) {
  const again = useAgain(), col = useRef<HTMLDivElement>(null);
  const rows = hideHello ? tl.rows.filter((r) => r.k !== "hello") : tl.rows, n = rows.length;
  const w = useRef<{ a: number; b: number; top: number; bot: number } | null>(null);
  // Keep measurement corrections in the virtual spacer for as long as
  // it exists. Rewriting scrollTop after a timeout interrupts momentum.
  const bias = useRef(0);
  const pending = useRef<typeof w.current>(null);
  const reportAway = (on: boolean) => { if (!standalone) setAway(on); };
  /* the rows to draw, from where the reader is; before anything is laid out, the end (or around the kept row) */
  const range = () => {
    const sc = col.current && (col.current.parentElement as HTMLElement);
    if (n <= ALL) return { a: 0, b: n - 1, top: 0, bot: 0 };
    if (!sc || !sc.clientHeight) {
      if (w.current && w.current.b < n) return w.current;
      const at = tl.follow || !tl.anchor ? n - 1 : Math.max(0, rows.indexOf(tl.anchor.row));
      const a = Math.max(0, tl.follow || !tl.anchor ? n - ALL : at - 4), b = Math.min(n - 1, a + ALL - 1);
      let top = 0, bot = 0; for (let i = 0; i < a; i++) top += tall(rows[i]); for (let i = b + 1; i < n; i++) bot += tall(rows[i]);
      return { a, b, top: a ? top : 0, bot: b < n - 1 ? bot : 0 };
    }
    let total = 0;
    if (tl.follow) for (let i = 0; i < n; i++) total += tall(rows[i]);
    const view = sc.clientHeight, from = (tl.follow ? total - view - 300 : sc.scrollTop - col.current!.offsetTop - bias.current) - OVER, to = tl.follow ? Infinity : from + view + 2 * OVER;
    let a = -1, b = n - 1, y = 0, top = 0, bot = 0;
    for (let i = 0; i < n; i++) {
      const h = tall(rows[i]);
      if (a < 0 && (y + h > from || i === n - 1)) { a = i; top = y; }
      if (y >= to && a >= 0) { b = i - 1; for (let j = i; j < n; j++) bot += tall(rows[j]); break; }
      y += h;
    }
    if (b < a) b = a;
    return { a, b, top: a ? top : 0, bot: b < n - 1 ? bot : 0 };
  };
  /* The rows drawn now stay drawn while they still cover what is seen with room to spare: a new set is worked out
     only once the reader nears an edge of them. Working it out on every move made the guessed heights of rows not yet
     drawn decide it, and two sets could take turns frame after frame (the view shook between them). */
  const sum = (i: number, j: number) => { let s = 0; for (let k = i; k < j; k++) s += tall(rows[k]); return s; };
  const covered = (at: { a: number; b: number }) => {
    const c = col.current, sc = c && (c.parentElement as HTMLElement);
    if (!c || !sc || !sc.clientHeight || at.b >= n || (tl.follow && at.b !== n - 1)) return false;
    const off = n > ALL ? 1 : 0, f = c.children[off] as HTMLElement | undefined, l = c.children[off + at.b - at.a] as HTMLElement | undefined;
    if (!f || !l) return false;
    return (at.a === 0 || f.offsetTop <= sc.scrollTop - OVER / 2) && (at.b === n - 1 || l.offsetTop + l.offsetHeight >= sc.scrollTop + sc.clientHeight + OVER / 2);
  };
  // During a scroll the offscreen sums are already known. Walk from the
  // previous window instead of scanning the history twice per boundary.
  const scrollRange = (sc: HTMLElement, was: NonNullable<typeof w.current>) => {
    const from = sc.scrollTop - col.current!.offsetTop - bias.current - OVER;
    const to = from + sc.clientHeight + 2 * OVER;
    let { a, top, bot } = was;
    while (a > 0 && top > from) top -= tall(rows[--a]);
    while (a < n - 1 && top + tall(rows[a]) <= from) top += tall(rows[a++]);
    let b = a, y = top + tall(rows[a]);
    while (b < n - 1 && y < to) y += tall(rows[++b]);
    bot += b < was.b ? sum(b + 1, was.b + 1) : -sum(was.b + 1, b + 1);
    return { a, b, top: a ? top : 0, bot: b < n - 1 ? bot : 0 };
  };
  const pick = () => {
    const next = pending.current;
    pending.current = null;
    if (next && !tl.follow && next.b < n) return next;
    const was = w.current;
    if (n > ALL && was && covered(was)) return { a: was.a, b: was.b, top: sum(0, was.a), bot: sum(was.b + 1, n) };
    return range();
  };
  const cur = pick(); w.current = cur;
  if (tl.follow || (!cur.a && Math.abs(bias.current) >= 1) || cur.top + bias.current <= 0) bias.current = 0;
  const drawn = useRef<{ a: number; b: number } | null>(null);
  const first = useRef(true), firstSnap = useRef(true), tries = useRef(0), want = useRef<{ row: Row; left: number; inner?: (el: HTMLElement) => number } | null>(null);
  /* where this list last put the scroll itself (its own moves are not the reader's), and where the reader last was */
  const ours = useRef(-1), last = useRef(0), followRaf = useRef(0), scrollRaf = useRef(0), followTop = useRef(-1), userLeftAt = useRef(0);
  // offsetTop rounds to whole pixels. Markdown line boxes and the virtual
  // spacer can both be fractional, so anchor against actual rendered geometry.
  const rowTop = (el: HTMLElement, sc: HTMLElement) =>
    el.getBoundingClientRect().top - sc.getBoundingClientRect().top + sc.scrollTop;
  const anchorRow = useRef<Row | null>(null), anchorTop = useRef<number | null>(null);
  const seenColH = useRef(-1), seenScH = useRef(-1), seenMaxTop = useRef(-1), shrinkAt = useRef(0), seenSnapSeq = useRef(tl.snapSeq || 0);
  const leaveRef = useRef<() => void>(() => {});
  const stopFollow = () => {
    if (followRaf.current) {
      cancelAnimationFrame(followRaf.current);
      followRaf.current = 0;
    }
    followTop.current = -1;
  };
  /* the row at the top of what is seen, and how far down it sits: what is kept still while the chat changes around it */
  const grab = (c: HTMLElement, sc: HTMLElement, at: { a: number; b: number }) => {
    const kids = c.children, off = n > ALL ? 1 : 0, top = sc.scrollTop;
    let lo = at.a, hi = at.b, found = -1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      const el = kids[off + mid - at.a] as HTMLElement | undefined;
      if (!el) { hi = mid - 1; continue; }
      if (el.offsetTop + el.offsetHeight > top) { found = mid; hi = mid - 1; }
      else lo = mid + 1;
    }
    if (found >= 0) {
      const el = kids[off + found - at.a] as HTMLElement;
      const y = rowTop(el, sc);
      tl.anchor = { row: rows[found], dy: y - top };
      anchorRow.current = rows[found];
      anchorTop.current = y;
      return;
    }
    tl.anchor = null;
    anchorRow.current = null;
    anchorTop.current = null;
  };
  const fix = () => {
    const c = col.current, sc = c && (c.parentElement as HTMLElement);
    if (!c || !sc || !sc.clientHeight) return;
    const kids = c.children, off = n > ALL ? 1 : 0;
    /* a chat shown again: back to where the reader was in it */
    const isFirst = first.current;
    if (isFirst) {
      first.current = false;
      const at = tl.follow || !tl.anchor ? -1 : rows.indexOf(tl.anchor.row), el = at >= cur.a && at <= cur.b ? (kids[off + at - cur.a] as HTMLElement) : null;
      if (el) {
        sc.scrollTop = rowTop(el, sc) - tl.anchor!.dy;
        ours.current = sc.scrollTop;
        last.current = sc.scrollTop;
        anchorRow.current = tl.anchor!.row;
        anchorTop.current = rowTop(el, sc);
      } else {
        tl.follow = true; tl.anchor = null; anchorRow.current = null; anchorTop.current = null;
      }
    }
    /* rows no longer drawn let go of their element, so a long chat scrolled through does not keep every row's old page
       (its pictures and words) alive */
    const was = drawn.current;
    if (was) for (let i = was.a; i <= Math.min(was.b, n - 1); i++) if (i < cur.a || i > cur.b) (rows[i] as any).el = undefined;
    drawn.current = { a: cur.a, b: cur.b };
    /* measure: a row's height is the way to the top of the next one (the space between them is part of it) */
    for (let i = cur.a; i <= cur.b; i++) {
      const el = kids[off + i - cur.a] as HTMLElement | undefined, next = kids[off + i - cur.a + 1] as HTMLElement | undefined;
      if (!el) break;
      (rows[i] as any).el = el;
      if (next) rows[i].h = next.offsetTop - el.offsetTop;
      else rows[i].h = el.offsetHeight;
    }
    /* Compensate scrollTop for any mounted-anchor layout shift BEFORE pick() runs, so mounting unmeasured rows above
       the viewport while scrolling up never evaluates range() against uncompensated scrollTop. */
    if (!tl.follow && !want.current && tl.anchor) {
      const el = (tl.anchor.row as any).el as HTMLElement | undefined;
      if (el && el.parentElement === c) {
        let y = rowTop(el, sc);
        if (anchorRow.current === tl.anchor.row && anchorTop.current !== null) {
          const shift = y - anchorTop.current;
          if (shift && n > ALL) {
            const spacer = kids[0] as HTMLElement;
            const prior = spacer.getBoundingClientRect().height;
            // At the first row or with an exhausted spacer, transfer only
            // whole pixels to the scroller. Preserve subpixel text alignment.
            const move = cur.a && prior >= shift ? 0 : Math.ceil(shift - (cur.a ? 0 : prior));
            const height = prior - shift + move;
            bias.current = height - cur.top;
            spacer.style.height = height + "px";
            if (move) {
              sc.scrollTop = Math.max(0, sc.scrollTop + move);
              ours.current = last.current = sc.scrollTop;
            }
            y = rowTop(el, sc);
          } else if (Math.abs(shift) >= 1) {
            sc.scrollTop = Math.max(0, sc.scrollTop + shift);
            ours.current = last.current = sc.scrollTop;
          }
        }
        anchorRow.current = tl.anchor.row;
        anchorTop.current = y;
        tl.anchor.dy = y - sc.scrollTop;
      }
    }
    // A streaming resize changes mounted rows only. Their heights are already
    // measured above. Offscreen spacers are recomputed on list renders.
    const now = n <= ALL || covered(cur) ? cur : range();
    if ((now.a !== cur.a || now.b !== cur.b || Math.abs(now.top - cur.top) > 0.5 || Math.abs(now.bot - cur.bot) > 0.5) && tries.current++ < 8) { again(); return; }
    tries.current = 0;
    const snapFirst = isFirst || firstSnap.current;
    firstSnap.current = false;
    /* a row asked for (revealRow): put it in place once it is drawn, for the next few rounds while heights settle */
    const wanted = want.current, wel = wanted && ((wanted.row as any).el as HTMLElement | undefined);
    if (wanted && wel && wel.parentElement === c) {
      /* a place inside a tall row (a match far down an agent's turn) is brought a third of the way down the view */
      const inner = wanted.inner ? wanted.inner(wel) : 0;
      /* clear of an open drawer over the chat's top (Find, grown out of the bar's tab) */
      const pad = Math.max(REVEAL_DY, drawerReach() - sc.getBoundingClientRect().top + 16);
      sc.scrollTop = Math.max(0, wel.offsetTop - pad, wel.offsetTop + inner - Math.max(pad, sc.clientHeight / 3));
      ours.current = sc.scrollTop; last.current = sc.scrollTop;
      const wy = rowTop(wel, sc);
      tl.follow = false; tl.anchor = { row: wanted.row, dy: wy - sc.scrollTop };
      anchorRow.current = wanted.row; anchorTop.current = wy;
      seenColH.current = c.offsetHeight; seenScH.current = sc.clientHeight;
      seenMaxTop.current = Math.max(0, sc.scrollHeight - sc.clientHeight);
      if (--wanted.left <= 0) want.current = null;
      reportAway(true); return;
    }
    const maxTopNow = Math.max(0, sc.scrollHeight - sc.clientHeight);
    if (tl.follow) {
      anchorRow.current = null;
      anchorTop.current = null;
      const explicitSnap = (tl.snapSeq || 0) !== seenSnapSeq.current;
      if (explicitSnap) {
        seenSnapSeq.current = tl.snapSeq || 0;
        userLeftAt.current = 0;
        if (!standalone) unglide();
      }
      const target = maxTopNow;
      const shrankMax = seenMaxTop.current >= 0 && target < seenMaxTop.current - 0.5;
      if (shrankMax) {
        shrinkAt.current = performance.now();
        if (!gliding && sc.scrollTop >= target - 4) {
          ours.current = sc.scrollTop;
          last.current = sc.scrollTop;
        }
        if (followTop.current > sc.scrollTop) followTop.current = sc.scrollTop;
      }
      const recentUp = userLeftAt.current > 0 && performance.now() - userLeftAt.current < 300;
      if (!gliding && sc.scrollTop < last.current - 0.5 && !recentUp) {
        ours.current = sc.scrollTop;
        last.current = sc.scrollTop;
        if (followTop.current > sc.scrollTop) followTop.current = sc.scrollTop;
      }
      const rem = target - sc.scrollTop;
      if (!gliding && (rem > 0.5 || explicitSnap)) {
        if (still.matches || snapFirst || rem > sc.clientHeight * 2.5) {
          stopFollow();
          sc.scrollTop = target;
          ours.current = sc.scrollTop;
          last.current = sc.scrollTop;
        } else if (!followRaf.current) {
          followTop.current = sc.scrollTop;
          let prevFollow = 0, carry = 0;
          const tickFollow = (now: number) => {
            followRaf.current = 0;
            const dt = prevFollow && now > prevFollow ? Math.min(50, Math.max(1, now - prevFollow)) : 8.333;
            prevFollow = now;
            const elem = col.current?.parentElement as HTMLElement | null;
            if (!elem || !tl.follow || gliding) { followTop.current = -1; return; }
            const curTop = elem.scrollTop;
            const end = Math.max(0, elem.scrollHeight - elem.clientHeight);
            const curGap = Math.max(0, end - curTop);
            const grewView = seenScH.current > 0 && elem.clientHeight > seenScH.current;
            const shrank = seenMaxTop.current >= 0 && end < seenMaxTop.current - 0.5;
            if (shrank) shrinkAt.current = performance.now();
            const recentShrink = shrinkAt.current > 0 && performance.now() - shrinkAt.current < 180;
            seenMaxTop.current = end;
            if ((grewView || shrank || recentShrink) && curTop < followTop.current && curGap <= 4) {
              followTop.current = curTop;
            } else if (!grewView && followTop.current >= 0 && curTop < followTop.current - 2 && curGap >= 2) {
              leaveRef.current();
              return;
            }
            const diff = end - curTop;
            if (diff <= 1.2 || still.matches) {
              elem.scrollTop = end;
              carry = 0;
              followTop.current = -1;
              ours.current = elem.scrollTop;
              last.current = elem.scrollTop;
              return;
            }
            const scale = dt / 16.667;
            const k = 1 - Math.pow(1 - 0.32, scale);
            const delta = Math.max(1.2 * scale, diff * k) + carry;
            const whole = Math.floor(delta);
            carry = delta - whole;
            const before = elem.scrollTop;
            if (whole > 0) {
              elem.scrollTop += whole;
              if (elem.scrollTop <= before + 0.05) {
                carry = 0;
                followTop.current = -1;
                ours.current = elem.scrollTop;
                last.current = elem.scrollTop;
                return;
              }
            }
            followTop.current = elem.scrollTop;
            ours.current = elem.scrollTop;
            last.current = elem.scrollTop;
            followRaf.current = requestAnimationFrame(tickFollow);
          };
          followRaf.current = requestAnimationFrame(tickFollow);
        }
      }
    } else {
      stopFollow();
      if (sc.scrollHeight <= sc.clientHeight + 2) {
        tl.follow = true;
        tl.anchor = null;
        anchorRow.current = null;
        anchorTop.current = null;
      } else {
        const el = tl.anchor ? ((tl.anchor.row as any).el as HTMLElement | undefined) : undefined;
        if (!tl.anchor || !el || el.parentElement !== c) grab(c, sc, cur);   /* the reader jumped far (the scrollbar): the kept row is one of those now drawn */
      }
    }
    seenColH.current = c.offsetHeight;
    seenScH.current = sc.clientHeight;
    seenMaxTop.current = maxTopNow;
    reportAway(!tl.follow);
  };
  const fixRef = useRef(fix); fixRef.current = fix;
  const liveRef = useRef({ rows, n, covered, scrollRange, grab }); liveRef.current = { rows, n, covered, scrollRange, grab };
  useLayoutEffect(() => { fix(); });
  useLayoutEffect(() => {
    const c = col.current!, sc = c.parentElement as HTMLElement;
    const onChange = () => { pending.current = null; again(); };
    tl.subs.add(onChange);
    /* the reader scrolled: any move up lets go of the end at once (a wheel scrolls smoothly, a little at a time, and
       the chat must not pull it back while it grows); moving down to near the end follows it again */
    const leave = () => {
      userLeftAt.current = performance.now();
      stopFollow();
      clearPressed();
      if (tl.follow) {
        tl.follow = false;
        if (w.current) liveRef.current.grab(c, sc, w.current);
        reportAway(true);
      }
    };
    leaveRef.current = leave;
    const settleScroll = () => {
      scrollRaf.current = 0;
      if (!sc.clientHeight || !w.current) return;
      if (tl.follow) {
        tl.anchor = null;
        anchorRow.current = null;
        anchorTop.current = null;
      } else {
        liveRef.current.grab(c, sc, w.current);
      }
      // Scroll alone cannot change spacer heights. Avoid summing the entire
      // history while the existing window still covers the viewport.
      const was = w.current, live = liveRef.current;
      if (live.n <= ALL || live.covered(was)) return;
      if (!tl.follow) {
        if (sc.scrollTop <= 0) bias.current = 0;
        pending.current = live.scrollRange(sc, was);
      }
      again();
    };
    // Streaming can move the bottom between a wheel and its scroll event.
    let wheelEnd = -1, wheelUntil = 0, priorEnd = -1, priorUntil = 0;
    const onScroll = () => {
      if (!sc.clientHeight) return;
      const top = sc.scrollTop;
      const maxTop = Math.max(0, sc.scrollHeight - sc.clientHeight);
      const gap = Math.max(0, maxTop - top);
      const reachedEnd = wheelEnd >= 0 && performance.now() < wheelUntil && top >= wheelEnd - 1;
      wheelEnd = -1;
      const mine = ours.current >= 0 && Math.abs(top - ours.current) < 1;
      /* While tickFollow is actively driving scrollTop downward, stale batched scroll events from earlier rAF steps
         must not cancel follow unless scrollTop actually moved above what tickFollow wrote. Likewise ignore browser
         bottom-clamps caused by clientHeight growing (e.g. composer shrinking) or content shrinking (e.g. thinking collapsing). */
      const grewView = seenScH.current > 0 && sc.clientHeight > seenScH.current;
      const shrankMax = seenMaxTop.current >= 0 && maxTop < seenMaxTop.current - 0.5;
      if (shrankMax) shrinkAt.current = performance.now();
      const recentShrink = shrinkAt.current > 0 && performance.now() - shrinkAt.current < 180;
      const recentUp = userLeftAt.current > 0 && performance.now() - userLeftAt.current < 300;
      const bottomClamp = tl.follow && !recentUp && (gap <= 2 || ((grewView || shrankMax || recentShrink) && gap <= 4));
      if (followRaf.current) {
        ours.current = -1;
        if (bottomClamp) {
          if (followTop.current > top) followTop.current = top;
        } else if (followTop.current >= 0 && top < followTop.current - 2 && gap >= 2) {
          leave();
        }
      } else if (mine || bottomClamp) {
        ours.current = -1;
      } else {
        ours.current = -1;
        if (top < last.current - 0.1) {
          stopFollow();
          if (gap >= 2 || !tl.follow) { clearPressed(); tl.follow = false; }
        } else if (top > last.current + 0.1 && (gap <= 1 || reachedEnd) && !recentUp) {
          tl.follow = true;
          if (gap > 1) again();
        }
      }
      last.current = top;
      seenMaxTop.current = maxTop;
      if (tl.follow) {
        tl.anchor = null;
        anchorRow.current = null;
        anchorTop.current = null;
      }
      reportAway(!tl.follow);
      if (!scrollRaf.current) scrollRaf.current = requestAnimationFrame(settleScroll);
    };
    /* the reader's own scroll stops a run to the end at once */
    const onWheel = (e: WheelEvent) => {
      if (e.ctrlKey || e.metaKey || !e.deltaY) return;
      want.current = null;
      wheelEnd = e.deltaY > 0 && !tl.follow ? sc.scrollHeight - sc.clientHeight : -1;
      // The compositor may already have landed on the previous frame's end
      // before dispatching the wheel event to the main thread.
      if (wheelEnd >= 0 && performance.now() < priorUntil && Math.abs(sc.scrollTop - priorEnd) <= 1 && sc.scrollTop > last.current) wheelEnd = priorEnd;
      wheelUntil = performance.now() + 100;
      if (e.deltaY < 0) {
        if (sc.scrollTop > 0 || sc.scrollHeight > sc.clientHeight + 2) leave();
        if (!standalone) unglide();
      } else if (e.deltaY > 0) {
        userLeftAt.current = 0;
        if (!standalone) unglide();
        // Trackpad momentum can reverse by a few pixels while reading.
        // Resume only at the actual bottom (allow fractional rounding).
        if (!tl.follow && sc.scrollHeight - sc.scrollTop - sc.clientHeight <= 1) {
          tl.follow = true;
          tl.anchor = null;
          anchorRow.current = null;
          anchorTop.current = null;
          reportAway(false);
        }
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if ((e.target as HTMLElement | null)?.closest?.("textarea,input,[contenteditable]")) return;
      if (["PageUp", "ArrowUp", "Home"].includes(e.key) || (e.key === " " && e.shiftKey)) leave();
      else if (["PageDown", "ArrowDown", "End"].includes(e.key)) userLeftAt.current = 0;
    };
    /* a press on the scrollbar (works for macOS overlay scrollbars even when target is a child near the edge) */
    const onDown = (e: PointerEvent) => {
      const r = sc.getBoundingClientRect();
      if (e.clientX >= r.right - 18 && !(e.target as HTMLElement | null)?.closest?.("button,a,input,textarea")) leave();
    };
    sc.addEventListener("scroll", onScroll, { passive: true });
    sc.addEventListener("wheel", onWheel, { passive: true });
    sc.addEventListener("keydown", onKey);
    sc.addEventListener("pointerdown", onDown);
    const ro = new ResizeObserver(() => {
      if (c.offsetHeight === seenColH.current && sc.clientHeight === seenScH.current) return;
      if (!tl.follow && seenMaxTop.current >= 0 && sc.scrollHeight - sc.clientHeight > seenMaxTop.current) {
        priorEnd = seenMaxTop.current;
        priorUntil = performance.now() + 80;
      }
      fixRef.current();
    });
    ro.observe(c); ro.observe(sc);
    let remainder = 0;
    scrollCtls.set(sc, {
      reveal: (row, inner) => {
        const curRows = liveRef.current.rows;
        const i = curRows.indexOf(row);
        if (i < 0) return;
        stopFollow(); if (!standalone) unglide(); tl.follow = false;
        let y = 0; for (let k = 0; k < i; k++) y += tall(curRows[k]);
        const el = (row as any).el as HTMLElement | undefined;
        sc.scrollTop = Math.max(0, (el && el.parentElement === c ? el.offsetTop : c.offsetTop + y + bias.current) - REVEAL_DY); ours.current = sc.scrollTop; last.current = sc.scrollTop;
        want.current = { row, left: 3, inner };
        again();
      },
      wheel: (e) => {
        onWheel(e);
        const unit = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? sc.clientHeight : 1;
        const delta = e.deltaY * unit + remainder;
        remainder = delta - Math.trunc(delta);
        sc.scrollTop += Math.trunc(delta);
      },
      pinBottom: () => {
        userLeftAt.current = 0;
        stopFollow();
        if (!standalone) unglide();
        tl.follow = true;
        tl.anchor = null;
        const maxTop = Math.max(0, sc.scrollHeight - sc.clientHeight);
        sc.scrollTop = maxTop;
        ours.current = sc.scrollTop;
        last.current = sc.scrollTop;
        seenMaxTop.current = maxTop;
        reportAway(false);
      },
      nudgeBy: (dy: number) => {
        stopFollow();
        const maxTop = Math.max(0, sc.scrollHeight - sc.clientHeight);
        sc.scrollTop = Math.min(maxTop, sc.scrollTop + dy);
        ours.current = sc.scrollTop;
        last.current = sc.scrollTop;
        seenMaxTop.current = maxTop;
        if (!tl.follow && w.current) liveRef.current.grab(c, sc, w.current);
      },
      syncBottom: () => {
        if (tl.follow) {
          stopFollow();
          const end = Math.max(0, sc.scrollHeight - sc.clientHeight);
          sc.scrollTop = end;
          ours.current = sc.scrollTop;
          last.current = sc.scrollTop;
          seenMaxTop.current = end;
          reportAway(false);
        }
      },
    });
    if (relayoutRef) relayoutRef.current = () => fixRef.current();
    if (!standalone) {
      relayout = () => fixRef.current();
      away.go = () => { userLeftAt.current = 0; stopFollow(); glide(sc, c, () => { tl.follow = true; tl.anchor = null; again(); }); };
    }
    return () => {
      if (!tl.follow && sc.clientHeight && w.current) liveRef.current.grab(c, sc, w.current);
      stopFollow();
      if (scrollRaf.current) { cancelAnimationFrame(scrollRaf.current); scrollRaf.current = 0; }
      if (!standalone) unglide();
      tl.subs.delete(onChange);
      sc.removeEventListener("scroll", onScroll);
      sc.removeEventListener("wheel", onWheel);
      sc.removeEventListener("keydown", onKey);
      sc.removeEventListener("pointerdown", onDown);
      scrollCtls.delete(sc);
      ro.disconnect();
      for (let i = 0; i < tl.rows.length; i++) (tl.rows[i] as any).el = undefined;
      if (relayoutRef) relayoutRef.current = () => {};
      if (!standalone) { relayout = () => {}; setAway(false); }
    };
  }, [tl, standalone]);
  const out = [];
  for (let i = cur.a; i <= cur.b; i++) if (rows[i]) out.push(<RowView key={rows[i].id} row={rows[i]} />);
  return (
    <div class="col" ref={col}>
      {n > ALL && <div key="top" aria-hidden="true" style={{ height: (cur.top + bias.current) + "px" }} />}
      {out}
      {cur.b < n - 1 && <div key="bot" aria-hidden="true" style={{ height: cur.bot + "px" }} />}
    </div>
  );
}

/* The list is drawn again only by its own chat's changes (`tl.subs`, a row added or gone) and its own measuring,
   not each time anything else on the page is drawn (a key typed in the message box): drawing it again measured
   every row shown, a forced layout per key in a long chat. */
const KeptList = keep(
  List,
  (
    a: { tl: Tl; standalone?: boolean; hideHello?: boolean; relayoutRef?: { current: () => void } },
    b: { tl: Tl; standalone?: boolean; hideHello?: boolean; relayoutRef?: { current: () => void } }
  ) => a.tl === b.tl && a.standalone === b.standalone && a.hideHello === b.hideHello
);

export function Timeline() {
  useTick();
  const tl = frontTl(), p = H.agents.get(H.current);
  /* the frame stays still round the scrolling box */
  return <div class="scroll-frame"><div class="scroll" id="scroll">{tl && <KeptList key={tl.id} tl={tl} />}</div><SelectionBar p={p} /></div>;
}

/* Reusable chat timeline for secondary chat surfaces (e.g. the Agent Panel) using the exact same virtualized rows,
   NowLine atom, and scroll-follow without touching the main chat's global handlers. */
export function ChatTimeline({
  tl,
  empty,
  banner,
  relayoutRef,
  scrollId,
}: {
  scrollId?: string;
  tl: Tl | null;
  empty?: any;
  banner?: any;
  relayoutRef?: { current: () => void };
}) {
  const hasVisible = !!tl && tl.rows.some((r) => r.k !== "hello");
  return (
    <div class="scroll-frame">
      <div class="scroll" id={scrollId}>
        {banner}
        {hasVisible && tl ? <KeptList key={tl.id} tl={tl} standalone hideHello relayoutRef={relayoutRef} /> : empty}
      </div>
    </div>
  );
}

/* the way back to the end of a chat the reader has scrolled up in: it grows out of the chat bar's tab (Head.tsx), the
   one place things come out of. `useLatest`: whether it shows now; pressed, it goes at once while the chat runs down to
   its end (and comes back should that be stopped, the reader scrolling up again) */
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
