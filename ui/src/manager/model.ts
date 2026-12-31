/* A project's manager: one chat of the project that the user tells what they need. It starts the other chats, follows
   them and reports back. The server keeps which chat it is, who runs it and its jobs (app-rs/src/manager); this is the
   page's copy, for the sidebar, the jobs over the message box and the project's panel. */
import { api } from "../api";
import { cell, store, type Chat } from "../store";
import type { Private } from "../chat/SecretCard";
import { at, bare, machineOf, withM } from "../remote/route";

import { isServer } from "./servers";
import type { Bill, Limits, RequestCost } from "./jobCost";
export type JobState = "waiting" | "working" | "needs" | "done" | "stopped" | "failed";
const STATES: readonly string[] = ["waiting", "working", "needs", "done", "stopped", "failed"];
export type Job = { cost?: Bill; id: string; title: string; chat: string; state: JobState; note: string; after: string[]; at: number;
  checked?: boolean;
  verification?: {state:string;number?:number;url?:string;result?:string};
  decisions?: {card:string;state:string;at:number;after:string[]}[];
  /** the Bot does it itself, and with what; else a chat does */ own?: "browser" | "mail" | "account";
  /** the computer it is done on, when that is not the Bot's own; `asleep`: that one cannot be reached now */ far?: { name: string; asleep: boolean } };
/** What a job's chat asks the user, for the Bot's chat to show: an AI's question, a change it may only make with a yes, or a
 *  password or key that no chat may hold (`private`). */
export type Ask = { job: string; chat: string; kind: "question" | "allow" | "secret"; card: string; private?: Private; /** the job's */ title: string;
  /** when it is the user's (ms, by this computer's clock): the Bot may answer a question first */ due: number;
  question: string; why: string; options: { label: string; description?: string }[]; other: boolean; name: string; text: string; allow: string;
  /** its job is on another computer than the Bot: the answer goes by way of the Bot's */ far?: boolean };
export type Manager = { limits?:Limits; request?:string; requests?:RequestCost[]; /** what names it here: its project's path, and more for one that is not the project's first */ key: string; project: string; id: string; /** what the user made it for */ role: string; name: string; on: boolean; chat: string; /** "fridae" for one of the user's AIs, else the service its Bot lives on */ by: string; at_once: number; jobs: Job[]; asks: Ask[]; /** what it is doing, in its own words; "" when it says nothing */ status: string; /** chats can be moved to it and taken back: an older app cannot */ moves: boolean; /** its service takes work */ ready: boolean; /** that service answers in its chat too, and not one of the user's AIs */ there: boolean;
  /** what it is there */ bot?: { name: string; state: "new" | "making" | "ready" | "failed"; error?: string };
  /** what makes the project the same on every computer it is on (its name) */ share: string;
  /** the user wrote to it, or it has jobs */ used: boolean; /** it is one of the user's Grok Bots, not only to become one */ made: boolean;
  /** the project's Bot is another computer's, by this key; "" when it is this one */ twin: string };
const SEP = "\x1f";
export const keyOf = (project: string, id: string) => (id ? project + SEP + id : project);
/** Whether it is a Bot: a service does what needs a browser or an account for it. */
export const byBot = (m: Manager) => !!m.bot;

/** By project path, only those that are on. */
export const managers = cell<Record<string, Manager>>({});
/** Whether this computer's app has managers at all: an older one gets this page before its own update. */
export const managersReady = cell<Record<string, boolean>>({});

/** What a Bot has running by the clock, or started by a webhook (`waits`). Times in seconds; `next` is null for that and while it is paused. */
export type Due = { id: string; name: string; project: string; chat: string; next: number | null; last: number | null; made: number; ok: boolean; running: boolean; when: string; waits?: boolean };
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
  if (!d.next) return d.waits ? { state: "next", time: "webhook", at: Infinity } : { state: "off", time: "paused", at: Infinity };
  return { state: "next", time: d.next - now < 6 * 86400 ? ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][new Date(d.next * 1000).getDay()] : new Date(d.next * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short" }), at: d.next };
}
/** "2 h 40 min", "12 min", "3 days": how long until then. */
export function until(at: number, now: number): string {
  const min = Math.max(1, Math.round((at - now) / 60)), h = Math.floor(min / 60);
  return min < 60 ? `${min} min` : h < 24 ? `${h} h${min % 60 ? ` ${min % 60} min` : ""}` : Math.round(h / 24) === 1 ? "1 day" : `${Math.round(h / 24)} days`;
}
/** How far it is on the way to its next time, 0 to 1, since it last ran. */
export const wayTo = (from: number, at: number, now: number) => at > from ? Math.min(1, Math.max(0, (now - from) / (at - from))) : 0;

