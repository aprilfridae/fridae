import { Coffee } from "../ui/Coffee";
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { api } from "../api";
import { H } from "./host";
import { C, composerId, fit } from "./compose";
import { poke } from "./chatStore";
import { md } from "./md";
import { wireChips } from "./appTools";
import { Sprout } from "./Sprout";

type Item = { bid: string; question: string; state: "asking" | "done" | "failed"; answer?: string; error?: string; quote?: string };
export type BtwQuoteSource = { range?: Range | null; rowKey?: string };
export type BtwState = { open: boolean; items: Item[]; draftQuote?: string; draftRowKey?: string; draftRange?: Range; savedMainDraft?: string };

const of = (p: any): BtwState => (p.btw ||= { open: false, items: [] });

const BTW_HL_NAME = "btw-quote";
let fallbackMarks: HTMLElement[] = [];

function clearBtwHighlight() {
  try {
    const hl = typeof CSS !== "undefined" ? (CSS as any).highlights : null;
    if (hl && typeof hl.delete === "function") hl.delete(BTW_HL_NAME);
  } catch {}
  if (fallbackMarks.length) {
    const parents = new Set<Node>();
    for (const mark of fallbackMarks) {
      const parent = mark.parentNode;
      if (!parent) continue;
      while (mark.firstChild) parent.insertBefore(mark.firstChild, mark);
      parent.removeChild(mark);
      parents.add(parent);
    }
    fallbackMarks = [];
    for (const parent of parents) {
      try { (parent as Element).normalize?.(); } catch {}
    }
  }
}

function findTextRangeInRow(rowKey: string | undefined, quote: string): Range | null {
  if (!rowKey || !quote || typeof document === "undefined") return null;
  const sc = document.getElementById("scroll");
  if (!sc) return null;
  let row: HTMLElement | null = null;
  for (const el of Array.from(sc.querySelectorAll<HTMLElement>("[data-row-key]"))) {
    if (el.dataset.rowKey === rowKey) { row = el; break; }
  }
  const prose = row?.querySelector(".prose");
  if (!prose) return null;
  const walker = document.createTreeWalker(prose, NodeFilter.SHOW_TEXT);
  const nodes: { node: Text; start: number; end: number }[] = [];
  let combined = "";
  let cur: Node | null;
  while ((cur = walker.nextNode())) {
    const txt = cur as Text;
    const v = txt.nodeValue || "";
    if (!v) continue;
    const start = combined.length;
    combined += v;
    nodes.push({ node: txt, start, end: combined.length });
  }
  const needle = quote.trim();
  let idx = combined.indexOf(needle);
  let matchLen = needle.length;
  if (idx < 0) {
    const normMap: number[] = [];
    let norm = "";
    let prevWs = false;
    for (let i = 0; i < combined.length; i++) {
      const ws = /\s/.test(combined[i]);
      if (ws) {
        if (!prevWs && norm.length) { norm += " "; normMap.push(i); }
        prevWs = true;
      } else {
        norm += combined[i];
        normMap.push(i);
        prevWs = false;
      }
    }
    const normNeedle = needle.replace(/\s+/g, " ");
    const nIdx = norm.indexOf(normNeedle);
    if (nIdx < 0) return null;
    idx = normMap[nIdx];
    const endRaw = normMap[nIdx + normNeedle.length - 1];
    matchLen = endRaw - idx + 1;
  }
  const endIdx = idx + matchLen;
  const startEntry = nodes.find((n) => idx >= n.start && idx < n.end);
  const endEntry = nodes.find((n) => endIdx > n.start && endIdx <= n.end);
  if (!startEntry || !endEntry) return null;
  const r = document.createRange();
  r.setStart(startEntry.node, idx - startEntry.start);
  r.setEnd(endEntry.node, endIdx - endEntry.start);
  return r;
}

