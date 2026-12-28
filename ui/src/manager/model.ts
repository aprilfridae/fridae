/* A project's manager: one chat of the project that the user tells what they need. It starts the other chats, follows
   them and reports back. The server keeps which chat it is, who runs it and its jobs (app-rs/src/manager); this is the
   page's copy, for the sidebar, the jobs over the message box and the project's panel. */
import { api } from "../api";
import { cell, store, type Chat } from "../store";
import { at, bare, machineOf, withM } from "../remote/route";

export type JobState = "waiting" | "working" | "needs" | "done" | "stopped";
export type Job = { id: string; title: string; chat: string; state: JobState; note: string; after: string[]; at: number;
  /** the Bot does it itself, and with what; else a chat does */ own?: "browser" | "mail" | "account" };
export type Manager = { /** what names it here: its project's path, and more for one that is not the project's first */ key: string; project: string; id: string; /** what the user made it for */ role: string; name: string; on: boolean; chat: string; /** "fridae" for one of the user's AIs, else the service its Bot lives on */ by: string; at_once: number; jobs: Job[]; /** its service takes work */ ready: boolean; /** that service answers in its chat too, and not one of the user's AIs */ there: boolean;
  /** what it is there */ bot?: { name: string; state: "new" | "making" | "ready" | "failed"; error?: string };
  /** what makes the project the same on every computer it is on (its name) */ share?: string;
  /** the same project's Bot is shown from another computer, so this one is not shown */ twin?: boolean };
const SEP = "\x1f";
export const keyOf = (project: string, id: string) => (id ? project + SEP + id : project);
/** Whether it is a Bot: a service does what needs a browser or an account for it. */
export const byBot = (m: Manager) => !!m.bot;

/** By project path, only those that are on. */
export const managers = cell<Record<string, Manager>>({});
/** Whether this computer's app has managers at all: an older one gets this page before its own update. */
export const managersReady = cell<Record<string, boolean>>({});

