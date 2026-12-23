/* Where you are on a phone: one of four tabs, with screens stacked on it and at most one sheet over them.
   Every screen and sheet is a step in the browser's history, so the phone's own back gesture or button undoes exactly
   one of them. The screens are the app's own parts (the chat, Settings) or this folder's pages. */
import { cell, store } from "../store";
import { app } from "../app/state";
import { still } from "../util";
import { onPhone } from "./mode";

export type Tab = "chats" | "projects" | "stats" | "settings";
export type Screen =
  | { k: "chat"; id?: string | null }
  | { k: "map" } | { k: "shorts" } | { k: "newproj" }
  | { k: "project"; path: string } | { k: "setup"; path: string }
  | { k: "changes" } | { k: "jobs" }
  | { k: "settings"; page: string };
type Item = { id: number; screen?: Screen; shut?: () => void };

export const tab = cell<Tab>("chats");
export const items = cell<Item[]>([]);
/** How the last change should move: forward, back, or at once (the phone already showed its own back movement). */
export const move = { back: false, quick: false };
let ids = 0;

/** The part of the page a screen is drawn in. Chat, map, Shorts and New project share the app's stage. */
export const partOf = (s?: Screen) => !s ? "root" : s.k === "chat" || s.k === "map" || s.k === "shorts" || s.k === "newproj" ? "stage" : s.k;
export const topOf = (list = items.get()): Screen | undefined => { for (let i = list.length - 1; i >= 0; i--) if (list[i].screen) return list[i].screen; };
export const showsChat = () => onPhone() && topOf()?.k === "chat";

/* What has to be true in the app for the screen in front, set by phone/link.ts. */
export const link = { enter: (_s: Screen | undefined, _all: Item[]) => {} };

function put(next: Item[], back: boolean, quick = false) {
  move.back = back; move.quick = quick;
  items.set(next);
  link.enter(topOf(next), next);
  match();
}

/* --- the browser's history --- */
let depth = 0, waiting = 0;
const deep = (state: any) => Number(state?.ph) || 0;
/* Brings the history to as many steps as there are items. Going back answers later (popstate); until then nothing else is asked. */
function match() {
  if (waiting) return;
  const want = items.get().length;
  if (depth > want) {
    waiting = window.setTimeout(() => { waiting = 0; depth = items.get().length; match(); }, 700);
    history.go(want - depth);
  } else while (depth < want) history.pushState({ ph: ++depth }, "");
}
export function startHistory() {
  depth = deep(history.state);
  if (onPhone()) match();
  window.addEventListener("popstate", (e) => {
    const ours = !!waiting;
    clearTimeout(waiting); waiting = 0;
    depth = deep(e.state);
    if (!onPhone()) return;
    if (!ours) drop(depth, !!(e as any).hasUAVisualTransition);
    match();
  });
}
function drop(to: number, quick = false) {
  const list = items.get();
  if (list.length <= to) return;
  const gone = list.slice(to), kept = list.slice(0, to);
  put(kept, true, quick);
  for (const g of gone.reverse()) g.shut?.();
}

/* --- moving --- */
/** Shows a screen. One already on the way here is returned to instead of being stacked twice. */
export function show(screen: Screen, quick = false) {
  if (!onPhone()) return;
  const all = items.get(), list = all.filter((i) => i.screen), part = partOf(screen);
  const at = list.findIndex((i) => partOf(i.screen) === part), last = list[list.length - 1];
  /* a plugin's page is a step into Marketplace, not a swap */
  const inside = part === "settings" && last?.screen?.k === "settings" && last.screen.page === "plugins" && (screen as any).page !== "plugins";
  const next = at < 0 || inside ? [...list, { id: ++ids, screen }] : [...list.slice(0, at), { id: list[at].id, screen }];
  put(next, at >= 0 && at < list.length - 1, quick);
  all.filter((i) => i.shut).forEach((i) => i.shut!());
}
export function back() {
  const list = items.get();
  if (!list.length) return;
  if (depth === list.length && !waiting) history.back(); else drop(list.length - 1);
}
/** Back to the tab itself. */
export function home(to?: Tab) {
  if (to && to !== tab.get()) tab.set(to);
  if (items.get().length) drop(0); else link.enter(undefined, []);
}
export function goTab(to: Tab) {
  if (to === tab.get()) { document.querySelector(".ph-tab.on, #ud.ph-front .su-body")?.scrollTo({ top: 0, behavior: still() ? "auto" : "smooth" }); return; }
  tab.set(to);
  link.enter(undefined, []);
}
/** A screen that has served: gone from the stack wherever it is. */
export function leave(k: Screen["k"]) {
  const list = items.get(), at = list.findIndex((i) => i.screen?.k === k);
  if (at >= 0) drop(at);
}

/* --- sheets --- */
export function sheetOpened(shut: () => void): number {
  const id = ++ids;
  items.set([...items.get(), { id, shut }]);
  match();
  return id;
}
export function sheetClosed(id: number) {
  const list = items.get();
  if (!list.some((i) => i.id === id)) return;
  items.set(list.filter((i) => i.id !== id));
  match();
}

/* --- keeping the place over a reload --- */
const KEEP = "ph-place";
export function keepPlace() {
  try { sessionStorage.setItem(KEEP, JSON.stringify({ tab: tab.get(), chat: showsChat() ? store.get().nav.chat : null })); } catch {}
}
export function keptPlace(): { tab?: Tab; chat?: string | null } {
  try { return JSON.parse(sessionStorage.getItem(KEEP) || "{}") || {}; } catch { return {}; }
}
export const frontChat = () => (app.current ? app.agents.get(app.current) : null);
