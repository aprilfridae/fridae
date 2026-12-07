/* The sidebar's right-click menu. A project's: Rename, Open folder, Open in (VS Code, Cursor, Terminal: those installed),
   its box, Delete. A chat's: Rename, Pin to top, Close, Archive, Move to (its computer's other projects), Delete;
   an expert's: Close, Delete; No project's: New chat. It opens at the pointer on a right-click (or Control-click on a
   Mac), under a project's ... button, or beside the row for Shift+F10 and the Menu key. The arrow keys move in it,
   Escape closes it, and the keyboard goes back to the row. */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell, store } from "../store";
import { host } from "../host";
import { cssZoom } from "../util";
import { askDelete } from "./DeleteProject";
import { askDeleteChat } from "./DeleteChat";
import { renameChat, renameProject } from "./Rename";
import { machineOf } from "../remote/route";
import { BOXES, boxOfProject } from "./model";
import { apps, loadApps, openIn } from "../project/apps";
import { openProject } from "../project/Project";
import { moveChat, moveTargets } from "./moveChat";
import { clearDirectorChat, isDirectorChatId, openDirectorChat } from "../agents/servers";
import { openRoutines } from "../windows";

type At = Element | { x: number; y: number };
/* whose menu: a project ("p", `path` its folder), a chat ("c") or an expert ("x") (`path` its id), No project
   ("none", `path` "" here or "<machine>~"), or the standing Director fixture ("dir") */
export type MenuKind = "p" | "c" | "x" | "none" | "dir";
/* the menu that is open (`on`), or the one last shown: its rows stay as they were while it fades */
export const menu = cell<{ kind: MenuKind; path: string; name: string; serverId?: string; at: At; on: boolean; n: number }>({ kind: "p", path: "", name: "Project", at: { x: 0, y: 0 }, on: false, n: 0 });
/* the project whose menu is open, "" for none */
export const menuPath = () => (menu.get().on && menu.get().kind === "p" ? menu.get().path : "");
/* a row's data-k in the sidebar */
export const keyOf = (kind: MenuKind, path: string) => (kind === "none" ? (path ? "none:" + path.slice(0, -1) : "none") : kind + ":" + path);
export const rowOf = (k: string) =>
  [...document.querySelectorAll<HTMLElement>("#proj-list [data-k], #t3-proj-pop [data-k]")].find((b) => b.dataset.k === k) ||
  (k.startsWith("p:") ? document.getElementById("t3-proj-btn") || undefined : undefined);
/* a project's row in the sidebar */
export const projRow = (path: string) => rowOf("p:" + path);

export function closeMenu(refocus: boolean) {
  const m = menu.get(); if (!m.on) return;
  menu.set({ ...m, on: false });
  const row = refocus && rowOf(keyOf(m.kind, m.path)); if (row) row.focus();
}
/* `at`: the row's button or the row itself (the menu opens under it), or a pointer's { x, y } */
export function openMenu(path: string, at: At) {
  const pr = store.get().projects.find((x) => x.path === path);
  if (!pr) return;
  closeMenu(false); host.closePops(); loadApps();
  menu.set({ kind: "p", path, name: pr.name, at, on: true, n: menu.get().n + 1 });
}
export function openDirectorMenu(serverId: string, chatId: string, at: At) {
  closeMenu(false); host.closePops();
  menu.set({ kind: "dir", path: chatId, serverId, name: "Director", at, on: true, n: menu.get().n + 1 });
}

/* a sidebar row's data-k ("p:", "c:", "x:", "none"), as the right-click finds it; false when it has no menu */
export function openRowMenu(k: string, at: At): boolean {
  if (k.startsWith("p:")) { openMenu(k.slice(2), at); return true; }
  let kind: MenuKind, path: string, name: string;
  if (k === "none" || k.startsWith("none:")) { kind = "none"; path = k === "none" ? "" : k.slice(5) + "~"; name = "No project"; }
  else if (k.startsWith("c:") || k.startsWith("x:")) {
    kind = k[0] as MenuKind; path = k.slice(2);
    const c = chatOf(path); name = c ? c.name : "Chat";
  } else return false;
  closeMenu(false); host.closePops();
  menu.set({ kind, path, name, at, on: true, n: menu.get().n + 1 });
  return true;
}
/* an open chat or expert, or a saved one (an expert the list still shows after it closed) */
export function chatOf(id: string): { id: string; name: string; busy: boolean; open: boolean } | null {
  const s = store.get(), c = s.chats.find((x) => x.id === id);
  if (c) return { id, name: c.name, busy: c.busy, open: true };
  const saved = (s.saved.chats || []).find((x: any) => x.id === id);
  return saved ? { id, name: saved.name || "Chat", busy: false, open: false } : null;
}
/* Close: as the chat list over a conversation closes it (it stays among the saved chats, under Earlier) */
function closeChat(id: string) { api("/api/remove", { agent: id }); }
/* the chats pinned to the top of their project (GET /api/history's `pinned`, kept with each chat: agents.rs) */
export const pinnedIds = (): string[] => (store.get().saved as any).pinned || [];
const busyPin = new Set<string>(), busyArchive = new Set<string>();
/* Pin to top / Unpin: saved with the chat, then the list is asked for again */
async function pinChat(id: string, on: boolean) {
  if (busyPin.has(id)) return;
  busyPin.add(id);
  try {
    let r; try { r = await api("/api/chat-pin", { id, on }); } catch (e) { r = null; }
    if (!r || !r.ok) { host.say(on ? "Could not pin the chat." : "Could not unpin the chat."); return; }
    await host.reloadSaved();
  } finally { busyPin.delete(id); }
}
/* Archive: a finished chat closes and leaves the sidebar and the chat list, without being deleted. Settings › Chats
   lists it, to open or put back. */
