import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { orgMap, groupNames, orgOf, orgReady, saySide, setGroup, setUnread, settleChats, snoozeChat, snoozeChoices, snoozedNow } from "./org";
import { api } from "../api";
import { cell, store } from "../store";
import { host } from "../host";
import { cssZoom } from "../util";
import { askDelete } from "./DeleteProject";
import { askDeleteChat } from "./DeleteChat";
import { renameChat, renameProject } from "./Rename";
import { machineOf } from "../remote/route";
import { closeSidebarTray } from "./scope";
import { BOXES, boxOfProject } from "./model";
import { apps, loadApps, openIn } from "../project/apps";
import { openProject } from "../project/Project";
import { moveChat, moveTargets } from "./moveChat";
import { isDirectorChatId } from "../agents/servers";

type At = Element | { x: number; y: number };
/** "p" a project, "c" a chat, "x" an expert, "none" the no-project row; then a chat's panels: "z" snooze, "zt" pick a
    snooze time, "g" its group, "mv" move to a project. `end` hangs the menu from the right edge of what opened it. */
export type MenuKind = "p" | "c" | "x" | "none" | "z" | "zt" | "g" | "mv";
export const menu = cell<{ kind: MenuKind; path: string; name: string; at: At; on: boolean; n: number; end?: boolean }>({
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
  let r: any;
  try { r = await api("/api/project", { action: "box", path, box }); } catch { r = null; }
  if (!r?.ok) { host.sayTop(r?.error || "Could not move the project to " + label + "."); return; }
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
    const left = r ? (m.end ? r.right / z - el.offsetWidth : r.left / z) : at.x / z;
    el.style.left = Math.max(8, Math.min(left, innerWidth / z - el.offsetWidth - 8)) + "px";
    el.style.top = Math.max(8, Math.min((r ? r.bottom + 4 : at.y) / z, innerHeight / z - el.offsetHeight - 8)) + "px";
    el.querySelector<HTMLElement>("[data-first], button")?.focus();
  }, [m.n]);

  useEffect(() => {
    const away = (ev: MouseEvent) => { const t = ev.target as Element; if (menu.get().on && !t.closest("#proj-menu, .p-more, .t3-act")) closeMenu(false); };
    const shut = () => closeMenu(false);
    document.addEventListener("mousedown", away);
    window.addEventListener("blur", shut);
    window.addEventListener("resize", shut);
    return () => { document.removeEventListener("mousedown", away); window.removeEventListener("blur", shut); window.removeEventListener("resize", shut); };
  }, []);

  const keys = (ev: KeyboardEvent) => {
    const items = [...ref.current!.querySelectorAll<HTMLElement>("button, input")], i = items.indexOf(document.activeElement as HTMLElement);
    if (ev.key === "Escape" || ev.key === "Tab") { ev.preventDefault(); if (ev.key === "Escape") ev.stopPropagation(); closeMenu(true); return; }
    /* typing stays in a field; Up and Down leave a text field for the items around it (a time field uses them itself) */
    const field = (ev.target as Element).matches("input") ? (ev.target as HTMLInputElement) : null, arrow = ev.key === "ArrowDown" || ev.key === "ArrowUp";
    if (field && !(arrow && field.type === "text")) { if (!arrow) ev.stopPropagation(); return; }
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
      <span>{text}</span><svg aria-hidden="true" width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M3 1.5l3 3-3 3" /></svg>
    </button>
  );
  const back = () => rowOf(keyOf(m.kind, path))?.focus();

  let body: any;
  if (m.kind === "z" || m.kind === "zt") {
    const o = orgOf(store.get().saved, path), asleep = snoozedNow(o);
    const snooze = (until: number) => { closeMenu(false); void snoozeChat(path, until); back(); };
    if (m.kind === "z") {
      body = (
        <>
          {asleep && <>{item("Wake now", () => { void snoozeChat(path, 0); back(); })}<hr /></>}
          {snoozeChoices().map((c) => (
            <button role="menuitem" class="menu-when" tabIndex={-1} onClick={() => snooze(c.until)}><span>{c.label}</span><small>{c.when}</small></button>
          ))}
          <button role="menuitem" tabIndex={-1} onClick={() => menu.set({ ...menu.get(), kind: "zt", n: menu.get().n + 1 })}>Pick a time…</button>
          <hr />
          <div class="menu-note" role="presentation">Wakes early if it needs you.</div>
        </>
      );
    } else {
      const d = new Date(Date.now() + 864e5); d.setHours(9, 0, 0, 0);
      const local = (x: Date) => new Date(x.getTime() - x.getTimezoneOffset() * 6e4).toISOString().slice(0, 16);
      const take = (form: HTMLFormElement) => {
        const v = (form.elements.namedItem("when") as HTMLInputElement).value, t = v ? new Date(v).getTime() / 1000 : 0;
        if (!t || t <= Date.now() / 1000) { saySide("Pick a time that is still to come."); return; }
        snooze(t);
      };
      body = (
        <form class="menu-form" onSubmit={(ev) => { ev.preventDefault(); take(ev.currentTarget as HTMLFormElement); }}>
          <label class="menu-sub" for="snooze-when">Snooze until</label>
          <input id="snooze-when" name="when" class="menu-in" type="datetime-local" data-first min={local(new Date())} value={local(d)} />
          <button type="submit" class="menu-ok">Snooze</button>
        </form>
      );
    }
  } else if (m.kind === "g") {
    const o = orgOf(store.get().saved, path), names = groupNames();
    /* the first chat of an automatic group has no root of its own: the chats it started name it as theirs */
    const family = !!o.root || Object.values(orgMap(store.get().saved)).some((x) => x.group == null && x.root === path);
    const put = (g: string | null) => { closeMenu(false); void setGroup(path, g); back(); };
    body = (
      <>
        <div class="menu-sub" role="presentation">Add to group</div>
        {names.length > 0 && <div class="menu-moves" role="presentation">{names.map((n) => (
          <button role="menuitemradio" aria-checked={o.group === n ? "true" : "false"} tabIndex={-1} onClick={() => put(n)}>{n}</button>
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
    const isDir = isDirectorChatId(path) || !!store.get().chats.find((x) => x.id === path && x.persistent);
    const chat = !isDir && !!c && m.kind === "c", here = chat && !machineOf(path), mine = here && c!.open;
    const pinned = mine && pinnedIds().includes(path);
    const o = orgOf(store.get().saved, path), unread = !!o.unread, asleep = snoozedNow(o);
    /* unread, snooze and groups need this computer's Fridae to be 3.0.14 or later; Settle works on any */
    const org = mine && orgReady(store.get().saved);
    const moves = chat && c!.open && !c!.busy ? moveTargets(path) : [];
    body = (
      <>
        {m.kind === "none" && item("New chat", () => host.newChat(path))}
        {c && item("Open", () => host.openChatById(path))}
        {chat && c!.open && item("Rename", () => renameChat(path))}
        {mine && item(pinned ? "Unpin" : "Pin to top", () => { void runChatOp("pin:" + path, "/api/chat-pin", { id: path, on: !pinned }, pinned ? "Could not unpin the chat." : "Could not pin the chat."); back(); })}
        {org && item(unread ? "Mark read" : "Mark unread", () => { void setUnread(path, !unread); back(); })}
        {(mine || (here && !c!.busy)) && <hr />}
        {mine && item(c!.busy ? "Stop and settle" : "Settle", () => settleChats([path]))}
        {org && asleep && item("Wake now", () => { void snoozeChat(path, 0); back(); })}
        {org && go("Snooze", "z")}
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
    <div class={"menu ctx" + (m.on ? " on" : "") + (m.end ? " end" : "")} id="proj-menu" ref={ref} role="menu" aria-label={m.name} onKeyDown={keys}>
      {body}
    </div>
  );
}
