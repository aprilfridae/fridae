/* Quoted passages attached to the message box. They live beside the draft, per chat (or "draft" before a chat
   exists), and are folded into the outgoing Markdown when the message is sent. */

export type ReplyQuote = {
  id: string;
  text: string;
  comment: string;
  rowKey?: string;
};

const MAX_QUOTES = 8;
const MAX_QUOTE_CHARS = 4000;
const MAX_COMMENT_CHARS = 1000;

const byChat = new Map<string, ReplyQuote[]>();
let activeChat: () => string | null | undefined = () => null;
let seq = 0;

/** Wires the default chat key (the visible composer's chat, or null for a draft). */
export function setQuoteChatKey(resolve: () => string | null | undefined) {
  activeChat = resolve;
}

export function quoteKey(chatKey?: string): string {
  const key = chatKey ?? activeChat();
  return key && key.length ? key : "draft";
}

function cleanQuoteText(text: string): string {
  return String(text ?? "").trim().slice(0, MAX_QUOTE_CHARS);
}

function cleanComment(comment: string): string {
  return String(comment ?? "").trim().slice(0, MAX_COMMENT_CHARS);
}

function nextId(): string {
  seq += 1;
  return `q${Date.now().toString(36)}${seq.toString(36)}`;
}

export function quotesOf(chatKey?: string): ReplyQuote[] {
  const list = byChat.get(quoteKey(chatKey));
  return list ? list.slice() : [];
}

export function addQuote(text: string, rowKey?: string, chatKey?: string): ReplyQuote {
  const clean = cleanQuoteText(text);
  if (!clean) return { id: "", text: "", comment: "" };
  const key = quoteKey(chatKey);
  let list = byChat.get(key);
  if (!list) {
    list = [];
    byChat.set(key, list);
  }
  const same = list.find((q) => q.text === clean);
  if (same) {
    if (rowKey) same.rowKey = rowKey;
    return { ...same };
  }
  const quote: ReplyQuote = { id: nextId(), text: clean, comment: "", ...(rowKey ? { rowKey } : {}) };
  list.push(quote);
  while (list.length > MAX_QUOTES) list.shift();
  return { ...quote };
}

export function setQuoteComment(id: string, comment: string, chatKey?: string) {
  const list = byChat.get(quoteKey(chatKey));
  const quote = list?.find((q) => q.id === id);
  if (quote) quote.comment = cleanComment(comment);
}

export function removeQuote(id: string, chatKey?: string) {
  const key = quoteKey(chatKey), list = byChat.get(key);
  if (!list) return;
  const next = list.filter((q) => q.id !== id);
  if (next.length) byChat.set(key, next);
  else byChat.delete(key);
}

/** Removes and returns this chat's quotes so an unsent message can put them back. */
export function clearQuotes(chatKey?: string): ReplyQuote[] {
  const key = quoteKey(chatKey), list = byChat.get(key) || [];
  byChat.delete(key);
  return list.slice();
}

export function restoreQuotes(items: ReplyQuote[], chatKey?: string) {
  if (!Array.isArray(items) || !items.length) return;
  const key = quoteKey(chatKey);
  const existing = byChat.get(key) || [];
  const seen = new Set(existing.map((q) => q.id));
  const restored: ReplyQuote[] = [];
  for (const item of items) {
    if (!item || typeof item.text !== "string") continue;
    const text = cleanQuoteText(item.text);
    if (!text) continue;
    const id = item.id || nextId();
    if (seen.has(id)) continue;
    seen.add(id);
    restored.push({
      id,
      text,
      comment: cleanComment(item.comment || ""),
      ...(item.rowKey ? { rowKey: item.rowKey } : {}),
    });
  }
  if (!restored.length) return;
  byChat.set(key, restored.concat(existing).slice(0, MAX_QUOTES));
}

/** The outgoing message: each quote as a Markdown blockquote, its optional comment, then the typed body. */
export function formatQuotesForMessage(quotes: ReplyQuote[], body: string): string {
  const parts: string[] = [];
  for (const quote of quotes || []) {
    const text = cleanQuoteText(quote?.text || "");
    if (text) {
      const lines = text.split(/\r?\n/).map((line) => (line.trim() ? `> ${line.trimEnd()}` : ">"));
      parts.push(lines.join("\n"));
    }
    const comment = String(quote?.comment ?? "").trim();
    if (comment) parts.push(`Comment: ${comment}`);
  }
  const rest = String(body ?? "").trim();
  if (rest) parts.push(rest);
  return parts.join("\n\n");
}
