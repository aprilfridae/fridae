import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { api } from "../api";
import { cell, store } from "../store";
import { host } from "../host";
import { cssZoom } from "../util";
import { askDelete } from "./DeleteProject";
import { askDeleteChat } from "./DeleteChat";
import { renameChat, renameProject } from "./Rename";
import { machineOf, nameOf, troubleOf } from "../remote/route";
import { choose } from "../remote/remote";
import { closeSidebarTray } from "./scope";
import { BOXES, boxOfProject } from "./model";
import { apps, loadApps, openIn } from "../project/apps";
import { openProject } from "../project/Project";
import { moveChat, moveTargets } from "./moveChat";
import { isDirectorChatId } from "../agents/servers";

type At = Element | { x: number; y: number };
export type MenuKind = "p" | "c" | "x" | "none";
export const menu = cell<{ kind: MenuKind; path: string; name: string; at: At; on: boolean; n: number }>({
  kind: "p", path: "", name: "Project", at: { x: 0, y: 0 }, on: false, n: 0,
});
export const keyOf = (kind: MenuKind, path: string) => (kind === "none" ? (path ? "none:" + path.slice(0, -1) : "none") : kind + ":" + path);
export const rowOf = (k: string) =>
  [...document.querySelectorAll<HTMLElement>("#proj-list [data-k], #sb-morph [data-k]")].find((b) => b.dataset.k === k) ||
  (k.startsWith("p:") ? document.getElementById("t3-proj-btn") || undefined : undefined);
export const projRow = (path: string) => rowOf("p:" + path);

export function closeMenu(refocus: boolean) {
  const m = menu.get();
  if (!m.on) return;
  menu.set({ ...m, on: false });
  if (refocus) rowOf(keyOf(m.kind, m.path))?.focus();
}

export function openMenu(path: string, at: At) {
  const pr = store.get().projects.find((x) => x.path === path);
  if (!pr) return;
  closeMenu(false); host.closePops(); loadApps();
  menu.set({ kind: "p", path, name: pr.name, at, on: true, n: menu.get().n + 1 });
}

export function openRowMenu(k: string, at: At): boolean {
  if (k.startsWith("p:")) { openMenu(k.slice(2), at); return true; }
  let kind: MenuKind, path: string, name: string;
  if (k === "none" || k.startsWith("none:")) { kind = "none"; path = k === "none" ? "" : k.slice(5) + "~"; name = "No project"; }
  else if (k.startsWith("c:") || k.startsWith("x:")) {
    kind = k[0] as MenuKind; path = k.slice(2);
    name = chatOf(path)?.name || "Chat";
  } else return false;
  closeMenu(false); host.closePops();
  menu.set({ kind, path, name, at, on: true, n: menu.get().n + 1 });
  return true;
}

export function chatOf(id: string): { id: string; name: string; busy: boolean; open: boolean } | null {
  const s = store.get(), c = s.chats.find((x) => x.id === id);
  if (c) return { id, name: c.name, busy: c.busy, open: true };
  const saved = (s.saved.chats || []).find((x: any) => x.id === id);
  return saved ? { id, name: saved.name || "Chat", busy: false, open: false } : null;
}

const pinnedIds = (): string[] => (store.get().saved as any).pinned || [];
const busyOps = new Set<string>();

async function runChatOp(key: string, endpoint: string, body: unknown, failMsg: string, okMsg?: string) {
  if (busyOps.has(key)) return;
  busyOps.add(key);
  try {
    let r: any;
    try { r = await api(endpoint, body); } catch { r = null; }
    if (!r?.ok) { host.say(r?.error || failMsg); return; }
    await host.reloadSaved();
    if (okMsg) host.say(okMsg);
  } finally {
    busyOps.delete(key);
  }
}

export const archiveChat = (id: string, name: string) =>
  runChatOp("arch:" + id, "/api/chat-archive", { id }, "Could not archive the chat.", `“${name}” is archived. To open it again or put it back, go to Settings › Chats.`);

async function moveToBox(path: string, box: string, label: string) {
  let r: any;
  try { r = await api("/api/project", { action: "box", path, box }); } catch { r = null; }
  if (!r?.ok) { host.say(r?.error || "Could not move the project to " + label + "."); return; }
  await host.loadProjects();
  const row = projRow(path);
  if (row) { row.focus({ preventScroll: true }); row.scrollIntoView({ block: "nearest" }); }
}