/** What a Bot has running by the clock. Times in seconds; `next` is null while it is paused. */
export type Due = { id: string; name: string; project: string; chat: string; next: number | null; last: number | null; made: number; ok: boolean; running: boolean; when: string };
/** By computer ("" for this one). */
export const due = cell<Record<string, Due[]>>({});
/** A Bot's own: those reported to a further Bot's chat are that one's, all others the project's first one's; the next first. */
export function dueOf(m: Manager, all: Record<string, Due[]>, chats: readonly string[]): Due[] {
  const mine = (all[machineOf(m.project)] || []).filter((d) => d.project === m.project && (m.id ? d.chat === m.chat : !chats.includes(d.chat)));
  return mine.sort((a, b) => (a.next ?? Infinity) - (b.next ?? Infinity));
}
const HM = (t: number) => { const d = new Date(t * 1000); return d.getHours() + ":" + String(d.getMinutes()).padStart(2, "0"); };
const dayOf = (t: number) => new Date(t * 1000).toDateString();
/** Its line: today's ones by the clock, with a tick once they ran; the others by their day. */
export function dueLine(d: Due, now: number): { state: "ran" | "failed" | "running" | "next" | "off"; time: string; at: number } {
  if (d.running) return { state: "running", time: "now", at: now };
  const today = dayOf(now), ran = !!d.last && dayOf(d.last) === today;
  if (d.next && dayOf(d.next) === today) return { state: ran && !d.ok ? "failed" : "next", time: HM(d.next), at: d.next };
  if (ran) return { state: d.ok ? "ran" : "failed", time: HM(d.last!), at: d.last! };
  if (!d.next) return { state: "off", time: "paused", at: Infinity };
  return { state: "next", time: d.next - now < 6 * 86400 ? ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][new Date(d.next * 1000).getDay()] : new Date(d.next * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short" }), at: d.next };
}
/** "2 h 40 min", "12 min", "3 days": how long until then. */
export function until(at: number, now: number): string {
  const min = Math.max(1, Math.round((at - now) / 60)), h = Math.floor(min / 60);
  return min < 60 ? `${min} min` : h < 24 ? `${h} h${min % 60 ? ` ${min % 60} min` : ""}` : Math.round(h / 24) === 1 ? "1 day" : `${Math.round(h / 24)} days`;
}
/** How far it is on the way to its next time, 0 to 1, since it last ran. */
export const wayTo = (from: number, at: number, now: number) => at > from ? Math.min(1, Math.max(0, (now - from) / (at - from))) : 0;

const read = (m: string, x: any): Manager => ({
  key: keyOf(withM(m, String(x.project || "")), String(x.id || "")), id: String(x.id || ""), role: String(x.role || ""), name: String(x.name || x.bot?.name || ""), project: withM(m, String(x.project || "")), on: x.on === true, chat: x.chat ? withM(m, x.chat) : "", by: String(x.by || "fridae"),
  at_once: Number(x.at_once) || 3, ready: x.ready === true, there: x.there ?? String(x.by || "fridae") !== "fridae", ...(x.bot ? { bot: x.bot } : null), ...(x.share ? { share: String(x.share) } : null),
  jobs: (Array.isArray(x.jobs) ? x.jobs : []).map((j: any) => ({
    id: String(j.id), title: String(j.title || "Job"), chat: j.chat ? withM(m, j.chat) : "", state: j.state, note: String(j.note || ""),
    after: Array.isArray(j.after) ? j.after : [], at: Number(j.at) || 0, ...(j.own ? { own: j.own } : null),
  })),
});

/** Without a connected Grok Bot there are no Bots on the page at all: what a project had is then an ordinary chat. */
const shows = (v: Manager) => v.on && byBot(v) && v.ready;

/** A project on several computers has one Bot: the one here is shown, and another computer's for the same project is a
 *  twin that is not (its chat is not listed either). Only across computers: two projects here that share a name are both shown. */
export function unique(all: Record<string, Manager>): Record<string, Manager> {
  const kept = new Map<string, string[]>(), out: Record<string, Manager> = {};
  const order = Object.keys(all).sort((a, b) => +(machineOf(a) !== "") - +(machineOf(b) !== ""));
  for (const k of order) {
    const v = all[k], s = v.share || "", on = machineOf(k);
    if (!s) { out[k] = { ...v, twin: false }; continue; }
    const ms = kept.get(s) || [];
    const twin = ms.some((x) => x !== on);
    out[k] = { ...v, twin };
    if (!twin) kept.set(s, [...ms, on]);
  }
  return out;
}

function put(m: string, list: any[]) {
  const next: Record<string, Manager> = {};
  for (const [k, v] of Object.entries(managers.get())) if (machineOf(k) !== m) next[k] = v;
  for (const x of list) { const v = read(m, x); if (shows(v)) next[v.key] = v; }
  managers.set(unique(next));
}

export async function loadManagers(m = "") {
  let r: any = null;
  try { r = await api(at(m, "/api/manager")); } catch {}
  const ready = !!r && Array.isArray(r.managers);
  if (managersReady.get()[m] !== ready) managersReady.set({ ...managersReady.get(), [m]: ready });
  if (ready) put(m, r.managers);
  if (ready) due.set({ ...due.get(), [m]: (Array.isArray(r.due) ? r.due : []).map((d: any) => ({ ...d, project: withM(m, String(d.project)), chat: d.chat ? withM(m, d.chat) : "" })) });
}

/** This computer's and every connected one's, as the project list is. */
export function loadAllManagers() {
  for (const m of ["", ...store.get().machines.filter((x) => x.online).map((x) => x.id)]) void loadManagers(m);
}

/** The bus says a project's manager changed: the event carries it whole (a chat's time passes in the page itself). */
export function onManagerEvent(e: any) {
  const m = machineOf(e.project);
  const next = { ...managers.get() }, v = read(m, { ...e.manager, project: bare(e.project) });
  if (shows(v)) next[v.key] = v; else delete next[v.key];
  managers.set(unique(next));
}

/** `key`: a project's path means its first one. */
export async function askManager(key: string, body: Record<string, unknown>): Promise<any> {
  const [project, bot] = key.split(SEP);
  const m = machineOf(project);
  let r: any;
  try { r = await api(at(m, "/api/manager"), { ...body, project: bare(project), ...(bot ? { bot } : {}) }); } catch { r = null; }
  if (r?.manager) onManagerEvent({ project, manager: r.manager });
  return r || { ok: false, error: "The app did not answer." };
}

export const managerOf = (project: string): Manager | null => managers.get()[project] || null;
/** All of a project's, its first one first. */
export const managersOf = (all: Record<string, Manager>, project: string): Manager[] => Object.values(all).filter((m) => m.project === project).sort((a, b) => +!!a.id - +!!b.id);
export const managerByChat = (all: Record<string, Manager>, chat: string): Manager | null =>
  (chat && Object.values(all).find((m) => m.chat === chat)) || null;

/** What a job is at, from its own state and what its chat is doing now. */
export function jobNow(j: Job, jobs: readonly Job[], chat?: Chat): { state: JobState; words: string; since: number } {
  if (chat?.asking) return { state: "needs", words: j.note && j.state === "needs" ? j.note : "Has a question for you", since: 0 };
  if (j.state === "working" && j.own) return { state: "working", words: j.note || "Working", since: j.at * 1000 };
  if (j.state === "working") return { state: "working", words: (chat?.busy && chat.doing) || (chat?.busy ? "Working" : j.note || "Handing over its work"), since: chat?.busy ? chat.since || 0 : 0 };
  if (j.state === "waiting") {
    const first = j.after.map((id) => jobs.find((x) => x.id === id)).filter((x) => x && x.state !== "done") as Job[];
    return { state: "waiting", words: first.length ? "Starts after " + first.map((x) => x.title).join(" and ") : "Starts when a chat is free", since: 0 };
  }
  if (j.state === "needs") return { state: "needs", words: j.note || "Needs you", since: 0 };
  if (j.state === "stopped") return { state: "stopped", words: j.note || "Stopped", since: 0 };
  return { state: "done", words: j.note || "Done", since: 0 };
}

export type Counts = Record<JobState, number>;
export function countJobs(m: Manager, chats: readonly Chat[]): Counts {
  const n: Counts = { waiting: 0, working: 0, needs: 0, done: 0, stopped: 0 };
  for (const j of m.jobs) n[jobNow(j, m.jobs, chats.find((c) => c.id === j.chat)).state]++;
  return n;
}
/** What a project's Bot shows on its face. `busy`: it is at work on a message itself. */
export function moodOf(m: Manager, n: Counts, busy = false): "calm" | "busy" | "needs" | "asleep" {
  return m.bot?.state === "making" ? "asleep" : n.needs ? "needs" : n.working || busy ? "busy" : "calm";
}
/** "3 working · 1 needs you · 2 waiting", the part that counts first; "" with nothing open. */
export function countWords(n: Counts): string {
  return [n.needs && `${n.needs} ${n.needs === 1 ? "needs" : "need"} you`, n.working && `${n.working} working`, n.waiting && `${n.waiting} waiting`, n.stopped && `${n.stopped} stopped`]
    .filter(Boolean).join(" · ");
}
/** The same for a narrow row: only what matters most, "1 needs you · 2 working". */
export const countShort = (n: Counts) => countWords(n.needs || n.working ? { ...n, waiting: 0, stopped: 0 } : n);
const ORDER: Record<JobState, number> = { needs: 0, working: 1, waiting: 2, stopped: 3, done: 4 };
export const inOrder = (jobs: readonly Job[], chats: readonly Chat[]) =>
  jobs.map((j) => { const chat = chats.find((c) => c.id === j.chat); return { job: j, chat, now: jobNow(j, jobs, chat) }; })
    .sort((a, b) => ORDER[a.now.state] - ORDER[b.now.state] || (a.now.state === "done" ? b.job.at - a.job.at : a.job.at - b.job.at));

export const projectName = (path: string) => store.get().projects.find((p) => p.path === path)?.name || bare(path).split(/[\\/]/).filter(Boolean).pop() || "this project";