export async function archiveChat(id: string, name: string) {
  if (busyArchive.has(id)) return;
  busyArchive.add(id);
  try {
    let r; try { r = await api("/api/chat-archive", { id }); } catch (e) { r = null; }
    if (!r || !r.ok) { host.say((r && r.error) || "Could not archive the chat."); return; }
    await host.reloadSaved();
    host.say("“" + name + "” is archived. To open it again or put it back, go to Settings › Chats.");
  } finally { busyArchive.delete(id); }
}

/* "Move to Games / Programs / Websites": saved on the project where it lives, then the list is asked for again */
async function moveToBox(path: string, box: string, label: string) {
  let r; try { r = await api("/api/project", { action: "box", path, box }); } catch (e) { r = null; }
  if (!r || !r.ok) { host.say((r && r.error) || "Could not move the project to " + label + "."); return; }
  await host.loadProjects();
  const row = projRow(path); if (row) { row.focus({ preventScroll: true }); row.scrollIntoView({ block: "nearest" }); }
}

export function ProjectMenu() {
  const m = menu.use(), ref = useRef<HTMLDivElement>(null), openWith = apps.use();
  const [confirmClear, setConfirmClear] = useState(false);
  const [clearing, setClearing] = useState(false);
  useEffect(() => { setConfirmClear(false); setClearing(false); }, [m.n, m.on]);
  /* where: the pointer, or under what opened it; kept inside the window */
  useLayoutEffect(() => {
    const el = ref.current; if (!el || !m.on) return;
    const z = cssZoom(), at = m.at as any, r = at.getBoundingClientRect ? at.getBoundingClientRect() : null;
    const x = (r ? r.left : at.x) / z, y = (r ? r.bottom + 4 : at.y) / z, w = el.offsetWidth, h = el.offsetHeight;
    el.style.left = Math.max(8, Math.min(x, innerWidth / z - w - 8)) + "px";
    el.style.top = Math.max(8, Math.min(y, innerHeight / z - h - 8)) + "px";
    const first = el.querySelector("button"); if (first) first.focus();
  }, [m.n]);
  useEffect(() => {
    const away = (ev: MouseEvent) => { const t = ev.target as Element; if (menu.get().on && !t.closest("#proj-menu") && !t.closest(".p-more")) closeMenu(false); };
    const shut = () => closeMenu(false);
    document.addEventListener("mousedown", away); window.addEventListener("blur", shut); window.addEventListener("resize", shut);
    return () => { document.removeEventListener("mousedown", away); window.removeEventListener("blur", shut); window.removeEventListener("resize", shut); };
  }, []);
  const keys = (ev: KeyboardEvent) => {
    const items = [...ref.current!.querySelectorAll("button")], i = items.indexOf(document.activeElement as HTMLButtonElement);
    if (!items.length) { if (ev.key === "Escape" || ev.key === "Tab") { ev.preventDefault(); ev.stopPropagation(); closeMenu(true); } return; }   /* (an empty menu has nothing to move to) */
    if (ev.key === "Escape") { ev.preventDefault(); ev.stopPropagation(); closeMenu(true); }
    else if (ev.key === "Tab") { ev.preventDefault(); closeMenu(true); }
    else if (ev.key === "ArrowDown" || ev.key === "ArrowUp") { ev.preventDefault(); items[(i + (ev.key === "ArrowDown" ? 1 : items.length - 1)) % items.length].focus(); }
    else if (ev.key === "Home" || ev.key === "End") { ev.preventDefault(); items[ev.key === "Home" ? 0 : items.length - 1].focus(); }
  };
  const path = m.path, item = (text: string, run: () => void, cls?: string) => <button role="menuitem" class={cls} tabIndex={-1} onClick={() => { closeMenu(false); run(); }}>{text}</button>;
  if (m.kind === "dir") {
    const srvId = m.serverId || "";
    const handleClear = async () => {
      if (!confirmClear) { setConfirmClear(true); return; }
      if (clearing) return;
      setClearing(true);
      const res = await clearDirectorChat(srvId);
      setClearing(false);
      closeMenu(false);
      if (res.ok) host.say("Director conversation cleared.");
      else host.say(res.error || "Could not clear Director conversation.");
    };
    return (
      <div class={"menu ctx" + (m.on ? " on" : "")} id="proj-menu" ref={ref} role="menu" aria-label="Director" onKeyDown={keys}>
        {item("Open", () => void openDirectorChat(srvId))}
        {item("Open Agent Panel", () => openRoutines("overview"))}
        <hr />
        <button
          role="menuitem"
          class="danger"
          tabIndex={-1}
          disabled={clearing}
          onClick={() => void handleClear()}
        >
          {clearing ? "Clearing…" : confirmClear ? "Confirm clear conversation" : "Clear conversation…"}
        </button>
      </div>
    );
  }
  if (m.kind !== "p") {
    const c = m.kind === "none" ? null : chatOf(path), back = () => { const row = rowOf(keyOf(m.kind, path)); if (row) row.focus(); };
    const isDir = isDirectorChatId(path) || !!store.get().chats.find((x) => x.id === path && x.persistent);
    /* pinned and archived are kept by this computer's chats (another computer's chat has its own menu there) */
    const mine = !isDir && !!c && m.kind === "c" && c.open && !machineOf(path), pinned = mine && pinnedIds().includes(path);
    const moves = !isDir && c && m.kind === "c" && c.open && !c.busy ? moveTargets(path) : [];
    return (
      <div class={"menu ctx" + (m.on ? " on" : "")} id="proj-menu" ref={ref} role="menu" aria-label={m.name} onKeyDown={keys}>
        {m.kind === "none" && item("New chat", () => host.newChat(path))}
        {c && item("Open", () => host.openChatById(path))}
        {!isDir && c && m.kind === "c" && c.open && item("Rename", () => renameChat(path))}
        {mine && item(pinned ? "Unpin from top" : "Pin to top", () => { pinChat(path, !pinned); back(); })}
        {/* closing stops it if it is working; it stays among the saved chats */}
        {!isDir && c && c.open && item(c.busy ? "Stop and close" : "Close", () => { closeChat(path); back(); })}
        {/* a finished chat only: one at work is stopped or let finish first */}
        {mine && !c!.busy && item("Archive", () => archiveChat(path, c!.name))}
        {/* to another project of its computer (its row can be dragged there too): never while it works */}
        {moves.length > 0 && <hr />}
        {moves.length > 0 && <div class="menu-sub" role="presentation">Move to</div>}
        {moves.length > 0 && <div class="menu-moves" role="presentation">{moves.map((t) => item(t.name, () => { moveChat(path, t.to); back(); }))}</div>}
        {!isDir && c && <hr />}
        {!isDir && c && item(m.kind === "x" ? "Delete expert…" : "Delete chat…", () => askDeleteChat(path), "danger")}
      </div>
    );
  }
  const pr = store.get().projects.find((x) => x.path === path), here = pr ? boxOfProject(pr) : "";
  return (
    <div class={"menu ctx" + (m.on ? " on" : "")} id="proj-menu" ref={ref} role="menu" aria-label={m.name} onKeyDown={keys}>
      {path !== "" && item("Rename", () => renameProject(path))}
      {path !== "" && item("Change icon…", () => openProject({ path, pickIcon: true }))}
      {/* a project on another computer would open on that computer's screen, where nobody is looking */}
      {path !== "" && !machineOf(path) && item("Open folder", () => { api("/api/project", { action: "open", path, what: "folder" }); const row = projRow(path); if (row) row.focus(); })}
      {path !== "" && !machineOf(path) && openWith.map((a) => item("Open in " + a.name, () => { openIn(path, a.id); const row = projRow(path); if (row) row.focus(); }))}
      {/* the sidebar's box it is listed in, when the guess from its files is wrong (only the row moves) */}
      {path !== "" && <hr />}
      {path !== "" && BOXES.filter(([b]) => b !== here).map(([b, label]) => item("Move to " + label, () => moveToBox(path, b, label)))}
      {/* moved by hand: back to where its files put it */}
      {path !== "" && pr && pr.box_set && item("Let its files decide", () => moveToBox(path, "auto", "where its files put it"))}
      {path !== "" && <hr />}
      {path !== "" && item("Delete project…", () => askDelete(path), "danger")}
    </div>
  );
}
