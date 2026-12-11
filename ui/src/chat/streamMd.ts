import { closeFenceRe, FENCE_OPEN, md, parseSingleFence, splitMdBlocksWithEnds } from "./md";
import { highlightStreamInto, type StreamHlDomState } from "./highlight";

type StreamState = {
  settled: string[];
  blockCount: number;
  listSettled: string[];
  activeLeafTag: string;
  activeRawPrefix: string;
  activeTail: string;
  preTag: string;
  preBody: string;
  preHl: StreamHlDomState;
  lastPreIdx: number;
  lastActiveHtml: string;
  activeEl: HTMLElement | null;
  lastRaw: string;
  tailOpenFence: string;
  tailBodyStart: number;
  plainProseOk: boolean;
  spanCount: number;
  dot: HTMLSpanElement;
  settledRawLen: number;
  settledRaw: string;
  settledPrefixBlocks: string[];
};

const STATES = new WeakMap<HTMLElement, StreamState>();
const MAX_STREAM_SPANS = 60, COALESCE_COUNT = 30;
const TRAIL_TICK_RE = /(?:^|\s)`$/;
const INCOMPLETE_LINK_RE = /(!?)\[((?:\\.|[^\]\\])*)\]\([^)\n]*$/;
const LINE_PREFIX_RE = /^(?:\s*(?:>\s?)+|\s*[-*•]\s+|\s*\d+[.)]\s+|#{1,4}\s+)/;
const INLINE_CODE_RE = /`[^`]*`/g;
const BOLD_PAIR_RE = /\*\*/g;
const STRIKE_PAIR_RE = /~~/g;
const ITALIC_CLOSED_RE = /(^|[^*\w])\*(?=[^\s*])([^*\n]*?[^\s*])\*(?![*\w])/g;
const ITALIC_OPEN_RE = /(^|[^*\w])\*(?=[^\s*])[^*\n]*$/;
const TRAIL_STAR_RE = /\s\*$/;
const ONLY_STAR_RE = /^\s*\*$/;
const HEAD_START_RE = /^#{1,4}\s/;
const FENCE_START_RE = /^`{3,}/;

const BLOCK_HTML_CACHE = new Map<string, string>();
const BLOCK_HTML_CACHE_MAX = 256;

function getState(container: HTMLElement): StreamState {
  let st = STATES.get(container);
  if (!st) {
    const dot = document.createElement("span");
    dot.className = "stream-dot";
    dot.setAttribute("aria-hidden", "true");
    st = {
      settled: [], blockCount: 0, listSettled: [], activeLeafTag: "", activeRawPrefix: "\0", activeTail: "",
      preTag: "", preBody: "", preHl: { lang: "", pos: 0, childCount: 0, prefix: "" }, lastPreIdx: -1, lastActiveHtml: "",
      activeEl: null, lastRaw: "", tailOpenFence: "", tailBodyStart: 0, plainProseOk: false,
      spanCount: 0, dot, settledRawLen: 0, settledRaw: "", settledPrefixBlocks: [],
    };
    STATES.set(container, st);
  }
  return st;
}

export function resetStreamingProse(container: HTMLElement) {
  const st = STATES.get(container);
  if (st) { st.dot.remove(); STATES.delete(container); }
}

const closePair = (line: string, outside: string, delim: string, re: RegExp) =>
  ((outside.match(re) || []).length % 2 === 1 ? (line.endsWith(delim) ? line.slice(0, -delim.length) : line + delim) : line);

let lastHealedFence = "";
let lastHealTouched = false;
const PLAIN_DELTA_RE = /^[^\n*`~[\]()&<\\|]+$/;

/// Streaming text in one coordinate space: CRLF and lone CR are removed once, so every offset (`settledRawLen`,
/// the block `ends`) indexes the same string. Offsets must never be mixed between raw and normalized text.
export function normalizeStreamText(raw: string): string {
  return raw.includes("\r") ? raw.replace(/\r/g, "") : raw;
}

