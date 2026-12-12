/* How chats are sorted in the sidebar: Pinned, Active, Working, Snoozed and Settled, with unread, snooze and groups.
   The server keeps each chat's unread flag, snooze time, group and root (the chat it was forked from or started by);
   they arrive in the saved-chats reply as `org` and change live with the `org` event. */
import { api, TOKEN } from "../api";
import { cell, store } from "../store";
import { host } from "../host";
import { machineOf } from "../remote/route";
import { redraw } from "./fold";

export type Org = { unread?: boolean; snooze?: number; group?: string | null; root?: string | null };
export type SecId = "pinned" | "active" | "working" | "snoozed" | "settled";
export const SECTIONS: [SecId, string][] = [["pinned", "Pinned"], ["active", "Active"], ["working", "Working"], ["snoozed", "Snoozed"], ["settled", "Settled"]];
export const SETTLED_FIRST = 20;

const NONE: Org = {};
export const orgMap = (saved: any): Record<string, Org> => (saved && saved.org) || {};
export const orgOf = (saved: any, id: string): Org => orgMap(saved)[id] || NONE;
export const snoozedNow = (o: Org, now = Date.now() / 1000) => !!o.snooze && o.snooze > now;
/** Whether this computer's Fridae keeps unread, snooze and groups (3.0.14 and later send `org` with the saved chats).
    An older one gets this page through the UI update before its own update: then those actions are not offered,
    since its server would answer "not found" (2026-12-12, Snooze on a Mac still on 3.0.13). */
export const orgReady = (saved: any) => !!saved && typeof saved === "object" && "org" in saved;

/* A line about something done in the sidebar, shown at the foot of the list where it was done, never in the chat
   that happens to be open ("it makes this pop out of whatever chat im already in", 2026-12-12). */
export const sideNote = cell<{ text: string; n: number }>({ text: "", n: 0 });
export const saySide = (text: string) => sideNote.set({ text, n: sideNote.get().n + 1 });
const OLDER = "Fridae on this computer needs an update for this.";

/** The `org` event: one chat's values changed on the server. Gives the saved reply with that chat's values put in,
    or null when nothing changed. */
export function withOrgEvent(saved: any, e: any): any {
  const was: Org = orgOf(saved, e.agent), next: Org = {};
  if (e.unread) next.unread = true;
  if (e.snooze > 0) next.snooze = e.snooze;
  if (typeof e.group === "string") next.group = e.group;
  if (typeof e.root === "string" && e.root) next.root = e.root;
  if (was.unread === next.unread && was.snooze === next.snooze && was.group === next.group && was.root === next.root) return null;
  const org = { ...orgMap(saved) };
  if (Object.keys(next).length) org[e.agent] = next; else delete org[e.agent];
  return { ...saved, org };
}

/* Which sections and groups are folded: kept between visits. Snoozed and Settled start folded. */
const SHUT_FIRST: Record<string, boolean> = { snoozed: true, settled: true };
let folds: Record<string, boolean> = {};
try {
  const f = JSON.parse(localStorage.getItem("side-sections") || "{}");
  if (f && typeof f === "object") folds = f;
} catch {}
export const secOpen = (key: string) => (key in folds ? folds[key] : !SHUT_FIRST[key]);
export function setSecOpen(key: string, on: boolean) {
  if (on === !SHUT_FIRST[key]) delete folds[key]; else folds[key] = on;
  try { localStorage.setItem("side-sections", JSON.stringify(folds)); } catch {}
}
export const settledAll = { on: false };

async function call(endpoint: string, body: any, fail: string): Promise<boolean> {
  let r: any;
  try { r = await api(endpoint, body); } catch { r = null; }
  if (!r?.ok) { saySide(r?.error === "not found" ? OLDER : r?.error || fail); return false; }
  await host.reloadSaved();
  return true;
}

/* A chat the user marked unread by hand while it is in front stays unread until they go to another chat. */
let keptUnread: string | null = null;
export const setUnread = (id: string, on: boolean) => { keptUnread = on ? id : null; return call("/api/chat-unread", { id, on }, "Could not change that chat."); };
export const setGroup = (id: string, group: string | null) => call("/api/chat-group", { id, group }, "Could not change the chat's group.");
export const snoozeChat = (id: string, until: number) => call("/api/chat-snooze", { id, until }, until ? "Could not snooze the chat." : "Could not wake the chat.");

/* Reading a chat clears its unread mark: when it is the one in front and the window is showing. */
const reading = new Set<string>();
export function markRead(id: string | null) {
  if (id !== keptUnread) keptUnread = null;
  if (!id || id === keptUnread || machineOf(id) || reading.has(id) || document.visibilityState !== "visible") return;
  if (!orgReady(store.get().saved) || !orgOf(store.get().saved, id).unread) return;
  reading.add(id);
  void api("/api/chat-unread", { id, on: false }).then(() => host.reloadSaved(), () => {}).then(() => reading.delete(id));
}

