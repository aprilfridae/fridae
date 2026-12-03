/* Past-chat search in a reply (docs/superpowers/specs/2026-12-02-learning-loop-design.md §6): an AI's chat_search
   call is one step line, "Searched past chats for "menu palette" · 4 chats", that opens in its `.step-more` to the
   chats found, best first. Each shows its title, project and date, the matched line with the matched words in
   `--text` (the rest `--dim`), and Open chat at this message, which opens the chat and finds that message in it.
   The top one also shows the messages around the match. The app sends each chat's words already found and marked
   (chat_search's tool row, app_mcp/tools/chats.rs). */
import { useState } from "preact/hooks";
import type { Part } from "./chatStore";
import { known, openLink, type Link } from "./appTools";
import { findOpen } from "./Find";

export type Past = { q: string; index: number; role: string; snippet: string; marks: [number, number][]; project: string | null; at: number; archived: boolean; some: boolean;
  around?: { role: string; text: string; match: boolean }[] };
type PastLink = Link & { past: Past };

/* a chat_search row: its chips carry what each chat matched */
export const isPastChats = (pt: Part) => Array.isArray(pt.links) && pt.links.some((l: any) => l && l.past);

const FOLD = <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 1.5l3 3-3 3" /></svg>;

/* the matched words of `text` (UTF-16 ranges from the app) in a <mark> */
export function MarkedWords({ text, marks }: { text: string; marks: [number, number][] }) {
  if (!marks || !marks.length) return <>{text}</>;
  const out: any[] = [];
  let at = 0;
  marks.forEach(([a, b], i) => { if (a > at) out.push(text.slice(at, a)); out.push(<mark key={i}>{text.slice(a, b)}</mark>); at = b; });
  if (at < text.length) out.push(text.slice(at));
  return <>{out}</>;
}

/* "Nov 4", with the year when it is not this one */
export function shortDate(secs: number) {
  if (!secs) return "";
  const d = new Date(secs * 1000), now = new Date();
  return d.toLocaleDateString(undefined, d.getFullYear() === now.getFullYear() ? { month: "short", day: "numeric" } : { month: "short", day: "numeric", year: "numeric" });
}

/* open the chat (a chip's own way, so a chat on another computer opens there too), and find the matched message in
   it: Find, as Command+K's "Search every chat" does */
export function openAt(chat: string, snippet: string, marks: [number, number][], from: string) {
  openLink("chat", chat, from);
  const word = marks && marks.length ? snippet.slice(marks[0][0], marks[0][1]) : "";
  if (word) findOpen(word, { chat, near: snippet });
}

function Result({ l, top, from }: { l: PastLink; top: boolean; from: string }) {
  const p = l.past, where = [p.project || "No project", shortDate(p.at), p.archived ? "archived" : ""].filter(Boolean).join(" · ");
  const ctx = top && p.around ? p.around : [];
  const at = ctx.findIndex((m) => m.match);
  const before = at >= 0 ? ctx.slice(0, at) : [], after = at >= 0 ? ctx.slice(at + 1) : [];
  const line = (m: { role: string; text: string }, i: number) => <span key={i}><i>{m.role === "user" ? "you" : "ai"}</i><span class={m.role === "user" ? "m" : ""}>{m.text}</span></span>;
  const can = known("chat", l.id, from);
  return (
    <div class={"pc" + (top ? " top" : "")}>
      <b title={l.title}>{l.title}</b><em>{where}</em>
      {before.length > 0 && <div class="ctx">{before.map(line)}</div>}
      <p><MarkedWords text={p.snippet} marks={p.marks} /></p>
      {after.length > 0 && <div class="ctx">{after.map(line)}</div>}
      {can && <button class="linkish" onClick={() => openAt(l.id, p.snippet, p.marks, from)}>Open chat at this message</button>}
    </div>
  );
}

/* the step line and, opened, the list (its open state kept on the part, so it stays open when the row is drawn again) */
export function PastChats({ pt, from }: { pt: Part; from: string }) {
  const [, redraw] = useState(0);
  const hits = (pt.links as any[]).filter((l) => l && l.past) as PastLink[];
  const p = hits[0].past, n = hits.length;
  const label = (pt.label || "Searched past chats") + " for “" + p.q + "” · " + n + (n === 1 ? " chat" : " chats");
  const open = !!pt.pcOpen;
  return (
    <div class={"app-tool past" + (open ? " open" : "")}>
      <img class="at-mark" src="/logo.png" alt="" width={12} height={12} />
      <button class="step-t at-label" aria-expanded={open ? "true" : "false"} onClick={() => { pt.pcOpen = !open; redraw((x) => x + 1); }}>{label}{FOLD}</button>
      {open && (
        <div class="step-more">
          <div class="pc-list">
            {p.some && <div class="pc-note">No chat had every word; these have some.</div>}
            {hits.map((l, i) => <Result l={l} top={i === 0} from={from} />)}
          </div>
        </div>
      )}
    </div>
  );
}
