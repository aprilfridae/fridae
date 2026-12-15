import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { H } from "./host";
import { C } from "./compose";
import { poke } from "./chatStore";
import { addQuote } from "./quotes";
import { openBtwWithQuote } from "./Btw";
import "./selectionBar.css";

type Picked = { text: string; rowKey?: string; col: HTMLElement; range: Range; canAsk: boolean };

const elementOf = (node: Node | null): Element | null => {
  if (!node) return null;
  return node.nodeType === 1 ? (node as Element) : node.parentElement;
};

/** The assistant prose block a selection endpoint belongs to, if any (never the user's bubble, composer or side card). */
function proseOf(node: Node | null): HTMLElement | null {
  const el = elementOf(node);
  if (!el) return null;
  if (el.closest(".composer, .btw-card, .you, .sel-bar")) return null;
  const prose = el.closest(".prose");
  if (!(prose instanceof HTMLElement)) return null;
  if (!prose.closest("#scroll")) return null;
  return prose;
}

/** First non-empty visual line rect of a selection range (where the selection starts). */
function startRectOf(range: Range): DOMRect | null {
  const rects = Array.from(range.getClientRects()).filter((r) => r.width > 0 || r.height > 0);
  if (rects.length) return rects[0];
  const rect = range.getBoundingClientRect();
  return rect && (rect.width || rect.height) ? rect : null;
}

function pickSelection(canAsk: boolean): Picked | null {
  if (typeof window === "undefined") return null;
  const sel = window.getSelection();
  if (!sel || sel.isCollapsed || sel.rangeCount === 0) return null;
  const text = sel.toString().replace(/\r\n/g, "\n").trim();
  if (text.length < 2) return null;
  const anchor = proseOf(sel.anchorNode), focus = proseOf(sel.focusNode);
  if (!anchor || !focus) return null;
  const range = sel.getRangeAt(0);
  if (!startRectOf(range)) return null;
  const row = anchor.closest("[data-row-key]") || focus.closest("[data-row-key]");
  const col = (anchor.closest(".col") as HTMLElement | null) || anchor;
  return {
    text: text.slice(0, 4000),
    ...(row instanceof HTMLElement && row.dataset.rowKey ? { rowKey: row.dataset.rowKey } : {}),
    col,
    range: range.cloneRange(),
    canAsk,
  };
}

export function jumpToQuoteSource(rowKey?: string) {
  if (!rowKey) return;
  const sc = document.getElementById("scroll");
  if (!sc) return;
  let el: HTMLElement | null = null;
  for (const row of Array.from(sc.querySelectorAll<HTMLElement>("[data-row-key]"))) {
    if (row.dataset.rowKey === rowKey) { el = row; break; }
  }
  if (!el) return;
  const sr = sc.getBoundingClientRect(), er = el.getBoundingClientRect();
  const target = sc.scrollTop + (er.top - sr.top) - (sc.clientHeight - er.height) / 2;
  const smooth = !matchMedia("(prefers-reduced-motion: reduce)").matches;
  try { sc.scrollTo({ top: Math.max(0, target), behavior: smooth ? "smooth" : "auto" }); }
  catch { sc.scrollTop = Math.max(0, target); }
  el.classList.remove("quote-flash");
  void el.offsetWidth;
  el.classList.add("quote-flash");
  window.setTimeout(() => el?.classList.remove("quote-flash"), 1400);
}

const QUOTE_ICON = (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M3.2 8.6c0-2.5 1.3-4.1 3.6-4.8M3.2 8.6h3.2V12H3.2V8.6ZM9.2 8.6c0-2.5 1.3-4.1 3.6-4.8M9.2 8.6h3.2V12H9.2V8.6Z" />
  </svg>
);
const SIDE_ICON = (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M3 4.6a1.6 1.6 0 0 1 1.6-1.6h6.8A1.6 1.6 0 0 1 13 4.6v4.2a1.6 1.6 0 0 1-1.6 1.6H7.2L4.2 13v-2.6A1.6 1.6 0 0 1 3 8.8V4.6Z" />
    <path d="M6 5.8h4M6 8h2.6" />
  </svg>
);

