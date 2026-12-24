/* Where you are on a phone: one of the dock's places, with screens stacked on it and at most one thing lying over them
   (a tray, a drawer, a menu). Every screen, and whatever lies over it, is a step in the browser's history, so the phone's
   own back gesture or button undoes exactly one of them. */
import { useEffect, useRef } from "preact/hooks";
import { cell, store } from "../store";
import { still } from "../util";
import { onPhone } from "./mode";

export type Tab = "chats" | "shorts" | "map" | "stats" | "settings";
export type Screen = { k: "chat"; id?: string | null } | { k: "newproj" } | { k: "settings"; page: string };
type Item = { id: number; screen?: Screen; shut?: () => void };

export const tab = cell<Tab>("chats");
export const items = cell<Item[]>([]);
/** How the last change should move: forward, back, or at once (the phone already showed its own back movement). */
export const move = { back: false, quick: false };
let ids = 0;

/** The part of the page a screen is drawn in. A chat and New project share the app's stage. */
export const partOf = (s?: Screen) => (!s ? "root" : s.k === "settings" ? "settings" : "stage");
export const topOf = (list = items.get()): Screen | undefined => { for (let i = list.length - 1; i >= 0; i--) if (list[i].screen) return list[i].screen; };
export const showsChat = () => onPhone() && topOf()?.k === "chat";

/** The chat being deleted or archived from its own screen: the list comes back for it, not the chat the app turns to
 *  next (phone/link.ts). A chat that moves to another computer goes away for a moment too, and that one is followed. */
export const leaving = { chat: "" };
export const leaveChat = (id: string) => { const top = topOf(); leaving.chat = onPhone() && top?.k === "chat" && top.id === id ? id : ""; };
/** It is done: the list is there before anything is said about it. */
export const leftChat = () => { if (leaving.chat) { leaving.chat = ""; home(); } };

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
/** Back to one of the dock's places. */
export function home(to?: Tab) {
  if (to && to !== tab.get()) tab.set(to);
  if (items.get().length) drop(0); else link.enter(undefined, []);
}
/** A press in the dock. On the place in front it goes to the top of its list. */
export function goTab(to: Tab) {
  if (to === tab.get()) { document.querySelector(".ph-tab.on > *, #us-body")?.scrollTo({ top: 0, behavior: still() ? "auto" : "smooth" }); return; }
  tab.set(to);
  link.enter(undefined, []);
}

/* --- what lies over a screen --- */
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
/** While `open`, the phone's back closes this before it leaves the screen under it. Elsewhere it does nothing. */
export function useBack(open: boolean, close: () => void) {
  const shut = useRef(close);
  shut.current = close;
  useEffect(() => {
    if (!open || !onPhone()) return;
    const id = sheetOpened(() => shut.current());
    return () => sheetClosed(id);
  }, [open]);
}

/* --- keeping the place over a reload --- */
const KEEP = "ph-place";
export function keepPlace() {
  try { sessionStorage.setItem(KEEP, JSON.stringify({ tab: tab.get(), chat: showsChat() ? store.get().nav.chat : null })); } catch {}
}
export function keptPlace(): { tab?: Tab; chat?: string | null } {
  try { return JSON.parse(sessionStorage.getItem(KEEP) || "{}") || {}; } catch { return {}; }
}
export const keptTab = (t: unknown): t is Tab => ["chats", "shorts", "map", "stats", "settings"].includes(t as string);