const nameOfProject = (path: string) => store.get().projects.find((p) => p.path === path)?.name || bare(path).split(/[\\/]/).filter(Boolean).pop() || "";
/** A job's chat as this page names it. `m`: the Bot's computer. One on a third computer has that one in front already, and
 *  may be on the very computer that shows this page; "" when the page has no way to it. */
function chatHere(m: string, chat: string, far: any): string {
  if (!chat) return "";
  if (!far) return withM(m, chat);
  const on = String(far.machine || ""), id = chat.slice(on.length + 1);
  return on === store.get().hereId ? id : machineOf(chat) === on ? chat : "";
}
const read = (m: string, x: any): Manager => ({
  key: keyOf(withM(m, String(x.project || "")), String(x.id || "")), id: String(x.id || ""), role: String(x.role || ""), name: String(x.name || x.bot?.name || ""), project: withM(m, String(x.project || "")), on: x.on === true, chat: x.chat ? withM(m, x.chat) : "", by: String(x.by || "fridae"),
  limits:x.limits, request:x.request, requests:Array.isArray(x.requests) ? x.requests : [],
  at_once: Number(x.at_once) || 3, ready: x.ready === true, there: x.there ?? String(x.by || "fridae") !== "fridae", ...(x.bot ? { bot: x.bot } : null), twin: "",
  // (a computer whose app is older says none of this: a project's name, a Bot's jobs and where it answers say it as well)
  share: String(x.share ?? nameOfProject(withM(m, String(x.project || "")))).trim().toLowerCase(), used: x.used ?? (Array.isArray(x.jobs) && x.jobs.length > 0), made: x.made ?? (x.there === true && x.bot?.state === "ready"),
  jobs: (Array.isArray(x.jobs) ? x.jobs : []).map((j: any) => ({
    cost:j.cost, id: String(j.id), title: String(j.title || "Job"), chat: chatHere(m, String(j.chat || ""), j.far), state: STATES.includes(j.state) ? j.state : "stopped", note: String(j.note || ""),
    ...(typeof j.checked==="boolean" ? {checked:j.checked} : null),
    ...(j.verification?.state ? {verification:j.verification} : null),
    ...(Array.isArray(j.decisions) ? {decisions:j.decisions} : null),
    after: Array.isArray(j.after) ? j.after : [], at: Number(j.at) || 0, ...(j.own ? { own: j.own } : null),
    ...(j.far ? { far: { name: String(j.far.name || "another computer"), asleep: j.far.asleep === true } } : null),
  })),
  status: String(x.status || ""), moves: typeof x.status === "string",
  asks: (Array.isArray(x.asks) ? x.asks : []).map((a: any) => ((far) => ({
    ...(far ? { far: true } : null), job: String(a.job), chat: chatHere(m, String(a.chat), far), kind: a.kind === "allow" || (a.kind === "secret" && a.private) ? a.kind as "allow" | "secret" : "question" as const, card: String(a.card), title: String(a.title || "Job"), due: Date.now() + (Number(a.in) || 0) * 1000,
    question: String(a.question || ""), why: String(a.why || ""), options: Array.isArray(a.options) ? a.options : [], other: a.other !== false, name: String(a.name || ""), text: String(a.text || ""), allow: String(a.allow || "Allow"), ...(a.private ? { private: a.private } : null),
  }))((x.jobs || []).find((j: any) => j.id === a.job)?.far)),
});

/** Without a connected Grok Bot there are no Bots on the page at all: what a project had is then an ordinary chat. */
const shows = (v: Manager) => v.on && byBot(v) && v.ready;

const reached = (m: string) => !m || !!store.get().machines.find((x) => x.id === m)?.online;
/** When a chat was made: its id says so. */
const born = (chat: string) => Number(/^c(\d+)/.exec(bare(chat))?.[1] || Infinity);
/** A project that is on several computers has one Bot: of those that can be reached the one that was used; of two such, or
 *  none, the one that was made on Grok Bot, then the oldest. Every computer's page comes to the same one that way. Another computer's for that project is its
 *  `twin`: no Bot on the page, and when nothing was ever said to it its chat is not listed either. Only across computers: two
 *  projects of one name on the same computer are two, and what the user added themselves always shows. */