export function healStreamingMd(raw: string): string {
  lastHealedFence = "";
  lastHealTouched = false;
  const text = normalizeStreamText(raw);
  if (!text) return "";
  if (text.includes("```")) {
    let fence = "", closeRe: RegExp | null = null;
    let pos = 0;
    while (pos < text.length) {
      const idx = text.indexOf("```", pos);
      if (idx < 0) break;
      const lineStart = text.lastIndexOf("\n", idx) + 1;
      const nl = text.indexOf("\n", idx);
      const lineEnd = nl < 0 ? text.length : nl;
      const t = text.slice(lineStart, lineEnd).trim();
      if (!fence) {
        const fm = FENCE_OPEN.exec(t);
        if (fm) { fence = fm[1]; closeRe = closeFenceRe(fence.length); }
      } else if (closeRe?.test(t)) {
        fence = ""; closeRe = null;
      }
      pos = lineEnd + 1;
    }
    if (fence) { lastHealedFence = fence; lastHealTouched = true; return text + (text.endsWith("\n") ? "" : "\n") + fence; }
  }

  const lastNl = text.lastIndexOf("\n");
  const origLast = lastNl < 0 ? text : text.slice(lastNl + 1);
  if (!origLast) return text;
  let last = origLast;

  const hasTick = last.includes("`");
  if (hasTick) {
    let ticks = 0;
    for (let i = 0; i < last.length; i++) if (last.charCodeAt(i) === 96) ticks++;
    if ((ticks & 1) === 1) {
      lastHealTouched = true;
      const fixed = TRAIL_TICK_RE.test(last) ? last.slice(0, -1) : last + "`";
      return (lastNl < 0 ? "" : text.slice(0, lastNl + 1)) + fixed;
    }
  }

  if (last.includes("](")) {
    let inCode = false, lastOutsideIdx = 0;
    if (hasTick) {
      for (let i = 0; i < last.length; i++) {
        if (last.charCodeAt(i) === 96) { inCode = !inCode; if (!inCode) lastOutsideIdx = i + 1; }
      }
    }
    const tail = last.slice(lastOutsideIdx);
    const fixedTail = tail.replace(INCOMPLETE_LINK_RE, (_m, bang: string, label: string) => (bang ? "" : label || ""));
    if (fixedTail !== tail) { lastHealTouched = true; last = last.slice(0, lastOutsideIdx) + fixedTail; }
  }

  if (last.includes("*") || last.includes("~")) {
    const prefixLen = LINE_PREFIX_RE.exec(last)?.[0].length || 0;
    const afterPrefix = last.slice(prefixLen);
    const outside = hasTick ? afterPrefix.replace(INLINE_CODE_RE, "") : afterPrefix;
    if (outside.includes("**")) last = closePair(last, outside, "**", BOLD_PAIR_RE);
    const curAfterPrefix = last.slice(prefixLen);
    const afterBold = (hasTick ? curAfterPrefix.replace(INLINE_CODE_RE, "") : curAfterPrefix).replace(BOLD_PAIR_RE, "");
    if (afterBold.includes("~~")) last = closePair(last, afterBold, "~~", STRIKE_PAIR_RE);
    if (afterBold.includes("*")) {
      const stripped = afterBold.replace(ITALIC_CLOSED_RE, "$1$2");
      if (ITALIC_OPEN_RE.test(stripped) && !TRAIL_STAR_RE.test(last) && !ONLY_STAR_RE.test(last.slice(prefixLen))) {
        last = last.endsWith("*") ? last.slice(0, -1) : last + "*";
      }
    }
  }

  if (last === origLast) return text;
  lastHealTouched = true;
  return (lastNl < 0 ? "" : text.slice(0, lastNl + 1)) + last;
}

function skipBlankLines(s: string, pos: number): { pos: number; skippedBlank: boolean } {
  let p = pos, skippedBlank = false;
  const len = s.length;
  while (p < len) {
    let q = p;
    while (q < len) {
      const c = s.charCodeAt(q);
      if (c === 10) break;
      if (c !== 32 && c !== 9 && c !== 11 && c !== 12 && c !== 160) return { pos: p, skippedBlank };
      q++;
    }
    if (q < len && s.charCodeAt(q) === 10) {
      skippedBlank = true;
      p = q + 1;
    } else {
      return { pos: len, skippedBlank };
    }
  }
  return { pos: p, skippedBlank };
}

