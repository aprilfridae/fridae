/* The composer's typing help: the predicted next prompt (shown in the empty box, Tab takes it), this chat's earlier
   prompts on Up and Down, and the prompt stash (Ctrl/Cmd+S puts the draft aside, the same key on an empty box
   brings it back). Nothing here runs a model: the prediction comes from the chat's AI after its turn (`suggest`). */
import "./assist.css";
import { H } from "./host";
import { C, fit, text } from "./compose";
import { poke, tlOf } from "./chatStore";
import { clearQuotes, quotesOf, restoreQuotes, type ReplyQuote } from "./quotes";

// ------------------------------------------------------------------------------------ predicted next prompt
const dismissed = new Map<string, string>();
const suggestOn = () => H.status?.prompt_suggestions !== false;

/** The prediction to show for chat `p`, or "" when anything else has a claim on the empty box. */
export function suggestionOf(p: any): string {
  const s = typeof p?.suggest === "string" ? p.suggest : "";
  if (!s || p.busy || !suggestOn() || text() || C.pending.length || C.pop || quotesOf().length) return "";
  if (p.q?.items?.length || recall.at >= 0 || dismissed.get(p.id) === s) return "";
  return s;
}
export function acceptSuggestion(p: any): boolean {
  const s = suggestionOf(p), b = C.box;
  if (!s || !b) return false;
  b.value = s; fit(); b.focus(); b.setSelectionRange(s.length, s.length);
  return true;
}
export function dismissSuggestion(p: any): boolean {
  if (!suggestionOf(p)) return false;
  dismissed.set(p.id, p.suggest); poke();
  return true;
}

// ------------------------------------------------------------------------------------ earlier prompts (Up / Down)
const recall = { chat: "", at: -1, held: "", shown: "" };
const mine = (p: any): string[] => {
  const out: string[] = [];
  for (const r of tlOf(p).rows) if (r.k === "you" && typeof r.text === "string" && r.text.trim() && out[out.length - 1] !== r.text) out.push(r.text);
  return out;
};
export function dropRecall() { if (recall.at >= 0) { recall.at = -1; recall.held = recall.shown = ""; } }

/** Up or Down in the box: walks this chat's earlier prompts. Only from an empty box, or from a prompt it put there. */
export function recallKey(p: any, up: boolean): boolean {
  const b = C.box;
  if (!p || !b || C.pending.length || b.selectionStart !== b.selectionEnd) return false;
  const v = b.value, on = recall.at >= 0 && recall.chat === p.id && v === recall.shown;
  if (!on) { dropRecall(); if (v || !up) return false; }
  // Inside a prompt of several lines the arrows still move the caret: only the first line goes up, the last down.
  if (on && (up ? v.lastIndexOf("\n", b.selectionStart - 1) >= 0 : v.indexOf("\n", b.selectionStart) >= 0)) return false;
  const all = mine(p);
  if (!all.length) return false;
  const at = on ? recall.at + (up ? 1 : -1) : 0;
  if (at >= all.length) return true;
  if (!on) { recall.chat = p.id; recall.held = v; }
  recall.at = at;
  const next = at < 0 ? recall.held : all[all.length - 1 - at];
  recall.shown = at < 0 ? "" : next;
  b.value = next; fit();
  b.setSelectionRange(next.length, next.length);
  if (at < 0) dropRecall();
  return true;
}

// ------------------------------------------------------------------------------------ the stash
const STASH = "fridae_prompt_stash", MOST = 100;
export type Stashed = { text: string; at: number; quotes?: ReplyQuote[] };
function cleanStashedQuotes(value: any): ReplyQuote[] {
  if (!Array.isArray(value)) return [];
  return value
    .filter((q) => q && typeof q.id === "string" && typeof q.text === "string" && q.text.trim())
    .map((q) => ({ id: q.id, text: q.text, comment: typeof q.comment === "string" ? q.comment : "", ...(typeof q.rowKey === "string" ? { rowKey: q.rowKey } : {}) }));
}
export function stashed(): Stashed[] {
  try {
    const v = JSON.parse(localStorage.getItem(STASH) || "[]");
    if (!Array.isArray(v)) return [];
    return v
      .filter((x) => x && typeof x.text === "string")
      .map((x) => {
        const quotes = cleanStashedQuotes(x.quotes);
        return { text: x.text, at: typeof x.at === "number" ? x.at : 0, ...(quotes.length ? { quotes } : {}) };
      });
  } catch { return []; }
}
const keepStash = (list: Stashed[]) => { try { localStorage.setItem(STASH, JSON.stringify(list.slice(0, MOST))); } catch {} };
export function takeStashed(at: number): string {
  const list = stashed(), hit = list.find((x) => x.at === at);
  if (hit) {
    keepStash(list.filter((x) => x !== hit));
    if (hit.quotes?.length) restoreQuotes(hit.quotes);
  }
  return hit?.text || "";
}
/** Puts the draft (and its quotes) aside and empties the box. Answers how many prompts wait in the stash. */
export function stashDraft(): number {
  const b = C.box, v = b?.value || "";
  if (!b) return 0;
  const attached = quotesOf();
  if (!v.trim() && !attached.length) return 0;
  const quotes = clearQuotes();
  const sig = (x: { text: string; quotes?: ReplyQuote[] }) => JSON.stringify([x.text, x.quotes || []]);
  const entry: Stashed = { text: v, at: Date.now(), ...(quotes.length ? { quotes } : {}) };
  const list = [entry, ...stashed().filter((x) => sig(x) !== sig(entry))];
  keepStash(list);
  b.value = ""; dropRecall(); fit();
  return Math.min(list.length, MOST);
}
