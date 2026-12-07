import { md, splitMdBlocks } from "./md";

type StreamState = {
  settled: string[];
  blockCount: number;
  listSettled: string[];
  activeLeafTag: string;
  activeLeafPrefixHtml: string;
  activeTail: string;
  spanCount: number;
  dot: HTMLSpanElement;
};

const STATES = new WeakMap<HTMLElement, StreamState>();
const MAX_STREAM_SPANS = 60;
const COALESCE_COUNT = 30;

function getState(container: HTMLElement): StreamState {
  let st = STATES.get(container);
  if (!st) {
    const dot = document.createElement("span");
    dot.className = "stream-dot";
    dot.setAttribute("aria-hidden", "true");
    st = { settled: [], blockCount: 0, listSettled: [], activeLeafTag: "", activeLeafPrefixHtml: "", activeTail: "", spanCount: 0, dot };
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

export function healStreamingMd(raw: string): string {
  const text = raw.replace(/\r/g, "");
  if (!text) return "";
  const lines = text.split("\n");
  let fence = "", closeRe: RegExp | null = null;
  for (const l of lines) {
    const t = l.trim();
    if (!fence) {
      const fm = t.match(/^(`{3,})(.*)$/);
      if (fm) { fence = fm[1]; closeRe = new RegExp(`^` + "`" + `{${fence.length},}\\s*$`); }
    } else if (closeRe?.test(t)) {
      fence = ""; closeRe = null;
    }
  }
  if (fence) return text + (text.endsWith("\n") ? "" : "\n") + fence;

  let last = lines[lines.length - 1];
  if (!last) return text;
  if (((last.match(/`/g) || []).length % 2) === 1) {
    lines[lines.length - 1] = /(?:^|\s)`$/.test(last) ? last.slice(0, -1) : last + "`";
    return lines.join("\n");
  }

  let inCode = false, lastOutsideIdx = 0;
  for (let i = 0; i < last.length; i++) {
    if (last[i] === "`") { inCode = !inCode; if (!inCode) lastOutsideIdx = i + 1; }
  }
  last = last.slice(0, lastOutsideIdx) + last.slice(lastOutsideIdx).replace(/(!?)\[((?:\\.|[^\]\\])*)\]\([^)\n]*$/, (_m, bang: string, label: string) => (bang ? "" : label || ""));

  const prefixLen = /^(?:\s*(?:>\s?)+|\s*[-*•]\s+|\s*\d+[.)]\s+|#{1,4}\s+)/.exec(last)?.[0].length || 0;
  const outside = last.slice(prefixLen).replace(/`[^`]*`/g, "");
  last = closePair(last, outside, "**", /\*\*/g);
  const afterBold = last.slice(prefixLen).replace(/`[^`]*`/g, "").replace(/\*\*/g, "");
  last = closePair(last, afterBold, "~~", /~~/g);
  const stripped = afterBold.replace(/(^|[^*\w])\*(?=[^\s*])([^*\n]*?[^\s*])\*(?![*\w])/g, "$1$2");
  if (/(^|[^*\w])\*(?=[^\s*])[^*\n]*$/.test(stripped) && !/\s\*$/.test(last) && !/^\s*\*$/.test(last.slice(prefixLen))) {
    last = last.endsWith("*") ? last.slice(0, -1) : last + "*";
  }
  lines[lines.length - 1] = last;
  return lines.join("\n");
}

function splitLeaf(el: Element): { prefixHtml: string; tailText: string } {
  const nodes = el.childNodes;
  if (!nodes.length) return { prefixHtml: "", tailText: "" };
  const last = nodes[nodes.length - 1];
  if (last.nodeType !== Node.TEXT_NODE) return { prefixHtml: el.innerHTML, tailText: "" };
  const tailText = last.textContent || "";
  if (nodes.length === 1) return { prefixHtml: "", tailText };
  const tmp = document.createElement("div");
  for (let i = 0; i < nodes.length - 1; i++) tmp.appendChild(nodes[i].cloneNode(true));
  return { prefixHtml: tmp.innerHTML, tailText };
}

function leafForDot(el: HTMLElement): HTMLElement {
  const tag = el.tagName;
  if ((tag === "UL" || tag === "OL") && el.lastElementChild) return el.lastElementChild as HTMLElement;
  if (tag === "BLOCKQUOTE" && el.lastElementChild) return leafForDot(el.lastElementChild as HTMLElement);
  if (tag === "TABLE") return (el.querySelector("tr:last-child")?.lastElementChild as HTMLElement) || el;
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

function parseBlock(blockMd: string, pics: Record<string, string> | null): HTMLElement | null {
  const tmp = document.createElement("div");
  tmp.innerHTML = md(blockMd, 0, pics);
  return tmp.firstElementChild as HTMLElement | null;
}

const commonPrefix = (prev: string[], next: string[], limit: number) => {
  let k = 0;
  while (k < prev.length && k < next.length && k < limit && prev[k] === next[k]) k++;
  return k;
};

function setActiveLeaf(st: StreamState, tag: string, el?: Element) {
  if (!el) { st.activeLeafTag = st.activeLeafPrefixHtml = st.activeTail = ""; return; }
  const { prefixHtml, tailText } = splitLeaf(el);
  st.activeLeafTag = tag;
  st.activeLeafPrefixHtml = prefixHtml;
  st.activeTail = tailText;
}

export function patchStreamingProse(container: HTMLElement, raw: string, pics: Record<string, string> | null, animate = true) {
  const st = getState(container);
  const blocks = splitMdBlocks(healStreamingMd(raw));
  if (!blocks.length) {
    st.dot.remove();
    container.textContent = "";
    Object.assign(st, { settled: [], blockCount: 0, listSettled: [], activeLeafTag: "", activeLeafPrefixHtml: "", activeTail: "", spanCount: 0 });
    return;
  }

  const settled = blocks.slice(0, -1);
  const keep = commonPrefix(st.settled, settled, container.children.length);
  if ((keep < settled.length || container.children.length > blocks.length + 1) && st.dot.parentElement) st.dot.remove();
  while (container.children.length > blocks.length) {
    const last = container.lastElementChild;
    if (!last) break;
    last.remove();
  }
  for (let i = keep; i < settled.length; i++) {
    const parsed = parseBlock(settled[i], pics);
    if (!parsed) continue;
    if (animate && i >= st.blockCount) parsed.classList.add("stream-block-in");
    const cur = container.children[i] as HTMLElement | undefined;
    if (cur && cur !== st.dot) container.replaceChild(parsed, cur);
    else container.appendChild(parsed);
  }

  const activeIdx = blocks.length - 1, nextEl = parseBlock(blocks[activeIdx], pics);
  if (!nextEl) return;
  const isNewActive = activeIdx >= st.blockCount || keep < settled.length;
  let existing = container.children[activeIdx] as HTMLElement | undefined;
  if (existing === st.dot) existing = undefined;

  const finish = (hostEl: HTMLElement) => {
    attachDot(container, hostEl, st.dot);
    st.settled = settled;
    st.blockCount = blocks.length;
  };

  if (!isNewActive && existing && existing.tagName === nextEl.tagName) {
    const tag = nextEl.tagName;
    if (tag === "P" || tag === "H3") {
      const { prefixHtml, tailText } = splitLeaf(nextEl);
      if (st.activeLeafTag === tag && prefixHtml === st.activeLeafPrefixHtml && tailText.startsWith(st.activeTail)) {
        appendStreamDelta(existing, tailText.slice(st.activeTail.length), st, animate);
        st.activeTail = tailText;
        return finish(existing);
      }
    } else if (tag === "UL" || tag === "OL") {
      const nextItems = Array.from(nextEl.children);
      const nextSettled = nextItems.slice(0, -1).map((li) => li.innerHTML);
      const keepLi = commonPrefix(st.listSettled, nextSettled, existing.children.length);
      while (existing.children.length > nextItems.length) existing.lastElementChild?.remove();
      for (let i = keepLi; i < nextSettled.length; i++) {
        const li = nextItems[i].cloneNode(true) as HTMLElement, oldLi = existing.children[i];
        if (animate && !oldLi) li.classList.add("stream-block-in");
        if (oldLi) existing.replaceChild(li, oldLi); else existing.appendChild(li);
      }
      const nextLastLi = nextItems[nextItems.length - 1] as HTMLElement | undefined;
      if (nextLastLi) {
        const { prefixHtml, tailText } = splitLeaf(nextLastLi);
        const existingLastLi = existing.children[nextItems.length - 1] as HTMLElement | undefined;
        if (
          existingLastLi && keepLi === nextSettled.length && nextItems.length - 1 === st.listSettled.length &&
          st.activeLeafTag === "LI" && prefixHtml === st.activeLeafPrefixHtml && tailText.startsWith(st.activeTail)
        ) {
          appendStreamDelta(existingLastLi, tailText.slice(st.activeTail.length), st, animate);
          st.activeTail = tailText;
          return finish(existing);
        }
        const newLastLi = nextLastLi.cloneNode(true) as HTMLElement;
        if (animate && !existingLastLi) newLastLi.classList.add("stream-block-in");
        st.dot.remove();
        if (existingLastLi) existing.replaceChild(newLastLi, existingLastLi); else existing.appendChild(newLastLi);
        st.listSettled = nextSettled;
        st.activeLeafTag = "LI";
        st.activeLeafPrefixHtml = prefixHtml;
        st.activeTail = tailText;
        st.spanCount = 0;
        return finish(existing);
      }
    }
  }

  st.dot.remove();
  const prevPreLeft = existing?.tagName === "PRE" && nextEl.tagName === "PRE" ? existing.scrollLeft : 0;
  const prevCodeLeft = existing?.tagName === "PRE" && nextEl.tagName === "PRE" ? existing.firstElementChild?.scrollLeft || 0 : 0;
  if (animate && activeIdx >= st.blockCount && (!existing || isNewActive)) nextEl.classList.add("stream-block-in");
  if (existing) container.replaceChild(nextEl, existing); else container.appendChild(nextEl);
  if (nextEl.tagName === "PRE") {
    if (prevPreLeft) nextEl.scrollLeft = prevPreLeft;
    if (prevCodeLeft && nextEl.firstElementChild) nextEl.firstElementChild.scrollLeft = prevCodeLeft;
  }
  if (nextEl.tagName === "UL" || nextEl.tagName === "OL") {
    const items = Array.from(nextEl.children);
    st.listSettled = items.slice(0, -1).map((li) => li.innerHTML);
    setActiveLeaf(st, "LI", items[items.length - 1]);
  } else {
    st.listSettled = [];
    setActiveLeaf(st, nextEl.tagName, nextEl.tagName === "P" || nextEl.tagName === "H3" ? nextEl : undefined);
  }
  st.spanCount = 0;
  finish(nextEl);
}
