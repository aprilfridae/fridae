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

function makeDot(): HTMLSpanElement {
  const s = document.createElement("span");
  s.className = "stream-dot";
  s.setAttribute("aria-hidden", "true");
  return s;
}

function getState(container: HTMLElement): StreamState {
  let st = STATES.get(container);
  if (!st) {
    st = {
      settled: [],
      blockCount: 0,
      listSettled: [],
      activeLeafTag: "",
      activeLeafPrefixHtml: "",
      activeTail: "",
      spanCount: 0,
      dot: makeDot(),
    };
    STATES.set(container, st);
  }
  return st;
}

/* Clears streaming patch state and removes any live caret dot before final HTML replacement. */
export function resetStreamingProse(container: HTMLElement) {
  const st = STATES.get(container);
  if (st) {
    st.dot.remove();
    STATES.delete(container);
  }
}

/* Closes open fences, trailing inline code, partial links/images, and trailing emphasis so incremental streaming renders clean prose without raw delimiter flicker. */
export function healStreamingMd(raw: string): string {
  const text = raw.replace(/\r/g, "");
  if (!text) return "";
  const lines = text.split("\n");
  let fence = "";
  let closeRe: RegExp | null = null;
  for (let i = 0; i < lines.length; i++) {
    const trimmed = lines[i].trim();
    if (!fence) {
      const fm = trimmed.match(/^(`{3,})(.*)$/);
      if (fm) {
        fence = fm[1];
        closeRe = new RegExp("^`{" + fence.length + ",}\\s*$");
      }
    } else if (closeRe && closeRe.test(trimmed)) {
      fence = "";
      closeRe = null;
    }
  }
  if (fence) {
    return text + (text.endsWith("\n") ? "" : "\n") + fence;
  }

  let last = lines[lines.length - 1];
  if (!last) return text;

  let btCount = 0;
  for (let i = 0; i < last.length; i++) {
    if (last[i] === "`") btCount++;
  }
  if (btCount % 2 === 1) {
    last = /(?:^|\s)`$/.test(last) ? last.slice(0, -1) : last + "`";
    lines[lines.length - 1] = last;
    return lines.join("\n");
  }

  let inCode = false;
  let lastOutsideIdx = 0;
  for (let i = 0; i < last.length; i++) {
    if (last[i] === "`") {
      inCode = !inCode;
      if (!inCode) lastOutsideIdx = i + 1;
    }
  }
  const beforeTail = last.slice(0, lastOutsideIdx);
  let tail = last.slice(lastOutsideIdx);
  tail = tail.replace(/(!?)\[((?:\\.|[^\]\\])*)\]\([^)\n]*$/, (_m, bang: string, label: string) => (bang ? "" : label || ""));
  last = beforeTail + tail;

  let prefixLen = 0;
  const leadMatch = /^(?:\s*(?:>\s?)+|\s*[-*•]\s+|\s*\d+[.)]\s+|#{1,4}\s+)/.exec(last);
  if (leadMatch) prefixLen = leadMatch[0].length;
  const outside = last.slice(prefixLen).replace(/`[^`]*`/g, "");

  if (((outside.match(/\*\*/g) || []).length % 2) === 1) {
    last = /\*\*$/.test(last) ? last.slice(0, -2) : last + "**";
  }

  const afterBoldOutside = last.slice(prefixLen).replace(/`[^`]*`/g, "").replace(/\*\*/g, "");
  if (((afterBoldOutside.match(/~~/g) || []).length % 2) === 1) {
    last = /~~$/.test(last) ? last.slice(0, -2) : last + "~~";
  }

  const stripped = afterBoldOutside.replace(/(^|[^*\w])\*(?=[^\s*])([^*\n]*?[^\s*])\*(?![*\w])/g, "$1$2");
  if (/(^|[^*\w])\*(?=[^\s*])[^*\n]*$/.test(stripped) && !/\s\*$/.test(last) && !/^\s*\*$/.test(last.slice(prefixLen))) {
    last = /\*$/.test(last) ? last.slice(0, -1) : last + "*";
  }

  lines[lines.length - 1] = last;
  return lines.join("\n");
}