export function unique(all: Record<string, Manager>): Record<string, Manager> {
  const near = (m: Manager) => reached(machineOf(m.key));
  const best = new Map<string, Manager>();
  const before = (a: Manager, b: Manager) => (+near(b) - +near(a) || +b.used - +a.used || +isServer(machineOf(b.key)) - +isServer(machineOf(a.key)) || +b.made - +a.made || born(a.chat) - born(b.chat) || (a.key < b.key ? -1 : 1)) < 0;
  for (const v of Object.values(all)) if (v.share && !v.id) { const b = best.get(v.share); if (!b || before(v, b)) best.set(v.share, v); }
  const out: Record<string, Manager> = {};
  for (const [k, v] of Object.entries(all)) {
    const b = v.id ? undefined : best.get(v.share);
    out[k] = { ...v, twin: b && machineOf(b.key) !== machineOf(k) ? b.key : "" };
  }
  return out;
}
/** The Bot a project has, which may be on another computer. */
export const botOf = (all: Record<string, Manager>, key: string): Manager | null => { const m = all[key]; return (m?.twin && all[m.twin]) || m || null; };

/** Another computer's Bot for the same project that the user wrote to as well: it is the project's when this one goes. */
export const heirOf = (all: Record<string, Manager>, key: string): Manager | null => Object.values(all).find((m) => m.twin === key && m.used) || null;

/** What other computers keep ready for the same project, which nobody ever wrote to. They go when the project's Bot does: one
 *  of them would take its place on the page at once. */
export const twinsOf = (all: Record<string, Manager>, key: string): Manager[] => Object.values(all).filter((m) => m.twin === key && !m.used);

/** The page's copy changes here. What the Bot has its moment for is looked at again once that is over. */
let nextLook: ReturnType<typeof setTimeout> | undefined;
function show(all: Record<string, Manager>) {
  managers.set(unique(all));
  clearTimeout(nextLook);
  const now = Date.now(), later = Object.values(all).flatMap((m) => m.asks).map((a) => a.due).filter((t) => t > now);
  if (later.length) nextLook = setTimeout(() => show({ ...managers.get() }), Math.min(...later) - now + 5);
}

function put(m: string, list: any[]) {
  const next: Record<string, Manager> = {};
  for (const [k, v] of Object.entries(managers.get())) if (machineOf(k) !== m) next[k] = v;
  for (const x of list) { const v = read(m, x); if (shows(v)) next[v.key] = v; }
  show(next);
}

/* a computer that went to sleep, or came back: another one's Bot may be the project's now */
let online = "";
store.subscribe(() => {
  const now = store.get().machines.map((m) => m.id + +!!m.online + +!!m.server).join() + +!!store.get().status?.web_mode + store.get().hereId;
  if (now === online) return;
  online = now;
  show(managers.get());
  // (whether this page has a way to a job's chat goes by the computers it knows)
  if (Object.values(managers.get()).some((m) => m.jobs.some((j) => j.far))) loadAllManagers();
});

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
  show(next);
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

export const managerOf = (project: string): Manager | null => botOf(managers.get(), project);
/** All of a project's, its first one first. */
export const managersOf = (all: Record<string, Manager>, project: string): Manager[] => Object.values(all).filter((m) => m.project === project).sort((a, b) => +!!a.id - +!!b.id);
export const managerByChat = (all: Record<string, Manager>, chat: string): Manager | null =>
  (chat && Object.values(all).find((m) => m.chat === chat)) || null;

/** The Bot that leads a chat: it is one of its jobs. */
export const leadOf = (all: Record<string, Manager>, chat: string): Manager | null =>
  (chat && Object.values(all).find((m) => m.jobs.some((j) => j.chat === chat))) || null;
/** The Bots a chat can be moved to: its project's, on the chat's own computer. */
export const takersOf = (all: Record<string, Manager>, chat: Chat): Manager[] =>
  !chat.project || chat.helper || chat.persistent || chat.agentOwner || leadOf(all, chat.id) || managerByChat(all, chat.id) ? [] : managersOf(all, chat.project).filter((m) => m.moves && !m.twin);

/** What a Bot's jobs ask of the user now. What holds a job up (an Allow card closes by itself in minutes) comes first. */
export const asksDue = (m: Manager): Ask[] => m.asks.filter((a) => a.due <= Date.now() && m.jobs.some((j) => j.id === a.job)).sort((a, b) => +(b.kind !== "question") - +(a.kind !== "question"));
/** The card in front: the one that was there, as long as it is open (the user may be typing in it), else the first. */
export const frontAsk = (due: readonly Ask[], was: string): Ask | null => due.find((a) => a.card === was) || due[0] || null;

