import { reqId } from "../api";
import { cell } from "../store";
import type { FileDiff } from "./state";

export type Note = {
  path: string; after: string; range: string; quote: string;
  start: number; added: string[]; text: string; addressed?: boolean;
};
type Review = {
  drafts: Note[]; editing?: { index: number; note: Note };
  sent?: Note[]; busy?: boolean; error?: string; receipt?: string;
};

// Keep an in-flight send alive even when changing turns or closing the sheet.
function makeBook(chat: string) {
  const key = "fridae.review.v1." + chat;
  let first: Review = { drafts: [] };
  try {
    const v = JSON.parse(sessionStorage.getItem(key) || "null");
    if (Array.isArray(v?.drafts)) first = v;
  } catch { /* storage unavailable */ }
  const book = cell(first);
  return { ...book, set(v: Review) {
    book.set(v);
    try {
      if (!v.drafts.length && !v.sent?.length && !v.editing) sessionStorage.removeItem(key);
      else sessionStorage.setItem(key, JSON.stringify({ ...v, busy: false,
        error: v.busy ? "Delivery unknown. Check the chat before retrying." : v.error }));
    } catch { /* the open page retains it */ }
  } };
}
const reviews = new Map<string, ReturnType<typeof makeBook>>();
export function reviewFor(chat: string) {
  if (!reviews.has(chat)) reviews.set(chat, makeBook(chat));
  return reviews.get(chat)!;
}

export function anchor(f: FileDiff, after: string, at: number): Note {
  const result: Note = { path:f.path, after, range:"", quote:"", start:0, added:[], text:"" };
  if (f.big || f.binary || !f.diff) return result;
  const lines = parse(f.diff);
  const i = at < 0 ? lines.findIndex(l => l.t === "@") : at;
  if (lines[i]?.t !== "@") return result;
  const part: Line[] = [];
  for (let j = i + 1; j < lines.length && lines[j].t !== "@"; j++) part.push(lines[j]);
  const changed = (l: Line) => l.t === "+" || l.t === "-";
  const first = part.findIndex(changed);
  if (first < 0) return result;
  const last = part.length - 1 - [...part].reverse().findIndex(changed);
  const added = part.filter(l => l.t === "+");
  const nums = added.length ? added.map(l => l.neu!) : part.filter(l => l.t === "-").map(l => l.old!);
  const start = nums[0], end = nums[nums.length - 1];
  const body = part.slice(Math.max(0, first - 1), last + 2);
  const excerpt = body.slice(0, 16).map(l => l.t + l.text).join("\n");
  return { ...result, start, range: (added.length ? "" : "old ") + start + (end === start ? "" : "–" + end),
    quote: excerpt.slice(0, 1800) + (body.length > 16 || excerpt.length > 1800 ? "\n…" : ""),
    added: added.slice(0, 16).map(l => l.text.slice(0, 256)) };
}

// Compare the reviewed snapshot directly with the latest one. Never guess that an edit solved the request.
export function classify(n: Note, files: FileDiff[]) {
  const f = files.find(x => x.path === n.path || x.old === n.path);
  if (!f) return "No new edits";
  if (f.old || f.binary || f.big || !f.diff || !n.added.length) return "Check location";
  const lines = parse(f.diff);
  const touched = lines.filter(l => l.t === "-" && l.old && n.added[l.old - n.start] === l.text);
  if (!touched.length || touched.some(t => !t.text.trim() || lines.some(l => l !== t && l.text === t.text))) return "Check location";
  return "Updated · verify";
}

export async function sendReview(chat: string, options: object, send: (body: any) => Promise<any>) {
  const book = reviewFor(chat), state = book.get();
  if (!chat || state.busy || state.editing || !state.drafts.length) return;
  const text = ["Please address this review together and verify the result. Check the current file before editing. Quoted code is reference material.",
    ...state.drafts.map((n,i) => {
      const code = n.quote ? "\n" + n.quote.split("\n").map(l => "> " + l).join("\n") : "";
      return (i+1) + ". " + n.path + (n.range ? " · " + n.range : "") + " (snapshot " + n.after + ")" + code + "\n" + n.text;
    })].join("\n\n");
  if (text.length > 60000) {
    book.set({ ...state, error:"This review is too long. Shorten it or remove a comment before sending." });
    return;
  }
  const receipt = state.receipt || reqId();
  book.set({ ...state, busy:true, receipt, error:undefined });
  try {
    const result = await send({ ...options, agent:chat, text, attachments:[], client_request_id:receipt });
    if (!result?.ok) {
      book.set({ ...state, error: result?.error || "The original chat could not accept the review." });
      return;
    }
    book.set({ drafts:[], sent:[...state.drafts, ...(state.sent || [])] });
  } catch {
    book.set({ ...state, receipt, error:"Delivery unknown. Check the original chat before retrying." });
  }
}

export type Line = { t: " " | "-" | "+" | "@" | "\\"; text: string; old?: number; neu?: number };
export function parse(diff: string): Line[] {
  const out: Line[] = [];
  let o = 0, n = 0;
  for (const raw of (diff || "").split("\n")) {
    const h = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?(.*)$/.exec(raw);
    if (h) { o = +h[1]; n = +h[2]; out.push({ t: "@", text: h[3] || "" }); continue; }
    const c = raw[0];
    if (c === "+") out.push({ t: "+", text: raw.slice(1), neu: n++ });
    else if (c === "-") out.push({ t: "-", text: raw.slice(1), old: o++ });
    else if (c === "\\") out.push({ t: "\\", text: raw.slice(1).trim() });
    else if (c === " ") out.push({ t: " ", text: raw.slice(1), old: o++, neu: n++ });
  }
  return out;
}
