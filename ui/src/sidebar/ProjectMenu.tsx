import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { orgMap, groupNames, orgOf, orgReady, setGroup, setUnread, settleChats, snoozedNow, wakeChat } from "./org";
import { api } from "../api";
import { cell, store } from "../store";
import { host } from "../host";
import { clamp, cssZoom, listen } from "../util";
import { askDelete } from "./DeleteProject";
import { askDeleteChat, isBotChat } from "./DeleteChat";
import { renameChat, renameProject } from "./Rename";
import { bare, machineOf } from "../remote/route";
import { closeSidebarTray } from "./scope";
import { BOXES, boxOfProject } from "./model";
import { apps, loadApps, openIn } from "../project/apps";
import { openProject } from "../project/strip";
import { moveChat, moveTargets } from "./moveChat";
import { stroke } from "../ui/icons";
import { moveProjectBox } from "./ProjectBar";
import { askManager, leadOf, managers, takersOf, type Manager } from "../manager/model";
import { canBots, bots } from "../settings/bots";
import { kindFor, leadFor } from "../manager/place";
import { openManager } from "../manager/ProjectManager";
import { kindOf } from "../manager/servers";

type At = Element | { x: number; y: number };
/** Project, chat, expert or no project. A chat can open the group, move or Bot panel. */
export type MenuKind = "p" | "c" | "x" | "none" | "g" | "mv" | "b";
export const menu = cell<{ kind: MenuKind; path: string; name: string; at: At; on: boolean; n: number }>({
  kind: "p", path: "", name: "Project", at: { x: 0, y: 0 }, on: false, n: 0,
});
export const keyOf = (kind: MenuKind, path: string) => (kind === "none" ? (path ? "none:" + path.slice(0, -1) : "none") : (kind === "p" || kind === "x" ? kind : "c") + ":" + path);
export const rowOf = (k: string) =>
  [...document.querySelectorAll<HTMLElement>("#proj-list [data-k], #sb-morph [data-k]")].find((b) => b.dataset.k === k) ||
  (k.startsWith("p:") ? document.getElementById("t3-proj-btn") || undefined : undefined);
export const projRow = (path: string) => rowOf("p:" + path);

/** What opened the menu, while it is there; else the chat's row in the sidebar. */
const cameFrom = (m: { at: At; kind: MenuKind; path: string }) => (m.at instanceof HTMLElement && m.at.isConnected ? m.at : rowOf(keyOf(m.kind, m.path)));