export function ProjectMenu() {
  const m = menu.use(), ref = useRef<HTMLDivElement>(null), openWith = apps.use();

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !m.on) return;
    const z = cssZoom(), at = m.at as any, r = at.getBoundingClientRect ? at.getBoundingClientRect() : null;
    el.style.left = Math.max(8, Math.min((r ? r.left : at.x) / z, innerWidth / z - el.offsetWidth - 8)) + "px";
    el.style.top = Math.max(8, Math.min((r ? r.bottom + 4 : at.y) / z, innerHeight / z - el.offsetHeight - 8)) + "px";
    el.querySelector("button")?.focus();
  }, [m.n]);

  useEffect(() => {
    const away = (ev: MouseEvent) => { const t = ev.target as Element; if (menu.get().on && !t.closest("#proj-menu, .p-more")) closeMenu(false); };
    const shut = () => closeMenu(false);
    document.addEventListener("mousedown", away);
    window.addEventListener("blur", shut);
    window.addEventListener("resize", shut);
    return () => { document.removeEventListener("mousedown", away); window.removeEventListener("blur", shut); window.removeEventListener("resize", shut); };
  }, []);

  const keys = (ev: KeyboardEvent) => {
    const items = [...ref.current!.querySelectorAll("button")], i = items.indexOf(document.activeElement as HTMLButtonElement);
    if (ev.key === "Escape" || ev.key === "Tab") { ev.preventDefault(); if (ev.key === "Escape") ev.stopPropagation(); closeMenu(true); return; }
    if (!items.length) return;
    if (ev.key === "ArrowDown" || ev.key === "ArrowUp") { ev.preventDefault(); items[(i + (ev.key === "ArrowDown" ? 1 : items.length - 1)) % items.length].focus(); }
    else if (ev.key === "Home" || ev.key === "End") { ev.preventDefault(); items[ev.key === "Home" ? 0 : items.length - 1].focus(); }
  };

  const path = m.path;
  const item = (text: string, run: () => void, cls?: string) => (
    <button role="menuitem" class={cls} tabIndex={-1} onClick={() => { closeMenu(false); run(); }}>{text}</button>
  );

  let body: any;
  if (m.kind !== "p") {
    const c = m.kind === "none" ? null : chatOf(path), back = () => rowOf(keyOf(m.kind, path))?.focus();
    const isDir = isDirectorChatId(path) || !!store.get().chats.find((x) => x.id === path && x.persistent);
    const mine = !isDir && !!c && m.kind === "c" && c.open && !machineOf(path);
    const pinned = mine && pinnedIds().includes(path);
    const moves = !isDir && c && m.kind === "c" && c.open && !c.busy ? moveTargets(path) : [];
    body = (
      <>
        {m.kind === "none" && item("New chat", () => host.newChat(path))}
        {c && item("Open", () => host.openChatById(path))}
        {!isDir && c && m.kind === "c" && c.open && item("Rename", () => renameChat(path))}
        {mine && item(pinned ? "Unpin from top" : "Pin to top", () => { void runChatOp("pin:" + path, "/api/chat-pin", { id: path, on: !pinned }, pinned ? "Could not unpin the chat." : "Could not pin the chat."); back(); })}
        {!isDir && c?.open && item(c.busy ? "Stop and close" : "Close", () => { void api("/api/remove", { agent: path }); back(); })}
        {mine && !c!.busy && item("Archive", () => void archiveChat(path, c!.name))}
        {moves.length > 0 && <><hr /><div class="menu-sub" role="presentation">Move to</div><div class="menu-moves" role="presentation">{moves.map((t) => item(t.name, () => { void moveChat(path, t.to); back(); }))}</div></>}
        {!isDir && c && <><hr />{item(m.kind === "x" ? "Delete expert…" : "Delete chat…", () => askDeleteChat(path), "danger")}</>}
      </>
    );
  } else {
    const pr = store.get().projects.find((x) => x.path === path), here = pr ? boxOfProject(pr) : "";
    const local = path !== "" && !machineOf(path);
    const onlineMachines = store.get().machines.filter((x) => !troubleOf(x.id));
    const startOn = (targetM: string) => { closeSidebarTray(); choose(targetM, { sourcePath: path }); };
    body = path !== "" && (
      <>
        {onlineMachines.length > 0 || !local ? (
          <>
            <div class="menu-sub" role="presentation">New chat on</div>
            <div class="menu-moves" role="presentation">
              {item(nameOf(""), () => startOn(""))}
              {onlineMachines.map((x) => item(x.name, () => startOn(x.id)))}
            </div>
          </>
        ) : item("New chat", () => { closeSidebarTray(); host.newChat(path); })}
        <hr />
        {item("Rename", () => renameProject(path))}
        {item("Change icon…", () => openProject({ path, pickIcon: true }))}
        {local && item("Open folder", () => { void api("/api/project", { action: "open", path, what: "folder" }); projRow(path)?.focus(); })}
        {local && openWith.map((a) => item("Open in " + a.name, () => { openIn(path, a.id); projRow(path)?.focus(); }))}
        <hr />
        {BOXES.filter(([b]) => b !== here).map(([b, label]) => item("Move to " + label, () => void moveToBox(path, b, label)))}
        {pr?.box_set && item("Let its files decide", () => void moveToBox(path, "auto", "where its files put it"))}
        <hr />
        {item("Delete project…", () => askDelete(path), "danger")}
      </>
    );
  }

  return (
    <div class={"menu ctx" + (m.on ? " on" : "")} id="proj-menu" ref={ref} role="menu" aria-label={m.name} onKeyDown={keys}>
      {body}
    </div>
  );
}
