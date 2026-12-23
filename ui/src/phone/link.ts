/* Joins the phone's screens to the app. What the rest of the app asks for ("open this chat", "open Settings") brings up
   the phone's screen for it; and the screen in front decides what the app has open behind it. */
import { store } from "../store";
import { app } from "../app/state";
import { openSettings, closeSettings, resolvePage } from "../settings/state";
import { loadGithub } from "../project/github";
import { loadEngine } from "../promos/engine";
import { loadUsage } from "../usage/usage";
import { changesClose, sheet } from "../changes/state";
import { closePops } from "../chat/compose";
import { set as setProject } from "../project/strip";
import { projOf } from "../project/kind";
import { loadApps } from "../project/apps";
import type { Host } from "../host";
import { frontChat, home, items, keepPlace, keptPlace, link, show, startHistory, tab, topOf, type Screen } from "./nav";
import { onPhone, watchPhone } from "./mode";

let plain: Host | null = null;

link.enter = (top, all) => {
  if (!onPhone() || !plain) return;
  closePops();
  const has = (k: Screen["k"]) => all.some((i) => i.screen?.k === k);
  const st = store.get().settings;
  if (top?.k === "settings") {
    if (!st.open || st.page !== resolvePage(top.page)) openSettings(top.page);
  }
  else if (st.open) setTimeout(() => { if (onPhone() && !items.get().some((i) => i.screen?.k === "settings")) closeSettings(); }, 450); // once it has moved out of view
  store.set({ usageOpen: tab.get() === "stats" });
  if (tab.get() === "stats" && !top) { void loadUsage(); void plain.refresh(); }
  if (sheet.get().open && !has("changes")) changesClose();
  /* the map draws all the time it is in view, and Shorts plays: neither goes on behind another screen */
  if (!has("map") && !has("shorts") && !has("newproj") && app.view !== "chat" && app.booted) plain.setView("chat");
  if (top?.k === "chat" && top.id && app.current !== top.id && app.agents.has(top.id)) plain.openChat(top.id);
  keepPlace();
};

const chatNow = () => { show({ k: "chat", id: app.current }); };

/** The app's ways to open things, each also showing the phone's screen for it. */
export function phoneHost(h: Host): Host {
  plain = h;
  const then = <A extends unknown[]>(f: (...a: A) => unknown, after: (...a: A) => void) => (...a: A) => {
    const r = f(...a);
    if (!onPhone()) return r as any;
    if (r instanceof Promise) return r.then((v) => { after(...a); return v; });
    after(...a);
    return r as any;
  };
  const viewOf = (v: string) => v === "all" ? show({ k: "map" }) : v === "promos" ? show({ k: "shorts" }) : v === "newproj" ? show({ k: "newproj" }) : chatNow();
  return {
    ...h,
    openChat: then(h.openChat, chatNow),
    openChatById: then(h.openChatById, chatNow),
    openSaved: then(h.openSaved, chatNow),
    newChat: then(h.newChat, chatNow),
    openWaiting: then(h.openWaiting, chatNow),
    showAll: then(h.showAll, () => viewOf("all")),
    showNewProject: then(h.showNewProject, () => viewOf("newproj")),
    setView: then(h.setView, viewOf),
    showProject: then(h.showProject, (path, t) => (t ? viewOf(t) : show({ k: "project", path }))),
    example: then(h.example, (what) => { if (what[0] !== "@") chatNow(); }),
    projectDeleted: then(h.projectDeleted, () => home("projects")),
  };
}

/* --- asked for from anywhere --- */
export function phoneSettings(page?: string): boolean {
  if (!onPhone()) return false;
  if (page) show({ k: "settings", page }); else home("settings");
  void plain?.refresh(); loadEngine(); loadGithub();
  return true;
}
export function phoneProject(path: string): boolean {
  if (!onPhone()) return false;
  const pr = projOf(path);
  setProject({ open: true, path, name: pr?.name || "Project", out: "", del: false, delOut: "", delBusy: false, iconOpen: false, iconBusy: false, iconErr: "", copiedPath: false });
  loadApps();
  show({ k: "setup", path });
  return true;
}
/** A project's own page. The app's project is that one from here on, so its changes and new chats are the right ones. */
export function openProjectPage(path: string) { plain?.showProject(path, "chat"); show({ k: "project", path }); }
/** Changes for the chat in front, or for a project without one. */
export function openChanges() {
  const chat = app.current || "";
  sheet.set({ open: true, chat, pick: Math.max(0, (frontChat()?.changes?.length || 1) - 1), n: sheet.get().n + 1 });
  show({ k: "changes" });
}

export function startPhone() {
  const kept = keptPlace();
  if (kept.tab) tab.set(kept.tab);
  watchPhone((on) => {
    if (on) {
      document.body.classList.remove("setup", "usage"); closeSettings(); store.set({ usageOpen: tab.get() === "stats" });
      /* a desktop window made narrow keeps its chat; a phone whose page is still being laid out opens on its list */
      if (app.booted && performance.now() > 4000) show({ k: "chat", id: app.current }, true);
      return;
    }
    items.set([]); closeSettings(); store.set({ usageOpen: false });
  });
  startHistory();
  /* "Ask about this change" closes the sheet of changes to get to the message box */
  let was = false;
  sheet.watch(() => {
    const open = sheet.get().open;
    if (was && !open && onPhone() && topOf()?.k === "changes") show({ k: "chat", id: app.current });
    was = open;
  });
  /* the first message gives a new chat its name in the app: the screen follows */
  let booted = false;
  store.subscribe(() => {
    if (!onPhone()) return;
    if (!booted && app.bootMark !== Infinity) {
      booted = true;
      if (kept.chat && app.agents.has(kept.chat)) { if (app.current !== kept.chat) plain?.openChat(kept.chat); show({ k: "chat", id: kept.chat }, true); }
    }
    const top = topOf(), { nav, settings } = store.get(), now = nav.chat;
    /* a page opened from another settings page (a plugin, a search result) is a screen too */
    if (top?.k === "settings" && settings.open && settings.page !== resolvePage(top.page)) show({ k: "settings", page: settings.page });
    if (top?.k === "chat" && top.id !== now) { top.id = now; keepPlace(); }
  });
}
