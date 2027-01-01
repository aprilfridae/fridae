/* The Bots page: every project's Bots in the sidebar's place, and above them the Chief of Staff, who knows them all and hands work
   on. The middle is the ordinary chat of the Bot that is picked. Bots live on a Linux server (app-rs/src/openmausbot): this page's
   own computer when it is one, else one that is linked. Anywhere else there are none. */
import { api } from "../api";
import { host } from "../host";
import { managerByChat, managers, type Manager } from "../manager/model";
import { loadMachines } from "../remote/remote";
import { at, machineOf, nameOf, withM } from "../remote/route";
import { remember, remembered } from "../saved";
import { cell, store, type Chat } from "../store";

/** How the Bots' engine stands on a computer that has it. `chief`: its chat, once it was opened. */
export type Engine = { m: string; on: boolean; doing: string; error: string; chief: string; version?: string; /** the Bots' own computers: `most` at once */ computers?: { ready: boolean; doing: boolean; error: string; most: number } };
/** By computer; "" is this page's own. Only those that have it. */
export const engines = cell<Record<string, Engine>>({});
export const CHIEF = "Chief of Staff";
export const hasEngine = (path: string) => !!engines.get()[machineOf(path)];
/** The one whose Chief the page shows: this computer's, else a linked one that can be reached. */
export function home(all = engines.get()): Engine | null {
  const up = (e: Engine) => !e.m || !!store.get().machines.find((x) => x.id === e.m)?.online;
  const list = Object.values(all).sort((a, b) => +!!a.m - +!!b.m || a.m.localeCompare(b.m));
  return list.find(up) || list[0] || null;
}
export const isChief = (chat: string | null | undefined) => !!chat && Object.values(engines.get()).some((e) => e.chief === chat);

async function ask(m: string) {
  const [s, b]: any[] = await Promise.all([api(at(m, "/api/openmausbot")).catch(() => null), api(at(m, "/api/bots")).catch(() => null)]), all = { ...engines.get() };
  if (!s) return;   // (not reached: what was known stays)
  if (s.has !== true) delete all[m];
  else { const chat = (b?.bots?.services || []).find((x: any) => x.kind === "openmausbot")?.chat; all[m] = { m, on: !!s.on, doing: String(s.doing || ""), error: String(s.error || ""), version: s.version, computers: s.computers, chief: chat ? withM(m, chat) : all[m]?.chief || "" }; }
  if (JSON.stringify(all) !== JSON.stringify(engines.get())) engines.set(all);
}
export async function loadEngines() {
  if (!store.get().machines.length) await loadMachines();
  await Promise.all(["", ...store.get().machines.filter((x) => x.online).map((x) => x.id)].map(ask));
}
let up = "", soon = 0;
store.subscribe(() => { const now = store.get().machines.map((x) => x.id + +!!x.online).join(); if (now !== up && booted) { up = now; void loadEngines(); } });
/** The engine came up, or went (`openmausbot` event), on computer `m`. */
export const engineChanged = (m = "") => { clearTimeout(soon); soon = window.setTimeout(() => void ask(m), 120); };

const ON = "bots-page", LAST = "bots-chat";
export const botsPage = cell(remembered(ON) === "1");
/** The chat's Bot is one of those that the page lists. */
const listed = (chat: string) => isChief(chat) || !!managerByChat(managers.get(), chat);

let before: { proj: string | null; chat: string | null } | null = null, booted = false;
const turn = (on: boolean) => { botsPage.set(on); remember(ON, on ? "1" : ""); };

export async function enterBots() {
  if (!botsPage.get()) {
    const n = store.get().nav;
    if (n.view !== "chat") host.setView("chat");
    before = { proj: n.proj ?? n.home, chat: n.chat };
    turn(true);
  }
  await loadEngines();
  const last = remembered(LAST) || "";
  if (last && listed(last)) { if (botsPage.get()) host.openChatById(last); return; }
  await openChief();
}
export async function openChief() {
  const e = home();
  let chat = e?.chief || "", why = "";
  if (e && !chat) {
    const r: any = await api(at(e.m, "/api/bots"), { open: "openmausbot" }).catch(() => null);
    if (r?.ok && r.chat) { chat = withM(e.m, r.chat); engines.set({ ...engines.get(), [e.m]: { ...e, chief: chat } }); } else why = r?.error || `${nameOf(e.m)} can't be reached right now. Try again when it's back.`;
  }
  if (!botsPage.get()) return;
  const first = Object.values(managers.get()).find((x) => x.chat && !x.twin);
  if (chat || first) host.openChatById(chat || first!.chat); else leaveBots();
  if (why) host.sayTop(why);
}
/** Back to the chats, where they were left. */
export function leaveBots() {
  if (!botsPage.get()) return;
  turn(false);
  const b = before;
  before = null;
  if (b?.chat && !isChief(b.chat) && store.get().chats.some((c) => c.id === b.chat)) host.openChat(b.chat);
  else host.showProject(b?.proj ?? store.get().nav.home ?? "", "chat");
}
/** A chat came in front (app/nav.ts), or something that is none (""): the page goes with its Bots, and only with them. */
export function came(chat: string) {
  if (!booted) return;
  if (isChief(chat) && !botsPage.get()) { const n = store.get().nav; before = { proj: n.proj ?? n.home, chat: n.chat }; turn(true); }
  if (!botsPage.get()) return;
  if (listed(chat)) remember(LAST, chat); else { before = null; turn(false); }
}
/** The app is up. `elsewhere`: it was opened at something of its own. */
export function bootBots(elsewhere: boolean) {
  booted = true;
  if (elsewhere) turn(false); else if (botsPage.get()) { void enterBots(); return; }
  void loadEngines();
}

// ------------------------------------------------------------------------------------------------------- how they stand

/** The Chief's line in the list. */
export function chiefLine(e: Engine, chat?: Chat): { words: string; needs: boolean } {
  if (chat?.asking) return { words: "Has a question for you", needs: true };
  if (chat?.busy) return { words: chat.doing || "Working", needs: false };
  if (e.m && !store.get().machines.find((x) => x.id === e.m)?.online) return { words: `${nameOf(e.m)} can't be reached`, needs: false };
  return { words: e.on ? "Ask me about any project" : e.doing || (e.error ? "Not running right now" : "Starting"), needs: false };
}

export type Part = { m: string; teams: { project: string; bots: Manager[] }[] };
/** By computer, the Chief's first; on each the projects by name, and in each the first Bot before the others. */
export function teams(all: Record<string, Manager>, first: string, name: (path: string) => string): Part[] {
  const parts = new Map<string, Map<string, Manager[]>>();
  for (const x of Object.values(all)) {
    if (x.twin || !x.chat) continue;
    const m = machineOf(x.project), on = parts.get(m) || new Map<string, Manager[]>();
    on.set(x.project, [...(on.get(x.project) || []), x]);
    parts.set(m, on);
  }
  return [...parts].sort(([a], [b]) => +(b === first) - +(a === first) || a.localeCompare(b)).map(([m, on]) => ({
    m, teams: [...on].map(([project, list]) => ({ project, bots: list.sort((a, b) => +!!a.id - +!!b.id || a.name.localeCompare(b.name)) })).sort((a, b) => name(a.project).localeCompare(name(b.project))),
  }));
}
