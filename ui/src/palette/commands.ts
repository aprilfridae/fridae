/* What each shortcut does (keys.ts names them), shared by the keyboard and the palette's rows. The keyboard's one
   listener is put on the page by main.tsx (installKeys). */
import { store } from "../store";
import { host } from "../host";
import { H } from "../chat/host";
import { closeRoutines, closeSetup, closeUsage, openRoutines, openSetup, openUsage } from "../windows";
import { isAutonomousAgentsEnabled } from "../agents/servers";
import { match, type Cmd } from "./keys";
import { openPalette, pal, closePalette } from "./state";
import { findOpen } from "../chat/Find";
import { changesToggle } from "../changes/Changes";
import { ovMode, setMode } from "../overview/mode";
import { noteFindOpen } from "../overview/Knowledge";
import { exportChat } from "../chat/convo";

/* Export this chat (the palette's row, and the chat menu's): the chat in front, as a Markdown file in Downloads */
export function exportCurrent() {
  closePalette();
  const p = H.view === "chat" && H.current ? H.agents.get(H.current) : null;
  exportChat(p);
}

/* the chats of the project in front, as its list has them: where previous, next and Command+1 to 9 go */
export function projectChats(): { id: string; name: string }[] {
  const key = H.curProj || "";
  return (H.projectChats ? H.projectChats(key) : []).map((p: any) => ({ id: p.id, name: p.name }));
}

/* Settings, Usage and Routines are put away when a command goes to a chat or a page, so none stays open over what it opened */
export function leaveWindows() { closeSetup(); closeUsage(); closeRoutines(); }

export function run(cmd: Cmd, n?: number) {
  if (cmd !== "palette" && cmd !== "searchAll" && cmd !== "keys") closePalette();
  if (cmd === "newChat" || cmd === "newProject" || cmd === "overview" || cmd === "prevChat" || cmd === "nextChat" || cmd === "jump") leaveWindows();
  switch (cmd) {
    case "palette": if (pal.get().open && pal.get().mode === "all") closePalette(); else openPalette("all"); return;
    case "searchAll": openPalette("messages"); return;
    case "keys": openPalette("keys"); return;
    /* in a chat, Find in it; on Overview, Find a note (on the Knowledge map, shown first if need be) */
    case "find":
      if (H.view === "chat" && H.current) { leaveWindows(); findOpen(); }   /* over Settings or Usage, they are put away first */
      else if (store.get().nav.view === "all") { if (ovMode.get() !== "knowledge") setMode("knowledge"); noteFindOpen(); }
      return;
    case "changes": if (H.view === "chat") { leaveWindows(); changesToggle(); } return;
    case "newChat": host.newChat(H.curProj || ""); return;
    case "newProject": host.showNewProject(); return;
    case "overview": host.showAll(); return;
    case "usage": openUsage(); return;
    case "routines": if (isAutonomousAgentsEnabled()) openRoutines(); return;
    case "settings": openSetup(); return;
    case "prevChat": case "nextChat": case "jump": {
      const list = projectChats();
      if (!list.length) return;
      const i = list.findIndex((c) => c.id === H.current);
      const to = cmd === "jump" ? list[(n || 1) - 1] : list[(i + (cmd === "nextChat" ? 1 : list.length - 1) + (i < 0 ? 1 : 0)) % list.length];
      if (to) host.openChatById(to.id);
      return;
    }
  }
}

/* Settings and Usage are windows over the page: there only the palette, Settings, Usage and the list of shortcuts
   work (Settings' own Command+F is its search) */
const OVER_OK: Cmd[] = ["palette", "searchAll", "keys", "settings", "usage", "routines", "overview", "newProject"];
export function installKeys() {
  document.addEventListener("keydown", (e) => {
    if (e.defaultPrevented) return;
    const m = match(e);
    if (!m) return;
    const over = document.body.classList.contains("setup") || document.body.classList.contains("usage") || document.body.classList.contains("routines") || store.get().settings.open;
    if (over && !OVER_OK.includes(m.cmd)) return;
    e.preventDefault(); e.stopPropagation();
    run(m.cmd, m.n);
  });
}
