/* The Bots page: every project's Bots and leads in the sidebar's place, and above them the master Bot, who is to be found nowhere else
   (app-rs/src/master.rs). The middle is the ordinary chat of the Bot that is picked. */
import { api } from "../api";
import { host } from "../host";
import { managerByChat, managers, type Manager } from "../manager/model";
import { isServer, servers, type Server } from "../manager/servers";
import { loadMachines } from "../remote/remote";
import { at, machineOf, withM } from "../remote/route";
import { remember, remembered } from "../saved";
import { cell, store, type Chat } from "../store";

/** Something a Bot was given: by the master, or by a lead to its crew. */
export type Order = { id: string; from: string; chat: string; name: string; title: string; state: string; note: string; at: number; over: number };
/** `there`: whether the computer it lives on knows of one; null until it answered. */
export type Master = { m: string; there: boolean | null; chat: string; status: string; orders: Order[] };
const NONE: Master = { m: "", there: null, chat: "", status: "", orders: [] };
export const master = cell<Master>(NONE);
export const isMaster = (chat: string | null | undefined) => !!chat && master.get().chat === chat;

const ON = "bots-page", LAST = "bots-chat";
export const botsPage = cell(remembered(ON) === "1");

/** With a Linux server the master is that one's, also while it can't be reached. Without one it is this computer's. */
async function home(): Promise<Server | null> {
  if (!store.get().status?.web_mode && !store.get().machines.length) await loadMachines();
  return servers()[0] || null;
}

export function readMaster(m: string, r: any): Master {
  if (!r?.ok || typeof r.chat !== "string") return { ...NONE, m, there: false };
  const chat = (v: any) => (typeof v === "string" && v ? withM(m, v) : ""), num = (v: any) => Number(v) || 0;
  return { m, there: true, chat: chat(r.chat), status: String(r.status || ""), orders: (Array.isArray(r.orders) ? r.orders : []).map((o: any) => ({
    id: String(o.id), from: chat(o.from), chat: chat(o.chat), name: String(o.name || "Bot"), title: String(o.title || "Work"), state: String(o.state || ""), note: String(o.note || ""), at: num(o.at), over: num(o.over) })) };
}

let asked = 0;
export async function loadMaster(action?: "open"): Promise<any> {
  const mine = ++asked, at_ = await home(), m = at_?.m || "";
  let r: any = null;
  if (at_ && !at_.online) { if (mine === asked && master.get().m !== m) master.set({ ...NONE, m }); return { ok: false, error: `${at_.name} can't be reached right now, and the master Bot is on it. Try again when it's back.` }; }
  try { r = await api(at(m, "/api/master"), action && { action }); } catch {}
  // (no answer at all: what was known stays)
  if (mine === asked && (r || master.get().m !== m)) master.set(readMaster(m, r));
  return r;
}
let soon = 0;
/** It or one of its orders changed (`master` event). */
export const masterChanged = () => { clearTimeout(soon); soon = window.setTimeout(() => void loadMaster(), 120); };

/** The chat's Bot is one of those that the page lists. */
const listed = (chat: string) => isMaster(chat) || !!managerByChat(managers.get(), chat);

let before: { proj: string | null; chat: string | null } | null = null, booted = false;
const turn = (on: boolean) => { botsPage.set(on); remember(ON, on ? "1" : ""); };

export async function enterBots() {
  if (!botsPage.get()) {
    const n = store.get().nav;
    if (n.view !== "chat") host.setView("chat");
    before = { proj: n.proj ?? n.home, chat: n.chat };
    turn(true);
  }
  await loadMaster();
  const last = remembered(LAST) || "";
  if (last && listed(last)) { if (botsPage.get()) host.openChatById(last); return; }
  await openMaster();
}
export async function openMaster() {
  const r = master.get().chat ? null : await loadMaster("open"), { chat, there } = master.get();
  if (!botsPage.get()) return;
  if (chat) { host.openChatById(chat); return; }
  const first = Object.values(managers.get()).find((x) => x.chat && !x.twin);
  if (first) { host.openChatById(first.chat); if (r?.error) host.sayTop(r.error); } else { leaveBots(); host.sayTop(there !== false ? r?.error || "The master Bot could not be opened." : "The Bots need a newer Fridae on the computer they live on."); }
}
/** Back to the chats, where they were left. */
export function leaveBots() {
  if (!botsPage.get()) return;
  turn(false);
  const b = before;
  before = null;
  if (b?.chat && !isMaster(b.chat) && store.get().chats.some((c) => c.id === b.chat)) host.openChat(b.chat);
  else host.showProject(b?.proj ?? store.get().nav.home ?? "", "chat");
}
/** A chat came in front (app/nav.ts), or something that is none (""): the page goes with its Bots, and only with them. */
export function came(chat: string) {
  if (!booted) return;
  if (isMaster(chat) && !botsPage.get()) { const n = store.get().nav; before = { proj: n.proj ?? n.home, chat: n.chat }; turn(true); }
  if (!botsPage.get()) return;
  if (listed(chat)) remember(LAST, chat); else { before = null; turn(false); }
}
/** The app is up. `elsewhere`: it was opened at something of its own. */
export function bootBots(elsewhere: boolean) {
  booted = true;
  if (elsewhere) turn(false); else if (botsPage.get()) void enterBots();
}

// ------------------------------------------------------------------------------------------------------- how they stand

const OPEN = new Set(["working", "needs"]);
const some = (names: string[]) => (names.length > 2 ? names.length + " Bots" : names.join(" and "));
/** The master's line in the list. */
export function masterLine(x: Master, chat?: Chat): { words: string; needs: boolean } {
  const mine = x.orders.filter((o) => o.from === x.chat), named = (s: string) => some([...new Set(mine.filter((o) => o.state === s).map((o) => o.name))]);
  if (chat?.asking) return { words: "Has a question for you", needs: true };
  if (chat?.busy) return { words: chat.doing || "Working", needs: false };
  const needs = named("needs"), working = named("working");
  if (needs) return { words: needs + (needs.includes(" and ") || / Bots$/.test(needs) ? " need you" : " needs you"), needs: true };
  return { words: x.status || (working ? "Waits for " + working : "Your right hand"), needs: false };
}
/** What a Bot was given last that is not over. */
export const orderOf = (x: Master, chat: string): Order | undefined => x.orders.filter((o) => o.chat === chat && OPEN.has(o.state)).sort((a, b) => b.at - a.at)[0];

/** One computer's. `bots`: it is a server, so they are Bots; else they are leads. */
export type Part = { m: string; bots: boolean; teams: { project: string; lead: Manager | null; crew: Manager[] }[] };
/** By computer, the master's first and servers before others; on each the projects by name, each first one with its crew. */
export function teams(all: Record<string, Manager>, first: string, name: (path: string) => string): Part[] {
  const parts = new Map<string, Map<string, Manager[]>>();
  for (const x of Object.values(all)) {
    if (x.twin || !x.chat) continue;
    const m = machineOf(x.project), on = parts.get(m) || new Map<string, Manager[]>();
    on.set(x.project, [...(on.get(x.project) || []), x]);
    parts.set(m, on);
  }
  return [...parts].sort(([a], [b]) => +(b === first) - +(a === first) || +isServer(b) - +isServer(a) || a.localeCompare(b)).map(([m, on]) => ({
    m, bots: isServer(m), teams: [...on].map(([project, list]) => ({ project, lead: list.find((x) => !x.id) || null, crew: list.filter((x) => x.id).sort((a, b) => a.name.localeCompare(b.name)) }))
      .sort((a, b) => name(a.project).localeCompare(name(b.project))),
  }));
}