/// The slice of the stream state the tail committer owns; all offsets in it are normalized-text offsets.
type TailState = Pick<StreamState, "settledRawLen" | "settledRaw" | "settledPrefixBlocks">;

export function incrementalTail(st: TailState, raw: string): { tailBlocks: string[]; committed: boolean } {
  // Normalize here too, so `ends` from splitMdBlocksWithEnds and `settledRawLen` always index the same string even
  // if a caller passes raw CRLF text (mixing the two spaces duplicates blocks or stalls committing entirely).
  const text = normalizeStreamText(raw);
  if (!text) {
    st.settledRawLen = 0; st.settledRaw = ""; st.settledPrefixBlocks = [];
    return { tailBlocks: [], committed: true };
  }
  let committed = false;
  if (st.settledRawLen > 0 && (text.length < st.settledRawLen || !text.startsWith(st.settledRaw))) {
    st.settledRawLen = 0; st.settledRaw = ""; st.settledPrefixBlocks = [];
    committed = true;
  }

  const tail = st.settledRawLen > 0 ? text.slice(st.settledRawLen) : text;
  const { blocks: tailBlocks, ends } = splitMdBlocksWithEnds(healStreamingMd(tail));
  if (!tailBlocks.length) return { tailBlocks, committed };

  if (tailBlocks.length > 1) {
    let nCom = 0, newOffset = 0;
    for (let bi = 0; bi < tailBlocks.length - 1; bi++) {
      const afterBlk = ends[bi];
      if (afterBlk >= tail.length || tail.charCodeAt(afterBlk) !== 10) break;
      const s1 = skipBlankLines(tail, afterBlk + 1);
      const blk = tailBlocks[bi];
      if (!s1.skippedBlank && !HEAD_START_RE.test(blk) && !FENCE_START_RE.test(blk.trim()) && tail.indexOf("\n", s1.pos) < 0) break;
      nCom++;
      newOffset = s1.pos;
    }
    if (nCom > 0) {
      st.settledPrefixBlocks = st.settledPrefixBlocks.concat(tailBlocks.slice(0, nCom));
      st.settledRawLen += newOffset;
      st.settledRaw = text.slice(0, st.settledRawLen);
      return { tailBlocks: tailBlocks.slice(nCom), committed: true };
    }
  }
  return { tailBlocks, committed };
}

function leafForDot(el: HTMLElement): HTMLElement {
  const tag = el.tagName;
  if ((tag === "UL" || tag === "OL") && el.lastElementChild) return el.lastElementChild as HTMLElement;
  if (tag === "BLOCKQUOTE" && el.lastElementChild) return leafForDot(el.lastElementChild as HTMLElement);
  if (el.classList.contains("md-table")) {
    const rows = el.querySelector("table")?.rows;
    return (rows?.[rows.length - 1]?.lastElementChild as HTMLElement) || el;
  }
  return el;
}

function attachDot(container: HTMLElement, activeBlock: HTMLElement, dot: HTMLSpanElement) {
  const target = activeBlock.tagName === "PRE" ? container : leafForDot(activeBlock);
  if (dot.parentElement !== target || target.lastChild !== dot) target.appendChild(dot);
}

function appendPlainText(leaf: HTMLElement, text: string, before: Node | null) {
  const prev = before ? before.previousSibling : leaf.lastChild;
  if (prev && prev.nodeType === Node.TEXT_NODE) prev.textContent = (prev.textContent || "") + text;
  else leaf.insertBefore(document.createTextNode(text), before);
}

function coalesceSpans(leaf: HTMLElement, st: StreamState) {
  const spans = leaf.querySelectorAll(":scope > span.stream-in");
  if (spans.length <= MAX_STREAM_SPANS) return;
  const count = Math.min(COALESCE_COUNT, spans.length), prev = spans[0].previousSibling;
  let merged = "";
  for (let i = 0; i < count; i++) { merged += spans[i].textContent || ""; spans[i].remove(); }
  if (merged) {
    if (prev && prev.nodeType === Node.TEXT_NODE) prev.textContent = (prev.textContent || "") + merged;
    else leaf.insertBefore(document.createTextNode(merged), leaf.querySelector(":scope > span.stream-in") || (st.dot.parentElement === leaf ? st.dot : null));
  }
  st.spanCount = Math.max(0, st.spanCount - count);
}