/** What a job is at, from its own state, what it asks and what its chat is doing now. */
export function jobNow(j: Job, jobs: readonly Job[], chat?: Chat, ask?: Ask): { state: JobState; words: string; since: number } {
  if (ask && ask.due > Date.now()) return { state: "working", words: "Looking for an answer first", since: 0 };
  if (ask) return { state: "needs", words: ask.kind === "allow" ? "Waits for your yes: " + ask.name : ask.kind === "secret" ? "Needs from you: " + ask.name : ask.question, since: 0 };
  if (chat?.asking) return { state: "needs", words: j.note && j.state === "needs" ? j.note : "Has a question for you", since: 0 };
  if (j.state === "working" && j.own) return { state: "working", words: j.note || "Working", since: j.at * 1000 };
  if (j.state === "working") return { state: "working", words: (chat?.busy && chat.doing) || (chat?.busy ? "Working" : j.note || "Handing over its work"), since: chat?.busy ? chat.since || 0 : 0 };
  if (j.state === "waiting") {
    // (one that had begun says itself what it waits for)
    if (j.note) return { state: "waiting", words: j.note, since: 0 };
    const first = j.after.map((id) => jobs.find((x) => x.id === id)).filter((x) => x && x.state !== "done") as Job[];
    return { state: "waiting", words: first.length ? "Starts after " + first.map((x) => x.title).join(" and ") : j.far?.asleep ? `Starts when ${j.far.name} is back` : "Starts when a chat is free", since: 0 };
  }
  if (j.state === "needs") return { state: "needs", words: j.note || "Needs you", since: 0 };
  if (j.state === "failed") return { state: "failed", words: j.note || "Stopped with an error", since: 0 };
  if (j.state === "stopped") return { state: "stopped", words: j.note || "Stopped", since: 0 };
  return { state: "done", words: j.note || "Done", since: 0 };
}

export type Counts = Record<JobState, number>;
export function countJobs(m: Manager, chats: readonly Chat[]): Counts {
  const n: Counts = { waiting: 0, working: 0, needs: 0, done: 0, stopped: 0, failed: 0 };
  for (const j of m.jobs) n[jobNow(j, m.jobs, chats.find((c) => c.id === j.chat), m.asks.find((a) => a.job === j.id)).state]++;
  return n;
}
/** What a project's Bot shows on its face. `busy`: it is at work on a message itself. */
export function moodOf(m: Manager, n: Counts, busy = false): "calm" | "busy" | "needs" | "asleep" {
  return m.bot?.state === "making" ? "asleep" : n.needs ? "needs" : n.working || busy ? "busy" : "calm";
}
/** "3 working · 1 needs you · 2 waiting", the part that counts first; "" with nothing open. */
export function countWords(n: Counts): string {
  return [n.needs && `${n.needs} ${n.needs === 1 ? "needs" : "need"} you`, n.working && `${n.working} working`, n.waiting && `${n.waiting} waiting`, n.failed && `${n.failed} failed`, n.stopped && `${n.stopped} stopped`]
    .filter(Boolean).join(" · ");
}
/** A Bot's line in the sidebar: what needs the user, else its own words, else how its jobs stand. */
export const lineOf = (m: Manager, n: Counts) => (n.needs ? "" : m.status) || countShort(n);
/** The same for a narrow row: only what matters most, "1 needs you · 2 working". */
export const countShort = (n: Counts) => countWords(n.needs || n.working ? { ...n, waiting: 0, stopped: 0, failed: 0 } : n);
const ORDER: Record<JobState, number> = { needs: 0, working: 1, waiting: 2, failed: 3, stopped: 4, done: 5 };
export const inOrder = (jobs: readonly Job[], chats: readonly Chat[], asks: readonly Ask[] = []) =>
  jobs.map((j) => { const chat = chats.find((c) => c.id === j.chat); return { job: j, chat, now: jobNow(j, jobs, chat, asks.find((a) => a.job === j.id)) }; })
    .sort((a, b) => ORDER[a.now.state] - ORDER[b.now.state] || (a.now.state === "done" ? b.job.at - a.job.at : a.job.at - b.job.at));

export const projectName = (path: string) => store.get().projects.find((p) => p.path === path)?.name || bare(path).split(/[\\/]/).filter(Boolean).pop() || "this project";
