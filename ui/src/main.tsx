/* The new screens' way in. The old page (ui/index.html) calls fridae.mount("<screen>", element) where it used to
   paint that screen itself, writes what it fetches into fridae.store, and hands over what the screens need of it
   with fridae.setHost. What the old page still needs of a moved screen is here too (windows, settings, usage, ai, skills). */
import { Asks } from "./remote/Pair";
import { render, type ComponentType } from "preact";
import { bootApp } from "./app/events";
import { store } from "./store";
import { setHost } from "./host";
import * as ai from "./ai";
import { Lightbox, zoom } from "./review/Lightbox";
import { Settings } from "./settings/Settings";
import { closeSettings, openSettings, showPage } from "./settings/state";
import { skCount, skOpen } from "./settings/skills-data";
import { loadRag } from "./settings/Rag";
import { UsageWindow } from "./usage/UsageWindow";
import { RoutinesWindow } from "./routines/RoutinesWindow";
import { Sidebar, SideOver } from "./sidebar/Sidebar";
import { Overview } from "./overview/Overview";
import { stats } from "./overview/graph";
import { kstats } from "./overview/Knowledge";
import * as windows from "./windows";
import { loadUsage, loadUsageSoon } from "./usage/usage";
import { loadRoutines, loadRoutinesSoon } from "./routines/routines";
import { installCopyClean } from "./copyClean";
import "./review/review.css";
import "./settings/settings.css";
import "./usage/usage.css";
import "./routines/routines.css";
import { ChatMain, TopBar, chat } from "./chat/index";
import { Promos, promos } from "./promos/Promos";
import { onEngine } from "./promos/engine";
import { NewProject, newProject } from "./project/NewProject";
import { ProjectPanel, project } from "./project/Project";
import { WindowBar, setUpFrame } from "./ui/WindowBar";
import "./ui/window.css";
import { api } from "./api";
import { Palette } from "./palette/Palette";
import { installKeys, run as runCommand } from "./palette/commands";
import * as remoteRoute from "./remote/route";
import { boxStatus, start as startRemote, withHistory, withProjects } from "./remote/remote";

const screens: Record<string, ComponentType<any>> = { lightbox: Lightbox, settings: Settings, usage: UsageWindow, routines: RoutinesWindow, sidebar: Sidebar, "side-over": SideOver, overview: Overview,
  chat: ChatMain, "chat-top": TopBar, promos: Promos, newproj: NewProject, project: ProjectPanel, "win-bar": WindowBar };

function mount(name: string, el: Element, props?: Record<string, unknown>) {
  const Screen = screens[name];
  if (!Screen) throw new Error("No screen called " + name);
  render(<Screen {...(props || {})} />, el);
}

const w = window as any;
w.fridae = {
  mount, store, zoom, setHost, ai, windows,
  overview: { stats, knowledge: kstats },
  settings: { open: openSettings, close: closeSettings, show: showPage, rag: loadRag },
  usage: { load: loadUsage, soon: loadUsageSoon },
  routines: { load: loadRoutines, soon: loadRoutinesSoon },
  skills: { open: skOpen, count: skCount },
  chat,
  /* a shortcut's command by name (palette/keys.ts), for the page and the harness */
  command: runCommand,
  promos: { ...promos, onEngine }, project, newProject,
  /* the old page's api() comes here, so a call about another computer's chat or project goes there (remote/route.ts) */
  api,
  remote: { start: startRemote, withProjects, withHistory, boxStatus, machineOf: remoteRoute.machineOf, bare: remoteRoute.bare, homeOf: remoteRoute.homeOf, isHome: remoteRoute.isHome, at: remoteRoute.at },
};
setUpFrame();
/* the palette (Command+K) lives over everything, in a box of its own; the keyboard's shortcuts are one listener */
{ const box = document.createElement("div"); box.id = "pal-host"; document.body.appendChild(box); render(<Palette />, box); installKeys(); }
/* a computer asking to connect is asked about on every screen, not only beside the chats */
{ const box = document.createElement("div"); box.id = "asks-host"; document.body.appendChild(box); render(<Asks />, box); }
installCopyClean();  /* what is copied from the window never carries its token (copyClean.ts) */
bootApp();
/* the old page ran first: whatever it kept for the new screens is handed over now */
if (typeof w.fridaeReady === "function") w.fridaeReady();
loadUsage(); setInterval(() => { if (!document.hidden) loadUsage(); }, 60000);