export function closeMenu(refocus: boolean) {
  const m = menu.get();
  if (!m.on) return;
  menu.set({ ...m, on: false });
  if (refocus) cameFrom(m)?.focus();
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

/** The same menu from a button or a row elsewhere: pressed again, it closes. */
export function flipRowMenu(k: string, at: At): boolean {
  const m = menu.get();
  if (m.on && m.at === at) { closeMenu(true); return true; }
  return openRowMenu(k, at);
}

/** A chat becomes one of a Bot's jobs, or is the user's own again. Either way it goes on as it was. */
async function handOver(id: string, name: string, bot: Manager, take: boolean) {
  if (busyOps.has("bot:" + id)) return;
  busyOps.add("bot:" + id);
  const r = await askManager(bot.key, { action: take ? "take_over" : "give_back", chat: take ? bare(id) : bot.jobs.find((j) => j.chat === id)?.id || bare(id) });
  busyOps.delete("bot:" + id);
  const who = bot.name || "the " + kindOf(bot.project);
  host.sayTop(!r.ok ? r.error || "That did not work." : take ? `${who} looks after “${name}” now. It goes on as it was.` : `“${name}” is yours again. ${who} leaves it alone.`);
}

const pinnedIds = (): string[] => (store.get().saved as any).pinned || [];
const busyOps = new Set<string>();

async function runChatOp(key: string, endpoint: string, body: unknown, failMsg: string, okMsg?: string) {
  if (busyOps.has(key)) return;
  busyOps.add(key);
  try {
    let r: any;
    try { r = await api(endpoint, body); } catch { r = null; }
    if (!r?.ok) { host.sayTop(r?.error || failMsg); return; }
    await host.reloadSaved();
    if (okMsg) host.sayTop(okMsg);
  } finally {
    busyOps.delete(key);
  }
}

export const archiveChat = (id: string, name: string) =>
  runChatOp("arch:" + id, "/api/chat-archive", { id }, "Could not archive the chat.", `“${name}” is archived. To open it again or put it back, go to Settings › Chats.`);

async function moveToBox(path: string, box: string, label: string) {
  const row = await moveProjectBox(path, box, label) && projRow(path);
  if (row) { row.focus({ preventScroll: true }); row.scrollIntoView({ block: "nearest" }); }
}

export function ProjectMenu() {
  const m = menu.use(), ref = useRef<HTMLDivElement>(null), openWith = apps.use(), all = managers.use();

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !m.on) return;
    const z = cssZoom(), at = m.at as any, r = at.getBoundingClientRect ? at.getBoundingClientRect() : null;
    const left = r ? r.left / z : at.x / z, w = el.offsetWidth, h = el.offsetHeight, wide = innerWidth / z - 8, tall = innerHeight / z - 8;
    /* without room under what opened it, it stands over that, and lines up with its right edge: never on it */
    const over = r && (r.bottom + 4) / z + h > tall && (r.top - 4) / z - h >= 8;
    el.style.left = clamp(r && left + w > wide ? r.right / z - w : left, 8, wide - w) + "px";
    el.style.top = clamp(over ? (r!.top - 4) / z - h : (r ? r.bottom + 4 : at.y) / z, 8, tall - h) + "px";
    el.querySelector<HTMLElement>("[data-first], button")?.focus();
  }, [m.n]);

  useEffect(() => {
    const away = (ev: MouseEvent) => { const t = ev.target as Element; if (menu.get().on && !t.closest("#proj-menu, .p-more")) closeMenu(false); };
    const shut = () => closeMenu(false);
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
  const back = () => cameFrom(m)?.focus();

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
  } else if (m.kind === "b") {
    const chat = store.get().chats.find((x) => x.id === path);
    body = (
      <>
        <div class="menu-sub" role="presentation">Move to a {kindOf(path)}</div>
        <div class="menu-moves" role="presentation">{chat && takersOf(managers.get(), chat).map((b) => item(b.name || kindOf(b.project), () => { void handOver(path, m.name, b, true); back(); }))}</div>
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
    const own = chat && c!.open ? store.get().chats.find((x) => x.id === path) : undefined, takers = own ? takersOf(all, own) : [], lead = chat ? leadOf(all, path) : null, led = !!lead?.moves;
    body = (
      <>
        {m.kind === "none" && item("New chat", () => host.newChat(path))}
        {c && item("Open", () => host.openChatById(path))}
        {chat && c!.open && item("Rename", () => renameChat(path))}
        {mine && item(pinned ? "Unpin" : "Pin to top", () => { void runChatOp("pin:" + path, "/api/chat-pin", { id: path, on: !pinned }, pinned ? "Could not unpin the chat." : "Could not pin the chat."); back(); })}
        {org && item(unread ? "Mark read" : "Mark unread", () => { void setUnread(path, !unread); back(); })}
        {((chat && c!.open) || (here && !c!.busy)) && <hr />}
        {chat && c!.open && item(c!.busy ? "Stop and settle" : "Settle", () => settleChats([path]))}
        {org && asleep && item("Wake now", () => { void wakeChat(path); back(); })}
        {here && !c!.busy && item("Archive", () => void archiveChat(path, c!.name))}
        {(org || moves.length > 0 || takers.length > 0 || led) && <hr />}
        {takers.length === 1 && item("Move to its " + kindOf(takers[0].project), () => { void handOver(path, c!.name, takers[0], true); back(); })}
        {takers.length > 1 && go("Move to a " + kindOf(takers[0].project), "b")}
        {led && item("Take back from its " + kindOf(lead!.project), () => { void handOver(path, c!.name, lead!, false); back(); })}
        {org && go("Add to group…", "g")}
        {moves.length > 0 && go("Move to", "mv")}
        {m.kind === "x" && c?.open && item(c.busy ? "Stop and close" : "Close", () => { void api("/api/remove", { agent: path }); back(); })}
        {!isDir && c && <><hr />{item(m.kind === "x" ? "Delete expert…" : isBotChat(path) ? `Delete ${kindOf(path)}…` : "Delete chat…", () => askDeleteChat(path), "danger")}</>}
      </>
    );
  } else {
    const pr = store.get().projects.find((x) => x.path === path), here = pr ? boxOfProject(pr) : "";
    const local = path !== "" && !machineOf(path);
    body = path !== "" && (
      <>
        {item("New chat", () => { closeSidebarTray(); host.newChat(path); })}
        {(leadFor(path) || canBots(bots.get())) && item((leadFor(path) ? "Open its " : "Add a ") + kindFor(path), () => { closeSidebarTray(); void openManager(path); })}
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
