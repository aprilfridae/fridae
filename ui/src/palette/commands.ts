/* Keyboard shortcut dispatch shared by keydown listener and command palette rows. */
import { store } from "../store";
import { host } from "../host";
import { H } from "../chat/host";
import { closeRoutines, closeSetup, closeUsage, openRoutines, openSetup, openUsage } from "../windows";
import { match, type Cmd } from "./keys";
import { openPalette, pal, closePalette } from "./state";
import { findOpen } from "../chat/Find";
import { changesToggle } from "../changes/Changes";
import { ovMode, setMode } from "../overview/mode";
import { noteFindOpen } from "../overview/Knowledge";
import { exportChat } from "../chat/convo";
import { lastProject } from "../app/lastProject";
import { back, forward } from "../sidebar/history";
import { isHome } from "../remote/route";

export const exportCurrent = () => { closePalette(); exportChat(H.view === "chat" && H.current ? H.agents.get(H.current) : null); };
export const projectChats = () => (H.projectChats ? H.projectChats(H.curProj || "") : []).map((p: any) => ({ id: p.id, name: p.name }));
export const leaveWindows = () => { closeSetup(); closeUsage(); closeRoutines(); };

const projectExists = (key: string) => key === "" || isHome(key) || store.get().projects.some((x) => x.path === key);
export const previousProject = () => lastProject(projectExists);

export function run(cmd: Cmd, n?: number) {
  if (cmd !== "palette" && cmd !== "searchAll" && cmd !== "keys" && cmd !== "projects") closePalette();
  if (["newChat", "newProject", "overview", "prevChat", "nextChat", "jump"].includes(cmd)) leaveWindows();
  if (cmd === "palette") return pal.get().open && pal.get().mode === "all" ? closePalette() : openPalette("all");
  if (cmd === "searchAll") return openPalette("messages");
  if (cmd === "keys") return openPalette("keys");
  if (cmd === "projects") return pal.get().open && pal.get().mode === "projects" ? closePalette(true) : openPalette("projects");
  if (cmd === "lastProject") {
    const to = previousProject();
    // With no other project yet, the key shows what there is to go to.
    if (to === null) return openPalette("projects");
    leaveWindows(); host.showProject(to, "chat");
    return;
  }
  if (cmd === "back") return back();
  if (cmd === "forward") return forward();
  if (cmd === "find") {
    if (H.view === "chat" && H.current) { leaveWindows(); findOpen(); }
    else if (store.get().nav.view === "all") { if (ovMode.get() !== "knowledge") setMode("knowledge"); noteFindOpen(); }
    return;
  }
  if (cmd === "changes") { if (H.view === "chat") { leaveWindows(); changesToggle(); } return; }
  if (cmd === "newChat") return host.newChat(H.curProj || "");
  if (cmd === "newProject") return host.showNewProject();
  if (cmd === "overview") return host.showAll();
  if (cmd === "usage") return openUsage();
  if (cmd === "routines") { openRoutines(); return; }
  if (cmd === "settings") return openSetup();
  const list = projectChats(); if (!list.length) return;
  const i = list.findIndex((c) => c.id === H.current);
  const to = cmd === "jump" ? list[(n || 1) - 1] : list[(i + (cmd === "nextChat" ? 1 : list.length - 1) + (i < 0 ? 1 : 0)) % list.length];
  if (to) host.openChatById(to.id);
}

const OVER_OK = new Set<Cmd>(["palette", "searchAll", "keys", "settings", "usage", "routines", "overview", "newProject", "projects", "lastProject", "back", "forward"]);
export function installKeys() {
  document.addEventListener("keydown", (e) => {
    if (e.defaultPrevented) return;
    const m = match(e); if (!m) return;
    const b = document.body.classList;
    if ((b.contains("setup") || b.contains("usage") || b.contains("routines") || store.get().settings.open) && !OVER_OK.has(m.cmd)) return;
    e.preventDefault(); e.stopPropagation();
    run(m.cmd, m.n);
  });
}