export function SelectionBar({ p }: { p?: any }) {
  const [shown, setShown] = useState<Picked | null>(null);
  const [leaving, setLeaving] = useState(false);
  const [enterId, setEnterId] = useState(0);
  const [hoverIdx, setHoverIdx] = useState<number | null>(null);
  const [lastIdx, setLastIdx] = useState(0);
  const barRef = useRef<HTMLDivElement>(null);
  const shownRef = useRef<Picked | null>(null);
  shownRef.current = shown;
  const pRef = useRef(p);
  pRef.current = p;
  const helper = !!(p && typeof H.isHelper === "function" && H.isHelper(p));
  const helperRef = useRef(helper);
  helperRef.current = helper;
  const canAsk = !!p?.started && !helper;
  const canAskRef = useRef(canAsk);
  canAskRef.current = canAsk;
  const leaveTimer = useRef(0), raf = useRef(0), scrollRaf = useRef(0);
  const leavingRef = useRef(false);
  const draggingRef = useRef(false);

  const hide = (immediate = false) => {
    if (raf.current) { cancelAnimationFrame(raf.current); raf.current = 0; }
    if (scrollRaf.current) { cancelAnimationFrame(scrollRaf.current); scrollRaf.current = 0; }
    if (leaveTimer.current) { clearTimeout(leaveTimer.current); leaveTimer.current = 0; }
    setHoverIdx(null);
    if (immediate) {
      leavingRef.current = false;
      setLeaving(false);
      setShown(null);
      return;
    }
    if (leavingRef.current || !shownRef.current) return;
    leavingRef.current = true;
    setLeaving(true);
    leaveTimer.current = window.setTimeout(() => {
      leaveTimer.current = 0;
      leavingRef.current = false;
      setLeaving(false);
      setShown(null);
    }, 150);
  };

  const show = (picked: Picked) => {
    const fresh = !shownRef.current || leavingRef.current;
    if (leaveTimer.current) { clearTimeout(leaveTimer.current); leaveTimer.current = 0; }
    leavingRef.current = false;
    setLeaving(false);
    if (fresh) {
      setHoverIdx(null);
      setLastIdx(0);
      setEnterId((n) => n + 1);
    }
    setShown(picked);
  };

  /** Anchors the vertical rail in the left margin aligned with the start line of the selection. */
  const place = (el: HTMLDivElement, picked: Picked): boolean => {
    const start = startRectOf(picked.range);
    const sc = document.getElementById("scroll");
    if (!start || !sc || !picked.col.isConnected) return false;
    const sr = sc.getBoundingClientRect();
    const colRect = picked.col.getBoundingClientRect();
    if (start.bottom < sr.top + 6 || start.top > sr.bottom - 6) return false;

    const bw = el.offsetWidth || 34;
    const bh = el.offsetHeight || 65;
    const gap = 12;
    const minLeft = sr.left + 8;
    const left = Math.max(minLeft, colRect.left - bw - gap);
    const minTop = Math.max(56, sr.top + 8);
    const maxTop = Math.min(window.innerHeight - bh - 12, sr.bottom - bh - 8);
    const top = Math.max(minTop, Math.min(maxTop, start.top - 3));

    el.style.left = Math.round(left) + "px";
    el.style.top = Math.round(top) + "px";
    return true;
  };

  useEffect(() => {
    if (typeof document === "undefined") return;
    const schedule = () => {
      if (raf.current) return;
      raf.current = requestAnimationFrame(() => {
        raf.current = 0;
        if (helperRef.current) { hide(); return; }
        const picked = pickSelection(canAskRef.current);
        if (picked) show(picked);
        else hide();
      });
    };
    const onMouseDown = (e: MouseEvent) => {
      if (e.button !== 0) return;
      const target = e.target instanceof Element ? e.target : null;
      if (target?.closest(".sel-bar")) return;
      if (target?.closest("#scroll")) {
        draggingRef.current = true;
        if (shownRef.current) hide();
      }
    };
    const onMouseUp = () => {
      draggingRef.current = false;
      schedule();
    };
    const onSelectionChange = () => {
      if (draggingRef.current) return;
      schedule();
    };
    const syncPosition = () => {
      if (scrollRaf.current || !shownRef.current || leavingRef.current) return;
      scrollRaf.current = requestAnimationFrame(() => {
        scrollRaf.current = 0;
        const el = barRef.current, cur = shownRef.current;
        if (!el || !cur) return;
        if (!place(el, cur)) hide();
      });
    };
    document.addEventListener("mousedown", onMouseDown, true);
    window.addEventListener("mouseup", onMouseUp, true);
    document.addEventListener("keyup", schedule, true);
    document.addEventListener("selectionchange", onSelectionChange);
    window.addEventListener("resize", syncPosition);
    const sc = document.getElementById("scroll");
    sc?.addEventListener("scroll", syncPosition, { passive: true });
    return () => {
      if (raf.current) { cancelAnimationFrame(raf.current); raf.current = 0; }
      if (scrollRaf.current) { cancelAnimationFrame(scrollRaf.current); scrollRaf.current = 0; }
      if (leaveTimer.current) { clearTimeout(leaveTimer.current); leaveTimer.current = 0; }
      document.removeEventListener("mousedown", onMouseDown, true);
      window.removeEventListener("mouseup", onMouseUp, true);
      document.removeEventListener("keyup", schedule, true);
      document.removeEventListener("selectionchange", onSelectionChange);
      window.removeEventListener("resize", syncPosition);
      sc?.removeEventListener("scroll", syncPosition);
    };
  }, []);

  useLayoutEffect(() => {
    const el = barRef.current;
    if (!el || !shown) return;
    if (!place(el, shown)) hide(true);
  }, [shown, canAsk, enterId]);

  if (!shown) return null;

  const clearBrowserSelection = () => {
    try { window.getSelection()?.removeAllRanges(); } catch {}
  };
  const quoteSelection = () => {
    addQuote(shown.text, shown.rowKey);
    clearBrowserSelection();
    const box = C.box || (document.getElementById("box") as HTMLTextAreaElement | null);
    box?.focus();
    poke();
    hide();
  };
  const askSelection = () => {
    const curP = pRef.current;
    if (!curP) return;
    openBtwWithQuote(curP, shown.text, { range: shown.range, rowKey: shown.rowKey });
    clearBrowserSelection();
    hide();
  };

  const showSide = shown.canAsk && canAsk;
  const activeIdx = hoverIdx !== null ? (showSide ? hoverIdx : 0) : (showSide ? lastIdx : 0);
  const hoverAt = (idx: number) => { setLastIdx(idx); setHoverIdx(idx); };

  return (
    <div
      key={enterId}
      ref={barRef}
      class={"sel-bar" + (leaving ? " leaving" : "")}
      role="toolbar"
      aria-orientation="vertical"
      aria-label="Selection actions"
      onMouseLeave={() => setHoverIdx(null)}
    >
      <span
        class={"sel-hi" + (hoverIdx !== null ? " on" : "")}
        aria-hidden="true"
        style={{ transform: `translate3d(0, ${activeIdx * 31}px, 0)` }}
      />
      <button
        type="button"
        class={"sel-btn" + (hoverIdx === 0 ? " hot" : "")}
        aria-label="Quote"
        onMouseEnter={() => hoverAt(0)}
        onFocus={() => hoverAt(0)}
        onBlur={() => setHoverIdx(null)}
        onMouseDown={(e) => e.preventDefault()}
        onClick={quoteSelection}
      >
        {QUOTE_ICON}
      </button>
      {showSide && <span class="sel-sep" aria-hidden="true" />}
      {showSide && (
        <button
          type="button"
          class={"sel-btn" + (hoverIdx === 1 ? " hot" : "")}
          aria-label="Ask in side chat"
          onMouseEnter={() => hoverAt(1)}
          onFocus={() => hoverAt(1)}
          onBlur={() => setHoverIdx(null)}
          onMouseDown={(e) => e.preventDefault()}
          onClick={askSelection}
        >
          {SIDE_ICON}
        </button>
      )}
    </div>
  );
}
