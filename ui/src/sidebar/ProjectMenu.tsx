import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { orgMap, groupNames, orgOf, orgReady, setGroup, setUnread, settleChats, snoozedNow, wakeChat } from "./org";
import { api } from "../api";
import { cell, store } from "../store";
import { host } from "../host";
import { clamp, cssZoom, listen } from "../util";
import { askDelete } from "./DeleteProject";
import { askDeleteChat } from "./DeleteChat";
import { renameChat, renameProject } from "./Rename";
import { machineOf } from "../remote/route";
import { closeSidebarTray } from "./scope";
import { BOXES, boxOfProject } from "./model";
import { apps, loadApps, openIn } from "../project/apps";
import { openProject } from "../project/strip";
import { moveChat, moveTargets } from "./moveChat";
import { stroke } from "../ui/icons";
import { moveProjectBox } from "./ProjectBar";
import { onPhone, phone } from "../phone/mode";
import { leaveChat, leftChat } from "../phone/nav";

type At = Element | { x: number; y: number };
/** Project, chat, expert or no project. A chat can open the group or move panel. */
export type MenuKind = "p" | "c" | "x" | "none" | "g" | "mv";
export const menu = cell<{ kind: MenuKind; path: string; name: string; at: At; on: boolean; n: number }>({
  kind: "p", path: "", name: "Project", at: { x: 0, y: 0 }, on: false, n: 0,
});
export const keyOf = (kind: MenuKind, path: string) => (kind === "none" ? (path ? "none:" + path.slice(0, -1) : "none") : (kind === "p" || kind === "x" ? kind : "c") + ":" + path);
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

export const pinnedIds = (): string[] => (store.get().saved as any).pinned || [];
const busyOps = new Set<string>();

async function runChatOp(key: string, endpoint: string, body: unknown, failMsg: string, okMsg?: string) {
  if (busyOps.has(key)) return;
  busyOps.add(key);
  try {
    let r: any;
    try { r = await api(endpoint, body); } catch { r = null; }
    if (!r?.ok) { leaveChat(""); host.sayTop(r?.error || failMsg); return; }
    leftChat();
    await host.reloadSaved();
    if (okMsg) host.sayTop(okMsg);
  } finally {
    busyOps.delete(key);
  }
}

export const archiveChat = (id: string, name: string) =>
  runChatOp("arch:" + id, "/api/chat-archive", { id }, "Could not archive the chat.", `“${name}” is archived. To open it again or put it back, go to Settings › Memory › Saved chats.`);

export const pinChat = (id: string, on: boolean) =>
  runChatOp("pin:" + id, "/api/chat-pin", { id, on }, on ? "Could not pin the chat." : "Could not unpin the chat.");

async function moveToBox(path: string, box: string, label: string) {
  const row = await moveProjectBox(path, box, label) && projRow(path);
  if (row) { row.focus({ preventScroll: true }); row.scrollIntoView({ block: "nearest" }); }
}

/** What can be done with the thing `menu` is about: the rows of the menu at the pointer, or on a phone of the tray that
 *  grows out of the bar at the foot of the screen (ProjectBar). */