function wrapRangeFallback(range: Range) {
  const root = range.commonAncestorContainer.nodeType === 1
    ? range.commonAncestorContainer
    : range.commonAncestorContainer.parentNode;
  if (!root || typeof document === "undefined") return;
  const targets: { node: Text; from: number; to: number }[] = [];
  if (range.startContainer.nodeType === 3 && range.startContainer === range.endContainer) {
    if (range.endOffset > range.startOffset) {
      targets.push({ node: range.startContainer as Text, from: range.startOffset, to: range.endOffset });
    }
  } else {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    let cur: Node | null;
    while ((cur = walker.nextNode())) {
      const txt = cur as Text;
      if (!range.intersectsNode(txt)) continue;
      const len = (txt.nodeValue || "").length;
      if (!len) continue;
      const from = txt === range.startContainer ? range.startOffset : 0;
      const to = txt === range.endContainer ? range.endOffset : len;
      if (to > from) targets.push({ node: txt, from, to });
    }
  }
  for (const { node, from, to } of targets) {
    try {
      const part = document.createRange();
      part.setStart(node, from);
      part.setEnd(node, to);
      const mark = document.createElement("mark");
      mark.className = "btw-hl";
      mark.dataset.btwHl = "1";
      part.surroundContents(mark);
      fallbackMarks.push(mark);
    } catch {}
  }
}

function syncBtwHighlight(b: BtwState | undefined, active: boolean) {
  clearBtwHighlight();
  if (!active || !b?.draftQuote || typeof document === "undefined") return;
  let range: Range | null = null;
  if (b.draftRange && b.draftRange.startContainer?.isConnected && b.draftRange.endContainer?.isConnected) {
    try { range = b.draftRange.cloneRange(); } catch {}
  }
  if (!range) {
    range = findTextRangeInRow(b.draftRowKey, b.draftQuote);
    if (range) b.draftRange = range.cloneRange();
  }
  if (!range || range.collapsed) return;
  const hl = typeof CSS !== "undefined" ? (CSS as any).highlights : null;
  const HighlightCtor = typeof globalThis !== "undefined" ? (globalThis as any).Highlight : null;
  if (hl && typeof hl.set === "function" && typeof HighlightCtor === "function") {
    try {
      hl.set(BTW_HL_NAME, new HighlightCtor(range));
      return;
    } catch {}
  }
  wrapRangeFallback(range);
}

function focusComposerBox(tries = 4) {
  requestAnimationFrame(() => {
    const el = C.box || (document.getElementById("box") as HTMLTextAreaElement | null);
    if (el) {
      el.focus();
      try { el.setSelectionRange(el.value.length, el.value.length); } catch {}
    } else if (tries > 1) focusComposerBox(tries - 1);
  });
}

function stashMainDraft(p: any, b: BtwState) {
  if (H.agents.get(composerId()) !== p || !C.box) return;
  const val = C.box.value;
  if (!val) return;
  if (/^\/btw\s*$/i.test(val)) {
    C.box.value = "";
    fit();
    return;
  }
  if (!b.open && b.savedMainDraft === undefined) {
    b.savedMainDraft = val;
    C.box.value = "";
    fit();
  }
}

export function btwEvent(p: any, e: any, live = false) {
  const b = of(p), at = b.items.findIndex((x) => x.bid === e.bid);
  if (at < 0) {
    if (e.state !== "asking") return;
    b.items.push({
      bid: e.bid,
      question: e.question || "",
      state: "asking",
      ...(typeof e.quote === "string" && e.quote.trim() ? { quote: e.quote } : {}),
    });
    if (live && p.id === composerId()) b.open = true;
  } else {
    b.items[at] = { ...b.items[at], state: e.state, answer: e.answer, error: e.error };
  }
}

export function openBtw(p: any) {
  if (!p) return false;
  const b = of(p);
  stashMainDraft(p, b);
  if (!b.open) { b.open = true; poke(); }
  focusComposerBox();
  return true;
}

export function openBtwWithQuote(p: any, quote: string, source?: BtwQuoteSource) {
  if (!p) return false;
  const b = of(p);
  const clean = String(quote || "").trim().slice(0, 4000);
  if (!clean) return false;
  stashMainDraft(p, b);
  b.draftQuote = clean;
  b.draftRowKey = source?.rowKey;
  b.draftRange = source?.range ? source.range.cloneRange() : undefined;
  b.open = true;
  syncBtwHighlight(b, true);
  poke();
  focusComposerBox();
  return true;
}