function splitLeaf(el: Element): { prefixHtml: string; tailText: string } {
  const nodes = el.childNodes;
  if (!nodes.length) return { prefixHtml: "", tailText: "" };
  const last = nodes[nodes.length - 1];
  if (last.nodeType !== Node.TEXT_NODE) {
    return { prefixHtml: el.innerHTML, tailText: "" };
  }
  const tailText = last.textContent || "";
  if (nodes.length === 1) return { prefixHtml: "", tailText };
  const tmp = document.createElement("div");
  for (let i = 0; i < nodes.length - 1; i++) {
    tmp.appendChild(nodes[i].cloneNode(true));
  }
  return { prefixHtml: tmp.innerHTML, tailText };
}

function leafForDot(el: HTMLElement): HTMLElement {
  const tag = el.tagName;
  if (tag === "UL" || tag === "OL") {
    const li = el.lastElementChild as HTMLElement | null;
    if (li) return li;
  } else if (tag === "BLOCKQUOTE") {
    const last = el.lastElementChild as HTMLElement | null;
    if (last) return leafForDot(last);
  } else if (tag === "TABLE") {
    const row = el.querySelector("tr:last-child");
    const cell = row?.lastElementChild as HTMLElement | null;
    if (cell) return cell;
  }
  return el;
}

function attachDot(container: HTMLElement, activeBlock: HTMLElement, dot: HTMLSpanElement) {
  if (activeBlock.tagName === "PRE") {
    if (dot.parentElement !== container || container.lastElementChild !== dot) {
      container.appendChild(dot);
    }
    return;
  }
  const target = leafForDot(activeBlock);
  if (dot.parentElement !== target || target.lastChild !== dot) {
    target.appendChild(dot);
  }
}

function coalesceSpans(leaf: HTMLElement, st: StreamState) {
  const spans = leaf.querySelectorAll(":scope > span.stream-in");
  if (spans.length <= MAX_STREAM_SPANS) return;
  let merged = "";
  const first = spans[0];
  const prev = first.previousSibling;
  const count = Math.min(COALESCE_COUNT, spans.length);
  for (let i = 0; i < count; i++) {
    merged += spans[i].textContent || "";
    spans[i].remove();
  }
  if (merged) {
    if (prev && prev.nodeType === Node.TEXT_NODE) {
      prev.textContent = (prev.textContent || "") + merged;
    } else {
      leaf.insertBefore(document.createTextNode(merged), leaf.querySelector(":scope > span.stream-in") || st.dot.parentElement === leaf ? st.dot : null);
    }
  }
  st.spanCount = Math.max(0, st.spanCount - count);
}

function appendStreamDelta(leaf: HTMLElement, delta: string, st: StreamState, animate = true) {
  if (!delta) return;
  if (!animate) {
    const before = st.dot.parentElement === leaf ? st.dot : null;
    const prev = before ? before.previousSibling : leaf.lastChild;
    if (prev && prev.nodeType === Node.TEXT_NODE) {
      prev.textContent = (prev.textContent || "") + delta;
    } else {
      leaf.insertBefore(document.createTextNode(delta), before);
    }
    if (st.dot.parentElement !== leaf) leaf.appendChild(st.dot);
    return;
  }
  const span = document.createElement("span");
  span.className = "stream-in";
  span.textContent = delta;
  if (st.dot.parentElement === leaf) {
    leaf.insertBefore(span, st.dot);
  } else {
    leaf.appendChild(span);
    leaf.appendChild(st.dot);
  }
  st.spanCount++;
  if (st.spanCount > MAX_STREAM_SPANS) {
    coalesceSpans(leaf, st);
  }
}