export function MenuRows() {
  const m = menu.use(), openWith = apps.use(), small = phone.use();

  const path = m.path;
  const item = (text: string, run: () => void, cls?: string) => (
    <button role="menuitem" class={cls} tabIndex={-1} onClick={() => { closeMenu(false); run(); }}>{text}</button>
  );

  /* a row that opens one of the chat's panels in place: the menu stays where it is */
  const go = (text: string, kind: MenuKind) => (
    <button role="menuitem" class="menu-go" tabIndex={-1} aria-haspopup="menu" onClick={() => menu.set({ ...menu.get(), kind, n: menu.get().n + 1 })}>
      <span>{text}</span>{stroke(9, 9, 1.5, "M3 1.5l3 3-3 3")}
    </button>
  );
  const back = () => rowOf(keyOf(m.kind, path))?.focus();

  let body: any;
  if (m.kind === "g") {
    const o = orgOf(store.get().saved, path), names = groupNames();
    /* the first chat of an automatic group has no root of its own: the chats it started name it as theirs */
    const family = !!o.root || Object.values(orgMap(store.get().saved)).some((x) => x.group == null && x.root === path);
    const put = (g: string | null) => { closeMenu(false); void setGroup(path, g); back(); };
    body = (
      <>
        <div class="menu-sub" role="presentation">Add to group</div>
        {names.length > 0 && <div class="menu-moves" role="presentation">{names.map((n) => (
          <button role="menuitemradio" aria-checked={o.group === n} tabIndex={-1} onClick={() => put(n)}>{n}</button>
        ))}</div>}
        <form class="menu-form" onSubmit={(ev) => { ev.preventDefault(); const v = ((ev.currentTarget as HTMLFormElement).elements.namedItem("g") as HTMLInputElement).value.trim(); if (v) put(v.slice(0, 60)); }}>
          <input name="g" class="menu-in" type="text" maxLength={60} placeholder="New group" aria-label="New group's name" data-first={names.length ? undefined : true} autocomplete="off" />
        </form>
        {(o.group || (o.group == null && family)) && <><hr />{item("Remove from group", () => { void setGroup(path, ""); back(); })}</>}
        {o.group != null && family && <>{o.group ? null : <hr />}{item("Group it automatically", () => { void setGroup(path, null); back(); })}</>}
      </>
    );
  } else if (m.kind === "mv") {
    const moves = moveTargets(path);
    body = (
      <>
        <div class="menu-sub" role="presentation">Move to</div>
        <div class="menu-moves" role="presentation">{moves.map((t) => item(t.name, () => { void moveChat(path, t.to); back(); }))}</div>
      </>
    );
  } else if (m.kind !== "p") {
    const c = m.kind === "none" ? null : chatOf(path);
    const isDir = !!store.get().chats.find((x) => x.id === path && x.persistent);
    const chat = !isDir && !!c && m.kind === "c", here = chat && !machineOf(path), mine = here && c!.open;
    const pinned = mine && pinnedIds().includes(path);
    const o = orgOf(store.get().saved, path), unread = !!o.unread, asleep = snoozedNow(o);
    /* unread, wake and groups need this computer's Fridae to be 3.0.14 or later; Settle works on any */
    const org = mine && orgReady(store.get().saved);
    const moves = chat && c!.open && !c!.busy ? moveTargets(path) : [];
    body = (
      <>
        {m.kind === "none" && item("New chat", () => host.newChat(path))}
        {c && !small && item("Open", () => host.openChatById(path))}
        {chat && c!.open && item("Rename", () => renameChat(path))}
        {mine && item(pinned ? "Unpin" : "Pin to top", () => { void pinChat(path, !pinned); back(); })}
        {org && item(unread ? "Mark read" : "Mark unread", () => { void setUnread(path, !unread); back(); })}
        {(mine || (here && !c!.busy)) && <hr />}
        {mine && item(c!.busy ? "Stop and settle" : "Settle", () => settleChats([path]))}
        {org && asleep && item("Wake now", () => { void wakeChat(path); back(); })}
        {here && !c!.busy && item("Archive", () => void archiveChat(path, c!.name))}
        {(org || moves.length > 0) && <hr />}
        {org && go("Add to group…", "g")}
        {moves.length > 0 && go("Move to", "mv")}
        {(m.kind === "x" || (chat && !here)) && !isDir && c?.open && item(c.busy ? "Stop and close" : "Close", () => { void api("/api/remove", { agent: path }); back(); })}
        {!isDir && c && <><hr />{item(m.kind === "x" ? "Delete expert…" : "Delete chat…", () => askDeleteChat(path), "danger")}</>}
      </>
    );
  } else {
    const pr = store.get().projects.find((x) => x.path === path), here = pr ? boxOfProject(pr) : "";
    const local = path !== "" && !machineOf(path);
    body = path !== "" && (
      <>
        {item("New chat", () => { closeSidebarTray(); host.newChat(path); })}
        <hr />
        {item("Rename", () => renameProject(path))}
        {item("Change icon…", () => openProject({ path, pickIcon: true }))}
        {local && !small && item("Open folder", () => { void api("/api/project", { action: "open", path, what: "folder" }); projRow(path)?.focus(); })}
        {local && !small && openWith.map((a) => item("Open in " + a.name, () => { openIn(path, a.id); projRow(path)?.focus(); }))}
        <hr />
        {BOXES.filter(([b]) => b !== here).map(([b, label]) => item("Move to " + label, () => void moveToBox(path, b, label)))}
        {pr?.box_set && item("Let its files decide", () => void moveToBox(path, "auto", "where its files put it"))}
        <hr />
        {item("Delete project…", () => askDelete(path), "danger")}
      </>
    );
  }

  return body || null;
}

export function ProjectMenu() {
  const m = menu.use(), ref = useRef<HTMLDivElement>(null), small = phone.use();

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !m.on) return;
    const z = cssZoom(), at = m.at as any, r = at.getBoundingClientRect ? at.getBoundingClientRect() : null;
    const left = r ? r.left / z : at.x / z;
    el.style.left = clamp(left, 8, innerWidth / z - el.offsetWidth - 8) + "px";
    el.style.top = clamp((r ? r.bottom + 4 : at.y) / z, 8, innerHeight / z - el.offsetHeight - 8) + "px";
    el.querySelector<HTMLElement>("[data-first], button")?.focus();
  }, [m.n]);

  useEffect(() => {
    const away = (ev: MouseEvent) => { const t = ev.target as Element; if (menu.get().on && !t.closest("#proj-menu, .p-more")) closeMenu(false); };
    /* a phone's keyboard, up for a group's name, changes the size of its page */
    const shut = () => { if (!onPhone()) closeMenu(false); };
    const offs = [listen(document, "mousedown", away), listen(window, "blur resize", shut)];
    return () => offs.forEach((off) => off());
  }, []);

  const keys = (ev: KeyboardEvent) => {
    const items = [...ref.current!.querySelectorAll<HTMLElement>("button, input")], i = items.indexOf(document.activeElement as HTMLElement);
    if (ev.key === "Escape" || ev.key === "Tab") { ev.preventDefault(); if (ev.key === "Escape") ev.stopPropagation(); closeMenu(true); return; }
    /* Let the group name field handle typing. Up and Down move to nearby items. */
    if ((ev.target as Element).matches("input") && ev.key !== "ArrowDown" && ev.key !== "ArrowUp") { ev.stopPropagation(); return; }
    if (!items.length) return;
    if (ev.key === "ArrowDown" || ev.key === "ArrowUp") { ev.preventDefault(); items[(i + (ev.key === "ArrowDown" ? 1 : items.length - 1)) % items.length].focus(); }
    else if (ev.key === "Home" || ev.key === "End") { ev.preventDefault(); items[ev.key === "Home" ? 0 : items.length - 1].focus(); }
  };

  if (small) return null;
  return (
    <div class={"menu ctx" + (m.on ? " on" : "")} id="proj-menu" ref={ref} role="menu" aria-label={m.name} onKeyDown={keys}>
      <MenuRows />
    </div>
  );
}
