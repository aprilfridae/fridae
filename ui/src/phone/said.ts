/* What a chat's card says on a phone besides its name: what it is doing, or how its last answer begins. */
import { app } from "../app/state";
import { tlOf } from "../chat/chatStore";
import type { ThreadCardRow } from "../sidebar/model";

const plain = (md: string) => md.replace(/```[\s\S]*?(```|$)/g, " ").replace(/^\s*\|.*$/gm, " ").replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
  .replace(/^\s{0,3}(#{1,6}|>|[-*+]|\d+\.)\s+/gm, "").replace(/[*_`~]/g, "").replace(/\s+/g, " ").trim();

/** A new chat is named by the first 34 letters of its first message. Where that message is at hand, all of it is shown. */
export function fullName(id: string, name: string): string {
  if (!name || name.length < 30) return name || "New chat";
  const p = app.agents.get(id), first = p ? tlOf(p).rows.find((r) => r.k === "you") : null, said = first ? String(first.text || "").replace(/\s+/g, " ").trim() : "";
  return said.startsWith(name) ? said.slice(0, 120) : name;
}

/* The list is drawn again at every step of every chat at work, and an answer rarely changed in between. */
const cleaned = new Map<string, { from: string; to: string }>();
function opening(id: string, text: string): string {
  const from = text.slice(0, 900), was = cleaned.get(id);
  if (was?.from === from) return was.to;
  const to = plain(from).slice(0, 140);
  cleaned.set(id, { from, to });
  return to;
}
function lastSaid(id: string): string {
  const p = app.agents.get(id), rows = p ? tlOf(p).rows : [];
  for (let i = rows.length - 1; i >= 0 && i > rows.length - 12; i--) {
    const r = rows[i];
    if (r.k !== "turn") continue;
    for (let j = r.parts.length - 1; j >= 0; j--) if (r.parts[j].k === "prose") { const t = opening(id, String(r.parts[j].text || "")); if (t) return t; }
  }
  return "";
}

function asks(id: string): string {
  const p = app.agents.get(id), rows = p ? tlOf(p).rows : [];
  for (let i = rows.length - 1; i >= 0; i--) { const q = rows[i].k === "turn" && rows[i].parts.filter((x: { k: string }) => x.k === "question").pop(); if (q) return String(q.question || ""); }
  return "";
}

/** Only a chat with something to tell has the line: one at work, one that asks, one that finished while you were away. */
export function saidOf(r: ThreadCardRow): string {
  if (r.asking) return asks(r.id) || "Waiting for your answer";
  if (r.live) { const now = app.agents.get(r.id)?.now || ""; return now && now !== "Working" ? now : "Working on it"; }
  return r.unread ? lastSaid(r.id) : "";
}