/* Snooze times. */
const at = (d: Date, h: number) => { d.setHours(h, 0, 0, 0); return d; };
const clock = (d: Date) => d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
const DAY = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
export function snoozeChoices(now = new Date()): { label: string; when: string; until: number }[] {
  const soon = new Date(now.getTime() + 3 * 3600e3);
  const tomorrow = at(new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1), 9);
  const toMonday = ((8 - now.getDay()) % 7) || 7;
  const monday = at(new Date(now.getFullYear(), now.getMonth(), now.getDate() + toMonday), 9);
  return [
    { label: "In 3 hours", when: clock(soon), until: soon.getTime() / 1000 },
    { label: "Tomorrow", when: clock(tomorrow), until: tomorrow.getTime() / 1000 },
    { label: "Next week", when: DAY[monday.getDay()] + " " + clock(monday), until: monday.getTime() / 1000 },
  ];
}
/** "5:10 PM" today, "Tomorrow 9:00", "Mon 9:00", else "Dec 28". */
export function wakeLabel(until: number, now = new Date()): string {
  const d = new Date(until * 1000), days = Math.round((at(new Date(d), 0).getTime() - at(new Date(now), 0).getTime()) / 864e5);
  const hm = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }).replace(/\s?[AP]M$/i, "");
  if (days <= 0) return clock(d);
  if (days === 1) return "Tomorrow " + hm;
  if (days < 7) return DAY[d.getDay()] + " " + hm;
  return d.toLocaleDateString([], { month: "short", day: "numeric" });
}

/* Settle: close a chat (it stays saved, under Settled). The rows leave at once and the close itself waits five
   seconds, so Undo is exact: nothing was stopped or closed yet. Settling more while that wait runs adds to the same
   batch and starts the wait again. `done` is the short while after the close was sent, when the notice is gone but
   the rows stay hidden until the server has answered. */
export type Settling = { ids: string[]; names: string[]; n: number; done: boolean };
export const settling = cell<Settling>({ ids: [], names: [], n: 0, done: false });
let settleTimer = 0;
const UNDO_MS = 5000;
const clear = (n: number) => { if (settling.get().n !== n) return; settling.set({ ids: [], names: [], n: n + 1, done: false }); redraw.poke(); };

/* The close, sent so that it still goes out while the page is being left. */
async function closeChat(id: string): Promise<boolean> {
  try {
    const r = await fetch("/api/remove", {
      method: "POST", keepalive: true, body: JSON.stringify({ agent: id }),
      headers: { "X-Fridae-Web": "1", "Content-Type": "application/json", ...(TOKEN ? { "X-Token": TOKEN } : {}) },
    });
    return !!(await r.json())?.ok;
  } catch { return false; }
}

function commit() {
  const cur = settling.get();
  if (!cur.ids.length || cur.done) return;
  clearTimeout(settleTimer);
  settling.set({ ...cur, done: true });
  void Promise.all(cur.ids.map(closeChat)).then((oks) => {
    const failed = cur.names.filter((_, i) => !oks[i]);
    if (failed.length) saySide(failed.length === 1 ? `Could not settle “${failed[0]}”.` : `Could not settle ${failed.length} chats.`);
    /* the rows come back only after the list has heard which chats are closed */
    window.setTimeout(() => clear(cur.n), failed.length ? 0 : 400);
  });
}
export function settleChats(ids: string[]) {
  const s = store.get(), cur = settling.get(), pending = cur.done ? [] : cur.ids;
  const open = ids.filter((id) => !pending.includes(id) && s.chats.some((c) => c.id === id));
  if (!open.length) return;
  clearTimeout(settleTimer);
  const names = open.map((id) => s.chats.find((c) => c.id === id)?.name || "Chat");
  settling.set({ ids: [...pending, ...open], names: [...(cur.done ? [] : cur.names), ...names], n: cur.n + 1, done: false });
  redraw.poke();
  settleTimer = window.setTimeout(commit, UNDO_MS);
}
export function undoSettle() {
  const cur = settling.get();
  if (!cur.ids.length || cur.done) return;
  clearTimeout(settleTimer);
  clear(cur.n);
}
/** The wait holds while the pointer or the keyboard is on the notice, and starts again when it leaves. */
export function holdSettle(on: boolean) {
  const cur = settling.get();
  if (!cur.ids.length || cur.done) return;
  clearTimeout(settleTimer);
  if (!on) settleTimer = window.setTimeout(commit, UNDO_MS);
}
window.addEventListener("pagehide", commit);

/** Every hand-made group's name in use, for "Add to group…". */
export function groupNames(): string[] {
  const out = new Set<string>();
  for (const o of Object.values(orgMap(store.get().saved))) if (o.group) out.add(o.group);
  return [...out].sort((a, b) => a.localeCompare(b));
}
