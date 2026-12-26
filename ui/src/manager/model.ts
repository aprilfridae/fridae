/* A project's manager: one chat of the project that the user tells what they need. It starts the other chats, follows
   them and reports back. The server keeps which chat it is, who runs it and its jobs (app-rs/src/manager); this is the
   page's copy, for the sidebar, the jobs over the message box and the project's panel. */
import { api } from "../api";
import { cell, store, type Chat } from "../store";
import { at, bare, machineOf, withM } from "../remote/route";

export type JobState = "waiting" | "working" | "needs" | "done" | "stopped";
export type Job = { id: string; title: string; chat: string; state: JobState; note: string; after: string[]; at: number };
export type Grok = { hook: string; hook_key: string; address: string; door: string; key: boolean; heard: number; sent: number; error: string };
export type Manager = { project: string; on: boolean; chat: string; by: "fridae" | "grok"; at_once: number; jobs: Job[]; grok: Grok };

/** By project path, only those that are on. */
export const managers = cell<Record<string, Manager>>({});
/** Whether this computer's app has managers at all: an older one gets this page before its own update. */
export const managersReady = cell<Record<string, boolean>>({});

const NO_GROK: Grok = { hook: "", hook_key: "", address: "", door: "", key: false, heard: 0, sent: 0, error: "" };
const read = (m: string, x: any): Manager => ({
  project: withM(m, String(x.project || "")), on: x.on === true, chat: x.chat ? withM(m, x.chat) : "", by: x.by === "grok" ? "grok" : "fridae",
  at_once: Number(x.at_once) || 3, grok: { ...NO_GROK, ...(x.grok || {}) },
  jobs: (Array.isArray(x.jobs) ? x.jobs : []).map((j: any) => ({
    id: String(j.id), title: String(j.title || "Job"), chat: j.chat ? withM(m, j.chat) : "", state: j.state, note: String(j.note || ""),
    after: Array.isArray(j.after) ? j.after : [], at: Number(j.at) || 0,
  })),
});

function put(m: string, list: any[]) {
  const next: Record<string, Manager> = {};
  for (const [k, v] of Object.entries(managers.get())) if (machineOf(k) !== m) next[k] = v;
  for (const x of list) { const v = read(m, x); if (v.on) next[v.project] = v; }
  managers.set(next);
}

export async function loadManagers(m = "") {
  let r: any = null;
  try { r = await api(at(m, "/api/manager")); } catch {}
  const ready = !!r && Array.isArray(r.managers);
  if (managersReady.get()[m] !== ready) managersReady.set({ ...managersReady.get(), [m]: ready });
  if (ready) put(m, r.managers);
}

/** This computer's and every connected one's, as the project list is. */
export function loadAllManagers() {
  for (const m of ["", ...store.get().machines.filter((x) => x.online).map((x) => x.id)]) void loadManagers(m);
}

/** The bus says a project's manager changed: the event carries it whole (a chat's time passes in the page itself). */
export function onManagerEvent(e: any) {
  const m = machineOf(e.project);
  const next = { ...managers.get() }, v = read(m, { ...e.manager, project: bare(e.project) });
  if (v.on) next[v.project] = v; else delete next[v.project];
  managers.set(next);
}

export async function askManager(project: string, body: Record<string, unknown>): Promise<any> {
  const m = machineOf(project);
  let r: any;
  try { r = await api(at(m, "/api/manager"), { ...body, project: bare(project) }); } catch { r = null; }
  if (r?.manager) onManagerEvent({ project, manager: r.manager });
  return r || { ok: false, error: "The app did not answer." };
}

export const managerOf = (project: string): Manager | null => managers.get()[project] || null;
export const managerByChat = (all: Record<string, Manager>, chat: string): Manager | null =>
  (chat && Object.values(all).find((m) => m.chat === chat)) || null;

/** What a job is at, from its own state and what its chat is doing now. */
export function jobNow(j: Job, jobs: readonly Job[], chat?: Chat): { state: JobState; words: string; since: number } {
  if (chat?.asking) return { state: "needs", words: j.note && j.state === "needs" ? j.note : "Has a question for you", since: 0 };
  if (j.state === "working") return { state: "working", words: (chat?.busy && chat.doing) || (chat?.busy ? "Working" : "Handing over its work"), since: chat?.busy ? chat.since || 0 : 0 };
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

/** The newest Grok among an AI's models, thinking hard but not the pricier fast kind: "" when it has none. */
export function newestGrok(models: readonly (readonly string[])[] = []): string {
  const found = models.map(([id]) => ({ id, m: /(?:^|-)grok-(\d+)(?:\.(\d+))?(?:-(low|medium|high|xhigh))?$/.exec(id) })).filter((x) => x.m)
    .map(({ id, m }) => ({ id, v: Number(m![1]) * 1000 + Number(m![2] || 0), e: ["high", undefined, "medium", "xhigh", "low"].indexOf(m![3] as any) }));
  return found.sort((a, b) => b.v - a.v || a.e - b.e)[0]?.id || "";
}