function appendStreamDelta(leaf: HTMLElement, delta: string, st: StreamState, animate = true) {
  if (!delta) return;
  if (!animate) {
    appendPlainText(leaf, delta, st.dot.parentElement === leaf ? st.dot : null);
    if (st.dot.parentElement !== leaf) leaf.appendChild(st.dot);
    return;
  }
  const span = document.createElement("span");
  span.className = "stream-in";
  span.textContent = delta;
  if (st.dot.parentElement === leaf) leaf.insertBefore(span, st.dot);
  else leaf.append(span, st.dot);
  if (++st.spanCount > MAX_STREAM_SPANS) coalesceSpans(leaf, st);
}

function getBlockHtml(blockMd: string, pics: Record<string, string> | null): string {
  const cacheable = !pics;
  if (cacheable) {
    const cached = BLOCK_HTML_CACHE.get(blockMd);
    if (cached !== undefined) return cached;
  }
  const html = md(blockMd, 0, pics);
  if (cacheable) {
    if (BLOCK_HTML_CACHE.size >= BLOCK_HTML_CACHE_MAX) BLOCK_HTML_CACHE.clear();
    BLOCK_HTML_CACHE.set(blockMd, html);
  }
  return html;
}

function unesc(s: string): string {
  return s.includes("&") ? s.replace(/&quot;/g, '"').replace(/&gt;/g, ">").replace(/&lt;/g, "<").replace(/&amp;/g, "&") : s;
}

function parseHtmlFastInto(root: HTMLElement | null, html: string): HTMLElement | null {
  const stack: HTMLElement[] = root ? [root] : [];
  let topEl: HTMLElement | null = null;
  let pos = 0;
  const n = html.length;
  while (pos < n) {
    const lt = html.indexOf("<", pos);
    if (lt < 0) {
      if (!stack.length) return null;
      stack[stack.length - 1].appendChild(document.createTextNode(unesc(html.slice(pos))));
      return topEl || root;
    }
    if (lt > pos) {
      if (!stack.length) return null;
      stack[stack.length - 1].appendChild(document.createTextNode(unesc(html.slice(pos, lt))));
    }
    const gt = html.indexOf(">", lt + 1);
    if (gt < 0) return null;
    if (html.charCodeAt(lt + 1) === 47) {
      const minLen = root ? 1 : 0;
      if (stack.length <= minLen) return null;
      const top = stack.pop()!;
      if (top.tagName.toLowerCase() !== html.slice(lt + 2, gt)) return null;
      pos = gt + 1;
      continue;
    }
    if (html.startsWith('<span class="', lt)) {
      const c2 = html.indexOf('">', lt + 13);
      const close = c2 >= 0 ? html.indexOf("</span>", c2 + 2) : -1;
      if (close >= 0 && html.indexOf("<", c2 + 2) === close) {
        if (!stack.length) return null;
        const sp = document.createElement("span");
        sp.className = html.slice(lt + 13, c2);
        if (close > c2 + 2) sp.appendChild(document.createTextNode(unesc(html.slice(c2 + 2, close))));
        stack[stack.length - 1].appendChild(sp);
        pos = close + 7;
        continue;
      }
    }
    if (html.charCodeAt(gt - 1) === 47) return null;
    const hdr = html.slice(lt + 1, gt), sp = hdr.indexOf(" "), tag = sp < 0 ? hdr : hdr.slice(0, sp);
    if (tag === "img") return null;
    const el = document.createElement(tag);
    if (sp >= 0) {
      let ap = sp + 1;
      while (ap < hdr.length) {
        while (ap < hdr.length && hdr.charCodeAt(ap) === 32) ap++;
        if (ap >= hdr.length) break;
        const eq = hdr.indexOf("=", ap);
        if (eq < 0 || hdr.charCodeAt(eq + 1) !== 34) return null;
        const q2 = hdr.indexOf('"', eq + 2);
        if (q2 < 0) return null;
        const k = hdr.slice(ap, eq), v = unesc(hdr.slice(eq + 2, q2));
        if (k === "class") el.className = v; else el.setAttribute(k, v);
        ap = q2 + 1;
      }
    }
    if (stack.length) stack[stack.length - 1].appendChild(el);
    else if (topEl) return null;
    else topEl = el;
    stack.push(el);
    pos = gt + 1;
  }
  return stack.length === (root ? 1 : 0) ? (topEl || root) : null;
}

