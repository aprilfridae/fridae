/* Joins the phone's screens to the app. What the rest of the app asks for ("open this chat", "open Settings") brings up
   the phone's screen for it; and the screen in front decides what the app has open behind it. */
import { store } from "../store";
import { app } from "../app/state";
import { openSettings, closeSettings, resolvePage } from "../settings/state";
import { loadGithub } from "../project/github";
import { loadEngine } from "../promos/engine";
import { loadUsage } from "../usage/usage";
import { closePops } from "../chat/compose";
import { ALL_PROJECTS, closeSidebarTray, projectScope, setProjectScope } from "../sidebar/scope";
import type { Host } from "../host";
import { home, items, keepPlace, keptPlace, keptTab, leaving, leftChat, link, show, startHistory, tab, topOf } from "./nav";
import { onPhone, watchPhone } from "./mode";

let plain: Host | null = null;

/** Shorts shows one project's: the one the list is narrowed to. */
export function shortsOf(path: string) { if (store.get().nav.proj !== path) plain?.showProject(path, "promos"); }

/* The map and Shorts are drawn on the app's stage, as a chat is. */
const VIEW: Record<string, string> = { map: "all", shorts: "promos" };

link.enter = (top) => {
  if (!onPhone() || !plain) return;
  closePops(); closeSidebarTray();
  const st = store.get().settings, here = tab.get();
  if (top?.k === "settings") {
    if (!st.open || st.page !== resolvePage(top.page)) openSettings(top.page);
  }
  else if (st.open) setTimeout(() => { if (onPhone() && !items.get().some((i) => i.screen?.k === "settings")) closeSettings(); }, 450); // once it has moved out of view
  store.set({ usageOpen: here === "stats" });
  if (here === "stats" && !top) { void loadUsage(); void plain.refresh(); }
  const view = top?.k === "chat" ? "chat" : top?.k === "newproj" ? "newproj" : VIEW[here] || "chat";
  if (app.view !== view && app.booted) { if (view === "all") plain.showAll(); else plain.setView(view); }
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
  const viewOf = (v: string) => v === "all" ? home("map") : v === "promos" ? home("shorts") : v === "newproj" ? show({ k: "newproj" }) : chatNow();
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
    showProject: then(h.showProject, (_path, view) => viewOf(view || "chat")),
    example: then(h.example, (what) => { if (what[0] !== "@") chatNow(); }),
    projectDeleted: then(h.projectDeleted, () => home("chats")),
  };
}

/** Settings, asked for from anywhere: one page of it, or the list. */
export function phoneSettings(page?: string): boolean {
  if (!onPhone()) return false;
  if (page) show({ k: "settings", page }); else home("settings");
  void plain?.refresh(); loadEngine(); loadGithub();
  return true;
}

export function startPhone() {
  const kept = keptPlace();
  if (keptTab(kept.tab)) tab.set(kept.tab);
  watchPhone((on) => {
    if (on) {
      if (!projectScope.get()) setProjectScope(ALL_PROJECTS);
      document.body.classList.remove("setup", "usage"); closeSettings(); store.set({ usageOpen: tab.get() === "stats" });
      /* a desktop window made narrow keeps its chat; a phone whose page is still being laid out opens on its list */
      if (app.booted && performance.now() > 4000) show({ k: "chat", id: app.current }, true);
      return;
    }
    items.set([]); closeSettings(); store.set({ usageOpen: false });
  });
  startHistory();
  let booted = false;
  store.subscribe(() => {
    if (!onPhone()) return;
    if (!booted && app.bootMark !== Infinity) {
      booted = true;
      if (kept.chat && app.agents.has(kept.chat)) { if (app.current !== kept.chat) plain?.openChat(kept.chat); show({ k: "chat", id: kept.chat }, true); }
      else link.enter(topOf(), items.get());
    }
    const top = topOf(), { nav, settings } = store.get(), now = nav.chat;
    /* a page opened from another settings page (a plugin, a search result) is a screen too */
    if (top?.k === "settings" && settings.open && settings.page !== resolvePage(top.page)) show({ k: "settings", page: settings.page });
    /* the first message gives a new chat its name in the app: the screen follows */
    if (top?.k !== "chat" || top.id === now) return;
    if (top.id && top.id === leaving.chat) { leftChat(); return; }
    top.id = now; keepPlace();
  });
}