export function submitBtwFromComposer(p: any, rawText: string, onRestore?: (question: string) => void): boolean {
  if (!p?.btw?.open) return false;
  const b = of(p);
  const q = rawText.replace(/^\/btw(?:\s+|$)/i, "").trim();
  if (!q) return false;
  const quote = b.draftQuote, rowKey = b.draftRowKey, range = b.draftRange;
  b.draftQuote = undefined;
  b.draftRowKey = undefined;
  b.draftRange = undefined;
  clearBtwHighlight();
  const restore = (again: string) => {
    b.open = true;
    b.draftQuote = quote;
    b.draftRowKey = rowKey;
    b.draftRange = range;
    syncBtwHighlight(b, true);
    onRestore?.(again);
    poke();
    focusComposerBox();
  };
  askBtw(p, q, restore, quote);
  return true;
}

export function askBtw(p: any, question: string, again?: (question: string) => void, quote?: string) {
  const b = of(p);
  b.open = true; poke();
  if (!question) return;
  const cleanQuote = quote && quote.trim() ? quote.trim().slice(0, 4000) : "";
  const failed = (why?: string) => {
    if (!b.items.length && b.open) { b.open = false; poke(); }
    H.say(why || "The side question couldn't be asked.");
    again?.(question);
  };
  api("/api/btw", { agent: p.id, question, ...(cleanQuote ? { quote: cleanQuote } : {}) }).then((r) => { if (!r?.ok) failed(typeof r?.error === "string" ? r.error : ""); }, () => failed());
}

export function closeBtw(p: any) {
  if (!p?.btw?.open) return false;
  const b = p.btw as BtwState;
  b.open = false;
  b.draftQuote = undefined;
  b.draftRowKey = undefined;
  b.draftRange = undefined;
  clearBtwHighlight();
  const saved = b.savedMainDraft;
  b.savedMainDraft = undefined;
  if (H.agents.get(composerId()) === p && C.box) {
    if (saved && (!C.box.value.trim() || /^\/btw\s*$/i.test(C.box.value))) {
      C.box.value = saved;
      fit();
    } else if (/^\/btw\s*$/i.test(C.box.value)) {
      C.box.value = "";
      fit();
    } else poke();
  } else poke();
  return true;
}

export function closeAllBtw() {
  let closed = false;
  for (const p of H.agents.values()) if (closeBtw(p)) closed = true;
  return closed;
}