function splitListItems(html: string, ltag: string): string[] | null {
  const wrapOpen = `<${ltag}>`, wrapClose = `</${ltag}>`;
  if (!html.startsWith(wrapOpen) || !html.endsWith(wrapClose)) return null;
  const body = html.slice(wrapOpen.length, -wrapClose.length), items: string[] = [];
  let pos = 0;
  while (pos < body.length) {
    const start = body.indexOf("<li>", pos);
    if (start !== pos) return null;
    const end = body.indexOf("</li>", start + 4);
    if (end < 0) return null;
    items.push(body.slice(start, end + 5));
    pos = end + 5;
  }
  return items;
}

function parseBlockHtml(html: string): HTMLElement | null {
  const fast = parseHtmlFastInto(null, html);
  if (fast) return fast;
  const root = document.createElement("div");
  root.innerHTML = html;
  return root.firstElementChild as HTMLElement | null;
}

function extractLeafTail(inner: string): { rawPrefix: string; tailText: string } | null {
  const lastGt = inner.lastIndexOf(">");
  const rawTail = lastGt < 0 ? inner : inner.slice(lastGt + 1);
  if (rawTail.includes("<")) return null;
  return { rawPrefix: lastGt < 0 ? "" : inner.slice(0, lastGt + 1), tailText: unesc(rawTail) };
}

function extractLeafRaw(html: string, tag: string): { rawPrefix: string; tailText: string } | null {
  const openTag = tag === "P" ? "<p>" : "<h3>", closeTag = tag === "P" ? "</p>" : "</h3>";
  if (!html.startsWith(openTag) || !html.endsWith(closeTag) || html.indexOf(closeTag) !== html.length - closeTag.length) return null;
  return extractLeafTail(html.slice(openTag.length, -closeTag.length));
}

const commonPrefix = (prev: string[], next: string[], limit: number) => {
  let k = 0;
  while (k < prev.length && k < next.length && k < limit && prev[k] === next[k]) k++;
  return k;
};

function setActiveLeaf(st: StreamState, tag: string, leaf?: { rawPrefix: string; tailText: string } | null) {
  st.activeLeafTag = leaf ? tag : "";
  st.activeRawPrefix = leaf ? leaf.rawPrefix : "\0";
  st.activeTail = leaf ? leaf.tailText : "";
}

function resetPreHl(st: StreamState) {
  st.preHl.lang = "";
  st.preHl.pos = 0;
  st.preHl.childCount = 0;
  st.preHl.prefix = "";
}

function patchPreElement(st: StreamState, preEl: HTMLElement, tag: string, body: string, idx: number, canReuse: boolean): boolean {
  if (preEl.tagName !== "PRE") return false;
  let codeEl = preEl.firstElementChild as HTMLElement | null;
  if (!codeEl) return false;
  if (canReuse && st.preTag === tag && st.preBody === body) {
    st.activeLeafTag = idx >= 0 ? "PRE" : "";
    st.lastPreIdx = idx;
    return true;
  }
  if (!canReuse || st.preTag !== tag) {
    resetPreHl(st);
    const freshCode = document.createElement("code");
    if (tag) freshCode.setAttribute("data-lang", tag);
    preEl.replaceChild(freshCode, codeEl);
    codeEl = freshCode;
  }
  highlightStreamInto(codeEl, body, tag, st.preHl);
  st.activeLeafTag = idx >= 0 ? "PRE" : "";
  st.lastPreIdx = idx;
  st.preTag = tag;
  st.preBody = body;
  return true;
}

function makePreElement(st: StreamState, tag: string, body: string, idx: number): HTMLElement {
  const pre = document.createElement("pre");
  const codeEl = document.createElement("code");
  if (tag) codeEl.setAttribute("data-lang", tag);
  pre.appendChild(codeEl);
  resetPreHl(st);
  highlightStreamInto(codeEl, body, tag, st.preHl);
  st.activeLeafTag = "PRE";
  st.lastPreIdx = idx;
  st.preTag = tag;
  st.preBody = body;
  return pre;
}

