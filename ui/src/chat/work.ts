/* What a turn did on its way to the answer, read from the turn's parts in the order it happened: its thoughts and the
   tools it used. WorkLog.tsx draws it. */
import { elapsed } from "../util";

export type Step = { t: string; d: string; call: string; out: string; bad?: boolean; app?: boolean; open: boolean };
export type Entry = { key: string; k: "thought"; text: string } | { key: string; k: "step"; step: Step };
type Parts = readonly { id: number; k: string; text?: string; list?: Step[]; [more: string]: any }[];

/* The app's own waiting lines ("Making the summary") pass through the live line but are not something the AI did. */
const own = (s: Step) => !s.app && !!String(s.t || s.d || "").trim();

export const hasWork = (parts: Parts): boolean =>
  parts.some((p) => (p.k === "thinking" && !!String(p.text || "").trim()) || (p.k === "steps" && !!p.list?.some(own)));

export function workOf(parts: Parts): Entry[] {
  const out: Entry[] = [];
  for (const p of parts) {
    if (p.k === "thinking") { const text = String(p.text || "").trim(); if (text) out.push({ key: "t" + p.id, k: "thought", text }); }
    else if (p.k === "steps") p.list?.forEach((step, i) => { if (own(step)) out.push({ key: "s" + p.id + "." + i, k: "step", step }); });
  }
  return out;
}

/** The short form, for the bar over the chat: no seconds once there is an hour. */
export function spell(secs: number): string {
  const s = Math.max(0, Math.floor(secs)), h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60);
  return h ? `${h}h ${m}m` : m ? `${m}m ${s % 60}s` : `${s}s`;
}

/** The line a finished turn keeps. `took` is 0 for turns from before their length was written down; one of those that
    did no work has nothing to say. */
export function pastWords(parts: Parts, took: number): string {
  let steps = 0;
  for (const p of parts) if (p.k === "steps") steps += p.list?.filter(own).length || 0;
  const thought = !steps && hasWork(parts);
  if (!steps && !thought && took <= 0) return "";
  const verb = thought ? "Thought" : "Worked", time = took > 0 ? ` for ${elapsed(Math.max(1, took))}` : "";
  return verb + time + (steps ? ` · ${steps} ${steps === 1 ? "step" : "steps"}` : "");
}