function Answer({ text, from }: { text: string; from: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const cleaned = String(text || "")
    .replace(/^[ \t]*<!--\s*GOAL_(?:COMPLETE|CANCELLED)\s*-->[ \t]*(?:\r?\n|$)/gim, "")
    .replace(/[ \t]*<!--\s*GOAL_(?:COMPLETE|CANCELLED)\s*-->[ \t]*/gi, "")
    .trimEnd();
  useLayoutEffect(() => { ref.current!.innerHTML = md(cleaned); wireChips(ref.current!, from); }, [cleaned, from]);
  return <div class="btw-a md" ref={ref} />;
}

function quoteBlockquote(text: string): string {
  return String(text || "").trim().split(/\r?\n/).map((line) => (line.trim() ? `> ${line.trimEnd()}` : ">")).join("\n");
}

function addAnswerToChat(p: any, item: Item) {
  const box = C.box || (document.getElementById("box") as HTMLTextAreaElement | null);
  const answer = String(item.answer || "").trim();
  if (!box || !answer) return;
  const b = p?.btw as BtwState | undefined;
  const base = (b?.savedMainDraft && !box.value.trim()) ? b.savedMainDraft : box.value;
  if (b) b.savedMainDraft = undefined;
  const parts: string[] = [];
  if (item.quote?.trim()) parts.push(quoteBlockquote(item.quote));
  if (item.question?.trim()) parts.push(`Side question: ${item.question.trim()}`);
  parts.push(answer);
  const addition = parts.join("\n\n");
  box.value = base.trim() ? base.replace(/\s+$/, "") + "\n\n" + addition : addition;
  fit();
  closeBtw(p);
  box.focus();
  try { box.setSelectionRange(box.value.length, box.value.length); } catch {}
}

export function BtwCard({ p, hide }: { p: any; hide: boolean }) {
  const list = useRef<HTMLDivElement>(null);
  const b: BtwState = p?.btw || { open: false, items: [] };
  const armed = !!p && b.open, open = armed && !hide;

  useEffect(() => {
    syncBtwHighlight(b, open);
    return () => { if (open) clearBtwHighlight(); };
  }, [open, b.draftQuote, b.draftRowKey, b.draftRange, p?.id]);

  useEffect(() => { if (open && list.current) list.current.scrollTop = list.current.scrollHeight; }, [open, b.items.length, b.items.map((x) => x.state).join()]);

  useEffect(() => {
    if (!armed) return;
    const away = (ev: MouseEvent) => {
      const path = ev.composedPath();
      if (path.some((n: any) => n?.classList?.contains?.("sel-bar"))) return;
      const c = document.querySelector(".composer");
      if (c && !path.includes(c)) closeBtw(p);
    };
    document.addEventListener("mousedown", away, true);
    return () => document.removeEventListener("mousedown", away, true);
  }, [armed, p?.id]);

  useEffect(() => {
    if (!open) return;
    const esc = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape" || ev.isComposing || ev.defaultPrevented) return;
      const cl = document.body.classList, t = ev.target as Element | null, c = document.querySelector(".composer");
      if (cl.contains("setup") || cl.contains("usage") || cl.contains("pd-open")) return;
      if (C.pop || document.querySelector("#slash-wrap.on .slash, .menu.on")) return;
      if (t?.closest?.("input, select, [contenteditable]") && !c?.contains(t)) return;
      if (closeBtw(p)) { ev.preventDefault(); ev.stopPropagation(); }
    };
    document.addEventListener("keydown", esc, true);
    return () => document.removeEventListener("keydown", esc, true);
  }, [open, p?.id]);

  return (
    <Sprout open={open} id="btw-wrap" cls="btw">
      <div class="btw-card" role="region" aria-label="Side questions">
        <div class="btw-head">
          <span class="btw-title">By the way</span>
          <span class="btw-sub">Answered aside. The work goes on, and none of this joins the chat.</span>
          {b.items.length > 0 && <button class="linkish" id="btw-clear" onClick={() => { b.items = []; closeBtw(p); }}>Clear</button>}
          <button class="btw-x" id="btw-close" aria-label="Close side questions" title="Close" onClick={() => closeBtw(p)}><svg width="10" height="10" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M1.5 1.5l6 6M7.5 1.5l-6 6" /></svg></button>
        </div>
        <div class="btw-list" ref={list}>
          {b.items.length === 0 ? (
            <div class="btw-empty">
              {b.draftQuote
                ? "Ask about the highlighted text in the message box below."
                : "Type your side question in the message box below."}
            </div>
          ) : b.items.map((x) => (
            <div class="btw-item" key={x.bid}>
              {x.quote && <blockquote class="btw-quote" title={x.quote}>{x.quote}</blockquote>}
              <div class="btw-q">{x.question}</div>
              {x.state === "asking" && <div class="btw-a wait">Thinking<span class="dots" /></div>}
              {x.state === "done" && <>
                <Answer text={x.answer || ""} from={p.id} />
                {!!String(x.answer || "").trim() && (
                  <div class="btw-acts">
                    <button type="button" class="linkish btw-add" title="Put this answer in the message box to carry on with it" onClick={() => addAnswerToChat(p, x)}>Add to chat</button>
                  </div>
                )}
              </>}
              {x.state === "failed" && <Coffee icon="side" title="No reply this time" body="Try asking your side question again." raw={x.error} />}
            </div>
          ))}
        </div>
      </div>
    </Sprout>
  );
}