function parseBlock(blockMd: string, pics: Record<string, string> | null): HTMLElement | null {
  const tmp = document.createElement("div");
  tmp.innerHTML = md(blockMd, 0, pics);
  return tmp.firstElementChild as HTMLElement | null;
}

/* Incrementally patches streaming markdown into `container`, leaving settled blocks untouched and animating only newly revealed tokens. */
export function patchStreamingProse(container: HTMLElement, raw: string, pics: Record<string, string> | null, animate = true) {
  const st = getState(container);
  const healed = healStreamingMd(raw);
  const blocks = splitMdBlocks(healed);

  if (!blocks.length) {
    st.dot.remove();
    container.textContent = "";
    st.settled = [];
    st.blockCount = 0;
    st.listSettled = [];
    st.activeLeafTag = "";
    st.activeLeafPrefixHtml = "";
    st.activeTail = "";
    st.spanCount = 0;
    return;
  }

  const settled = blocks.slice(0, -1);
  let keep = 0;
  while (
    keep < st.settled.length &&
    keep < settled.length &&
    st.settled[keep] === settled[keep] &&
    keep < container.children.length
  ) {
    keep++;
  }

  const structuralChange = keep < settled.length || container.children.length > blocks.length + 1;
  if (structuralChange && st.dot.parentElement) {
    st.dot.remove();
  }

  // Trim any stale trailing children beyond `blocks.length` (skipping dot if still inside container).
  while (container.children.length > blocks.length) {
    const last = container.lastElementChild;
    if (!last || last === st.dot) {
      if (last === st.dot) last.remove();
      else break;
    } else {
      last.remove();
    }
  }

  for (let i = keep; i < settled.length; i++) {
    const parsed = parseBlock(settled[i], pics);
    if (!parsed) continue;
    if (animate && i >= st.blockCount) parsed.classList.add("stream-block-in");
    const cur = container.children[i] as HTMLElement | undefined;
    if (cur && cur !== st.dot) {
      container.replaceChild(parsed, cur);
    } else {
      container.appendChild(parsed);
    }
  }

  const activeIdx = blocks.length - 1;
  const nextEl = parseBlock(blocks[activeIdx], pics);
  if (!nextEl) return;

  const isNewActiveBlock = activeIdx >= st.blockCount || keep < settled.length;
  let existing = container.children[activeIdx] as HTMLElement | undefined;
  if (existing === st.dot) existing = undefined;

  if (!isNewActiveBlock && existing && existing.tagName === nextEl.tagName) {
    const tag = nextEl.tagName;
    if (tag === "P" || tag === "H3") {
      const { prefixHtml, tailText } = splitLeaf(nextEl);
      if (
        st.activeLeafTag === tag &&
        prefixHtml === st.activeLeafPrefixHtml &&
        tailText.startsWith(st.activeTail)
      ) {
        const delta = tailText.slice(st.activeTail.length);
        appendStreamDelta(existing, delta, st, animate);
        st.activeTail = tailText;
        attachDot(container, existing, st.dot);
        st.settled = settled;
        st.blockCount = blocks.length;
        return;
      }
    } else if (tag === "UL" || tag === "OL") {
      const nextItems = Array.from(nextEl.children);
      const nextSettled = nextItems.slice(0, -1).map((li) => li.innerHTML);
      let keepLi = 0;
      while (
        keepLi < st.listSettled.length &&
        keepLi < nextSettled.length &&
        st.listSettled[keepLi] === nextSettled[keepLi] &&
        keepLi < existing.children.length
      ) {
        keepLi++;
      }
      while (existing.children.length > nextItems.length) {
        existing.lastElementChild?.remove();
      }
      for (let i = keepLi; i < nextSettled.length; i++) {
        const li = nextItems[i].cloneNode(true) as HTMLElement;
        const oldLi = existing.children[i];
        if (animate && !oldLi) li.classList.add("stream-block-in");
        if (oldLi) existing.replaceChild(li, oldLi);
        else existing.appendChild(li);
      }
      const nextLastLi = nextItems[nextItems.length - 1] as HTMLElement | undefined;
      if (nextLastLi) {
        const { prefixHtml, tailText } = splitLeaf(nextLastLi);
        const existingLastLi = existing.children[nextItems.length - 1] as HTMLElement | undefined;
        if (
          existingLastLi &&
          keepLi === nextSettled.length &&
          nextItems.length - 1 === st.listSettled.length &&
          st.activeLeafTag === "LI" &&
          prefixHtml === st.activeLeafPrefixHtml &&
          tailText.startsWith(st.activeTail)
        ) {
          const delta = tailText.slice(st.activeTail.length);
          appendStreamDelta(existingLastLi, delta, st, animate);
          st.activeTail = tailText;
          attachDot(container, existing, st.dot);
          st.settled = settled;
          st.blockCount = blocks.length;
          return;
        }
        const newLastLi = nextLastLi.cloneNode(true) as HTMLElement;
        if (animate && !existingLastLi) newLastLi.classList.add("stream-block-in");
        st.dot.remove();
        if (existingLastLi) existing.replaceChild(newLastLi, existingLastLi);
        else existing.appendChild(newLastLi);
        st.listSettled = nextSettled;
        st.activeLeafTag = "LI";
        st.activeLeafPrefixHtml = prefixHtml;
        st.activeTail = tailText;
        st.spanCount = 0;
        attachDot(container, existing, st.dot);
        st.settled = settled;
        st.blockCount = blocks.length;
        return;
      }
    }
  }

  // Fallback replacement when block type/structure changes or block is brand new (PRE, TABLE, BLOCKQUOTE, inline tags settling).
  st.dot.remove();
  let prevPreLeft = 0;
  let prevCodeLeft = 0;
  if (existing && existing.tagName === "PRE" && nextEl.tagName === "PRE") {
    prevPreLeft = existing.scrollLeft;
    prevCodeLeft = existing.firstElementChild?.scrollLeft || 0;
  }
  if (animate && activeIdx >= st.blockCount && (!existing || isNewActiveBlock)) {
    nextEl.classList.add("stream-block-in");
  }
  if (existing) {
    container.replaceChild(nextEl, existing);
  } else {
    container.appendChild(nextEl);
  }
  if (nextEl.tagName === "PRE") {
    if (prevPreLeft) nextEl.scrollLeft = prevPreLeft;
    if (prevCodeLeft && nextEl.firstElementChild) nextEl.firstElementChild.scrollLeft = prevCodeLeft;
  }

  if (nextEl.tagName === "UL" || nextEl.tagName === "OL") {
    const items = Array.from(nextEl.children);
    st.listSettled = items.slice(0, -1).map((li) => li.innerHTML);
    const lastLi = items[items.length - 1] as HTMLElement | undefined;
    if (lastLi) {
      const { prefixHtml, tailText } = splitLeaf(lastLi);
      st.activeLeafTag = "LI";
      st.activeLeafPrefixHtml = prefixHtml;
      st.activeTail = tailText;
    } else {
      st.activeLeafTag = "";
      st.activeLeafPrefixHtml = "";
      st.activeTail = "";
    }
  } else {
    st.listSettled = [];
    if (nextEl.tagName === "P" || nextEl.tagName === "H3") {
      const { prefixHtml, tailText } = splitLeaf(nextEl);
      st.activeLeafTag = nextEl.tagName;
      st.activeLeafPrefixHtml = prefixHtml;
      st.activeTail = tailText;
    } else {
      st.activeLeafTag = "";
      st.activeLeafPrefixHtml = "";
      st.activeTail = "";
    }
  }
  st.spanCount = 0;
  st.settled = settled;
  st.blockCount = blocks.length;
  attachDot(container, nextEl, st.dot);
}
