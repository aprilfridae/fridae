/* How the server's page says things: plain words made of what the server reports. */
import type { Routine, Work } from "./data";

export const plural = (n: number, one: string) => `${n} ${one}${n === 1 ? "" : "s"}`;
const list = (parts: string[]) => parts.length < 2 ? parts[0] || "" : parts.slice(0, -1).join(", ") + " and " + parts[parts.length - 1];

/** "2 chats and 1 script" */
export function workWords(work: readonly Work[]): string {
  const chats = work.filter((w) => w.kind === "chat").length, scripts = work.length - chats;
  return list([chats && plural(chats, "chat"), scripts && plural(scripts, "script")].filter(Boolean) as string[]);
}
/** What a restart would stop, by name. */
export function stopWords(work: readonly Work[], most = 6): string {
  const names = work.slice(0, most).map((w) => `“${w.name || "Untitled"}”`);
  return list(work.length > most ? [...names, `${work.length - most} more`] : names);
}
/** "6 days", for how long it runs */
export function runsFor(secs: number): string {
  const min = Math.max(0, Math.floor(secs / 60)), h = Math.floor(min / 60), d = Math.floor(h / 24);
  return d ? plural(d, "day") : h ? plural(h, "hour") : min ? plural(min, "minute") : "less than a minute";
}

const when = (at: number, now: number) => {
  const d = new Date(at * 1000), today = new Date(now * 1000), time = d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  if (d.toDateString() === today.toDateString()) return time;
  const day = Math.abs(at - now) < 6 * 86400 ? d.toLocaleDateString(undefined, { weekday: "short" }) : d.toLocaleDateString(undefined, { day: "numeric", month: "short" });
  return `${day} ${time}`;
};
const FAILS = new Set(["error", "timeout", "circuit_open"]);
export const failed = (r: Routine) => !r.running && (r.gave_up || FAILS.has(r.status || ""));
/** "Upkeep · every day at 08:00 · next Tue 08:00" */
export function routineWords(r: Routine, now: number): string {
  const last = r.running ? "running now" : failed(r) ? (r.gave_up ? "stopped after failing" : "last run failed") + (r.error ? ": " + r.error.split("\n")[0].slice(0, 120) : "") : r.last ? "last ran " + when(r.last, now) : "";
  const next = r.running ? "" : !r.enabled ? "off" : r.next ? "next " + when(r.next, now) : "";
  return [r.project, r.schedule, last, next].filter(Boolean).join(" · ");
}