export function patchStreamingProse(container: HTMLElement, raw: string, pics: Record<string, string> | null, animate = true) {
  const st = getState(container);
  const text = normalizeStreamText(raw);
  const finish = (hostEl: HTMLElement, settled: string[], blockCount: number, activeHtml = "", plainOk = false) => {
    st.activeEl = hostEl;
    st.lastRaw = text;
    st.lastActiveHtml = activeHtml;
    st.plainProseOk = plainOk;
    attachDot(container, hostEl, st.dot);
    st.settled = settled;
    st.blockCount = blockCount;
  };

  if (
    st.plainProseOk &&
    text.length > st.lastRaw.length &&
    text.startsWith(st.lastRaw) &&
    st.activeEl?.parentElement === container
  ) {
    const delta = text.slice(st.lastRaw.length);
    if (PLAIN_DELTA_RE.test(delta)) {
      appendStreamDelta(st.activeEl, delta, st, animate);
      st.activeTail += delta;
      st.lastRaw = text;
      st.lastActiveHtml = "";
      return;
    }
  }

  if (
    st.tailOpenFence &&
    text.length >= st.lastRaw.length &&
    text.startsWith(st.lastRaw) &&
    st.activeEl?.parentElement === container &&
    st.activeLeafTag === "PRE" &&
    st.settled.length === st.settledPrefixBlocks.length &&
    st.blockCount === st.settled.length + 1
  ) {
    const scanFrom = Math.max(st.tailBodyStart, text.lastIndexOf("\n", st.lastRaw.length) + 1);
    if (text.indexOf(st.tailOpenFence, scanFrom) < 0) {
      const end = text.length > st.tailBodyStart && text.charCodeAt(text.length - 1) === 10 ? text.length - 1 : text.length;
      const body = text.slice(st.tailBodyStart, end);
      if (patchPreElement(st, st.activeEl, st.preTag, body, st.blockCount - 1, true)) {
        if (st.activeEl.className) st.activeEl.className = "";
        return finish(st.activeEl, st.settled, st.blockCount);
      }
    }
  }

  const { tailBlocks, committed } = incrementalTail(st, text);
  const totalBlocks = st.settledPrefixBlocks.length + tailBlocks.length;
  if (!totalBlocks) {
    st.dot.remove();
    container.textContent = "";
    resetPreHl(st);
    Object.assign(st, {
      settled: [], blockCount: 0, listSettled: [], activeLeafTag: "", activeRawPrefix: "\0", activeTail: "",
      preTag: "", preBody: "", lastPreIdx: -1, lastActiveHtml: "",
      activeEl: null, lastRaw: "", tailOpenFence: "", tailBodyStart: 0, plainProseOk: false,
      spanCount: 0, settledRawLen: 0, settledRaw: "", settledPrefixBlocks: [],
    });
    return;
  }

  let settled = st.settled;
  let existing: HTMLElement | undefined;
  let isNewActive: boolean;
  const activeIdx = totalBlocks - 1;
  const activeMd = tailBlocks.length ? tailBlocks[tailBlocks.length - 1] : st.settledPrefixBlocks[activeIdx];
  const steadyActive =
    !committed &&
    tailBlocks.length === 1 &&
    st.settled.length === st.settledPrefixBlocks.length &&
    st.blockCount === totalBlocks &&
    st.activeEl?.parentElement === container;

  if (steadyActive) {
    isNewActive = false;
    existing = st.activeEl!;
  } else {
    settled = tailBlocks.length <= 1
      ? (tailBlocks.length ? st.settledPrefixBlocks : st.settledPrefixBlocks.slice(0, -1))
      : st.settledPrefixBlocks.concat(tailBlocks.slice(0, -1));
    let childCount = container.children.length;
    if (childCount > totalBlocks) {
      while (container.children.length > totalBlocks) {
        const last = container.lastElementChild;
        if (!last) break;
        last.remove();
      }
      childCount = container.children.length;
    }
    let children = container.children;
    const keep = commonPrefix(st.settled, settled, childCount);
    if ((keep < settled.length || childCount > totalBlocks + 1) && st.dot.parentElement) st.dot.remove();
    if (keep < settled.length) {
      for (let i = keep; i < settled.length; i++) {
        const cur = children[i] as HTMLElement | undefined;
        const sf = parseSingleFence(settled[i]);
        if (sf && cur && cur !== st.dot && cur.tagName === "PRE" && patchPreElement(st, cur, sf.tag, sf.body, -1, i === st.lastPreIdx)) {
          if (animate && i >= st.blockCount) cur.classList.add("stream-block-in");
          else if (cur.className) cur.className = "";
          continue;
        }
        const sHtml = sf ? "" : getBlockHtml(settled[i], pics);
        if (!sf && cur && cur !== st.dot && st.spanCount === 0 && i === st.blockCount - 1 && sHtml === st.lastActiveHtml) {
          if (animate && i >= st.blockCount) cur.classList.add("stream-block-in");
          else if (cur.className) cur.className = "";
          continue;
        }
        const parsed = sf ? makePreElement(st, sf.tag, sf.body, -1) : parseBlockHtml(sHtml);
        if (!parsed) continue;
        if (animate && i >= st.blockCount) parsed.classList.add("stream-block-in");
        if (cur && cur !== st.dot) container.replaceChild(parsed, cur);
        else container.appendChild(parsed);
      }
      children = container.children;
    }
    isNewActive = activeIdx >= st.blockCount || keep < settled.length;
    existing = children[activeIdx] as HTMLElement | undefined;
    if (existing === st.dot) existing = undefined;
  }

  st.tailOpenFence = "";
  let tailFenceTag = "";
  if (tailBlocks.length === 1 && lastHealedFence) {
    const openAt = skipBlankLines(text, st.settledRawLen).pos, nl1 = text.indexOf("\n", openAt);
    if (nl1 >= 0) {
      const hdr = text.slice(openAt, nl1).trim();
      tailFenceTag = hdr.slice(lastHealedFence.length).trim().split(/\s/)[0].toLowerCase().slice(0, 20);
      st.tailOpenFence = lastHealedFence;
      st.tailBodyStart = nl1 + 1;
    }
  }

  const activeFence = parseSingleFence(activeMd);
  if (activeFence) {
    if (!isNewActive && existing && patchPreElement(st, existing, activeFence.tag, activeFence.body, activeIdx, st.activeLeafTag === "PRE" && st.lastPreIdx === activeIdx)) {
      if (existing.className) existing.className = "";
      st.listSettled = [];
      st.spanCount = 0;
      return finish(existing, settled, totalBlocks);
    }
    st.dot.remove();
    const prevPreLeft = existing?.tagName === "PRE" ? existing.scrollLeft : 0;
    const prevCodeLeft = existing?.tagName === "PRE" ? existing.firstElementChild?.scrollLeft || 0 : 0;
    const nextEl = makePreElement(st, activeFence.tag, activeFence.body, activeIdx);
    if (prevPreLeft) nextEl.scrollLeft = prevPreLeft;
    if (prevCodeLeft && nextEl.firstElementChild) nextEl.firstElementChild.scrollLeft = prevCodeLeft;
    if (animate && activeIdx >= st.blockCount && (!existing || isNewActive)) nextEl.classList.add("stream-block-in");
    if (existing) container.replaceChild(nextEl, existing); else container.appendChild(nextEl);
    if (st.tailOpenFence && tailFenceTag) st.preTag = tailFenceTag;
    st.listSettled = [];
    st.spanCount = 0;
    return finish(nextEl, settled, totalBlocks);
  }

  const activeHtml = pics ? md(activeMd, 0, pics) : md(activeMd, 0);

  const canPlainProse = (tag: string) => {
    if ((tag !== "P" && tag !== "H3") || lastHealTouched || !text.length || text.charCodeAt(text.length - 1) === 10) return false;
    const lc = text.charCodeAt(text.length - 1);
    if (lc === 42 || lc === 126 || lc === 96 || lc === 91 || lc === 33 || lc === 92 || lc === 93) return false;
    const nl = text.lastIndexOf("\n", text.length - 1);
    const curLine = nl < 0 ? text : text.slice(nl + 1);
    if (tag === "P" && /^\s*(?:#{1,4}|[-*•]|\d+[.)]?)$/.test(curLine)) return false;
    const c0 = curLine.trimStart().charCodeAt(0);
    return curLine.trim().length > 0 && c0 !== 124 && c0 !== 62;
  };

  if (!isNewActive && existing && (existing.tagName === "P" || existing.tagName === "H3") && st.activeLeafTag === existing.tagName) {
    const leaf = extractLeafRaw(activeHtml, existing.tagName);
    if (leaf && leaf.rawPrefix === st.activeRawPrefix && leaf.tailText.startsWith(st.activeTail)) {
      appendStreamDelta(existing, leaf.tailText.slice(st.activeTail.length), st, animate);
      st.activeTail = leaf.tailText;
      return finish(existing, settled, totalBlocks, activeHtml, canPlainProse(existing.tagName));
    }
  }

  if (!isNewActive && existing && (existing.tagName === "UL" || existing.tagName === "OL")) {
    const nextLis = splitListItems(activeHtml, existing.tagName.toLowerCase());
    if (nextLis && nextLis.length) {
      let lis = existing.children;
      const nextSettled = nextLis.slice(0, -1);
      const keepLi = commonPrefix(st.listSettled, nextSettled, lis.length);
      if (lis.length > nextLis.length) {
        while (existing.children.length > nextLis.length) existing.lastElementChild?.remove();
        lis = existing.children;
      }
      for (let i = keepLi; i < nextSettled.length; i++) {
        const li = parseBlockHtml(nextSettled[i]), oldLi = lis[i];
        if (!li) continue;
        if (animate && !oldLi) li.classList.add("stream-block-in");
        if (oldLi) existing.replaceChild(li, oldLi); else existing.appendChild(li);
      }
      const lastIdx = nextLis.length - 1, lastLiHtml = nextLis[lastIdx];
      const leaf = extractLeafTail(lastLiHtml.slice(4, -5));
      const existingLastLi = existing.children[lastIdx] as HTMLElement | undefined;
      if (
        leaf && existingLastLi && keepLi === nextSettled.length && lastIdx === st.listSettled.length &&
        st.activeLeafTag === "LI" && leaf.rawPrefix === st.activeRawPrefix && leaf.tailText.startsWith(st.activeTail)
      ) {
        appendStreamDelta(existingLastLi, leaf.tailText.slice(st.activeTail.length), st, animate);
        st.activeTail = leaf.tailText;
        if (existing.className) existing.className = "";
        return finish(existing, settled, totalBlocks, activeHtml);
      }
      const newLastLi = parseBlockHtml(lastLiHtml);
      if (newLastLi) {
        if (animate && !existingLastLi) newLastLi.classList.add("stream-block-in");
        st.dot.remove();
        if (existingLastLi) existing.replaceChild(newLastLi, existingLastLi); else existing.appendChild(newLastLi);
        if (existing.className) existing.className = "";
        st.listSettled = nextSettled;
        setActiveLeaf(st, "LI", leaf);
        st.spanCount = 0;
        return finish(existing, settled, totalBlocks, activeHtml);
      }
    }
  }

  const nextEl = parseBlockHtml(activeHtml);
  if (!nextEl) return;

  st.dot.remove();
  if (animate && activeIdx >= st.blockCount && (!existing || isNewActive)) nextEl.classList.add("stream-block-in");
  if (existing) container.replaceChild(nextEl, existing); else container.appendChild(nextEl);
  st.preTag = st.preBody = "";
  st.lastPreIdx = -1;
  if (nextEl.tagName === "UL" || nextEl.tagName === "OL") {
    const lis = splitListItems(activeHtml, nextEl.tagName.toLowerCase());
    st.listSettled = lis && lis.length ? lis.slice(0, -1) : Array.from(nextEl.children).slice(0, -1).map((li) => li.innerHTML);
    setActiveLeaf(st, "LI", lis && lis.length ? extractLeafTail(lis[lis.length - 1].slice(4, -5)) : null);
  } else {
    st.listSettled = [];
    setActiveLeaf(st, nextEl.tagName, (nextEl.tagName === "P" || nextEl.tagName === "H3") ? extractLeafRaw(activeHtml, nextEl.tagName) : null);
  }
  st.spanCount = 0;
  finish(nextEl, settled, totalBlocks, activeHtml, canPlainProse(nextEl.tagName));
}
