import { useState } from "preact/hooks";
import type { Part } from "./chatStore";
import { known, openLink, type Link } from "./appTools";
import { findOpen } from "./Find";

export type Past = { q: string; index: number; role: string; snippet: string; marks: [number, number][]; project: string | null; at: number; archived: boolean; some: boolean;
  around?: { role: string; text: string; match: boolean }[] };
type PastLink = Link & { past: Past };

export const isPastChats = (pt: Part) => Array.isArray(pt.links) && pt.links.some((l: any) => l?.past);
const FOLD = <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 1.5l3 3-3 3" /></svg>;

export function MarkedWords({ text, marks }: { text: string; marks: [number, number][] }) {
  if (!marks?.length) return <>{text}</>;
  const out: any[] = [];
  let at = 0;
  marks.forEach(([a, b], i) => { if (a > at) out.push(text.slice(at, a)); out.push(<mark key={i}>{text.slice(a, b)}</mark>); at = b; });
  if (at < text.length) out.push(text.slice(at));
  return <>{out}</>;
}

export function shortDate(secs: number) {
  if (!secs) return "";
  const d = new Date(secs * 1000);
  return d.toLocaleDateString(undefined, d.getFullYear() === new Date().getFullYear() ? { month: "short", day: "numeric" } : { month: "short", day: "numeric", year: "numeric" });
}

export function openAt(chat: string, snippet: string, marks: [number, number][], from: string) {
  openLink("chat", chat, from);
  const word = marks?.length ? snippet.slice(marks[0][0], marks[0][1]) : "";
  if (word) findOpen(word, { chat, near: snippet });
}

function Result({ l, top, from }: { l: PastLink; top: boolean; from: string }) {
  const p = l.past, where = [p.project || "No project", shortDate(p.at), p.archived ? "archived" : ""].filter(Boolean).join(" · ");
  const ctx = top && p.around ? p.around : [], at = ctx.findIndex((m) => m.match);
  const before = at >= 0 ? ctx.slice(0, at) : [], after = at >= 0 ? ctx.slice(at + 1) : [];
  const line = (m: { role: string; text: string }, i: number) => <span key={i}><i>{m.role === "user" ? "you" : "ai"}</i><span class={m.role === "user" ? "m" : ""}>{m.text}</span></span>;
  return (
    <div class={"pc" + (top ? " top" : "")}>
      <b title={l.title}>{l.title}</b><em>{where}</em>
      {before.length > 0 && <div class="ctx">{before.map(line)}</div>}
      <p><MarkedWords text={p.snippet} marks={p.marks} /></p>
      {after.length > 0 && <div class="ctx">{after.map(line)}</div>}
      {known("chat", l.id, from) && <button class="linkish" onClick={() => openAt(l.id, p.snippet, p.marks, from)}>Open chat at this message</button>}
    </div>
  );
}

export function PastChats({ pt, from }: { pt: Part; from: string }) {
  const [, redraw] = useState(0);
  const hits = (pt.links as any[]).filter((l) => l?.past) as PastLink[], p = hits[0].past, n = hits.length, open = !!pt.pcOpen;
  const label = (pt.label || "Searched past chats") + " for “" + p.q + "” · " + n + (n === 1 ? " chat" : " chats");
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
