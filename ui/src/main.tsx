/* Entry bundle: core chat & sidebar load immediately; secondary screens split into lazy /chunks/* modules. */
import "./base.css";
import { render, type ComponentType } from "preact";
import { Asks } from "./remote/Asks";
import { bootApp } from "./app/events";
import { store, useStore } from "./store";
import { laterWhen } from "./ui/later";
import { host, setHost } from "./host";
import * as ai from "./ai";
import { zoom } from "./review/zoom";
import { closeSettings, openSettings, showPage } from "./settings/state";
import { skCount, skOpen } from "./settings/skills-data";
import { Sidebar, SideOver } from "./sidebar/Sidebar";
import * as windows from "./windows";
import { loadUsage, loadUsageSoon } from "./usage/usage";
import { installCopyClean } from "./util";
/* All screen stylesheets live here so esbuild emits one consolidated /app.css without unloaded chunk styles. */
import "./review/review.css";
import "./settings/settings.css";
import "./usage/usage.css";
import "./settings/memory.css";
import "./agents/agents.css";
import "./overview/overview.css";
import "./remote/remote.css";
import "./setup/setup.css";
import "./palette/palette.css";
import "./project/issues.css";
import "./ui/window.css";
import "./ui/slide.css";
import "./ui/dither.css";
import { layDither } from "./ui/botDither";
import "./promos/shorts.css";
import "./chat/shortsMenus.css";
import { ChatMain, TopBar, chat } from "./chat/index";
import { onEngine } from "./promos/engine";
import { upsert } from "./promos/lib";
import { openShort } from "./promos/library";
import { pd, project, stripOpen } from "./project/strip";
import { WindowBar, setUpFrame } from "./ui/WindowBar";
import { api } from "./api";
import { pal } from "./palette/state";
import { installKeys, run as runCommand } from "./palette/commands";
import * as remoteRoute from "./remote/route";
import { boxStatus, projectsGone, start as startRemote, withHistory, withProjects } from "./remote/remote";

layDither();
let ovMod: { stats?: () => any; kstats?: (w?: boolean, h?: string) => any } = {};

const newProject = {
  open() { host.loadProjects(); setTimeout(() => (document.getElementById("np-name") as HTMLInputElement | null)?.focus(), 0); },
};

const LazyPalette = laterWhen(() => pal.use().open, () => import("./palette/Palette").then((m) => {
  const cur = pal.get();
  if (cur.open) pal.set({ ...cur, n: cur.n + 1 });
  return m.Palette;
}), true);

const screens: Record<string, ComponentType<any>> = {
  sidebar: Sidebar, "side-over": SideOver, chat: ChatMain, "chat-top": TopBar, "win-bar": WindowBar,
  project: laterWhen(() => { const open = pd.use().open, strip = stripOpen.use(); return open && !strip; }, () => import("./project/Project").then((m) => m.ProjectPanel)),
  lightbox: laterWhen(() => useStore((s) => !!s.light), () => import("./review/Lightbox").then((m) => m.Lightbox), true),
  newproj: laterWhen(() => useStore((s) => s.nav.view === "newproj"), () => import("./project/NewProject").then((m) => m.NewProject)),
  settings: laterWhen(() => useStore((s) => s.settings.open), () => import("./settings/Settings").then((m) => m.Settings)),
  usage: laterWhen(() => useStore("usageOpen"), () => import("./usage/UsageWindow").then((m) => m.UsageWindow)),
  promos: laterWhen(() => useStore((s) => s.nav.view === "promos"), () => import("./promos/Promos").then((m) => m.Promos)),
  overview: laterWhen(() => useStore((s) => s.nav.view === "all"), async () => {
    const [ov, g, k] = await Promise.all([import("./overview/Overview"), import("./overview/graph"), import("./overview/Knowledge")]);
    ovMod = { stats: g.stats, kstats: k.kstats };
    return ov.Overview;
  }),
};

const promosProxy = {
  open: () => import("./promos/Promos").then((m) => m.promos.open()), add: upsert, onEngine,
  /* From a chat's "Open in Shorts": the panel opens on that short. */
  show: (id: string) => openShort(id),
};

function mount(name: string, el: Element, props?: Record<string, unknown>) {
  const Screen = screens[name];
  if (!Screen) throw new Error("No screen called " + name);
  render(<Screen {...(props || {})} />, el);
}
const mountOverlay = (id: string, el: preact.JSX.Element) => render(el, document.body.appendChild(Object.assign(document.createElement("div"), { id })));

const w = window as any;
w.fridae = {
  mount, store, zoom, setHost, ai, windows, chat, command: runCommand, promos: promosProxy, project, newProject, api,
  overview: { stats: () => ovMod.stats?.() ?? null, knowledge: (where?: boolean, how?: string) => ovMod.kstats?.(where, how) ?? null },
  settings: { open: openSettings, close: closeSettings, show: showPage, rag: () => import("./settings/Rag").then((m) => m.loadRag()) },
  usage: { load: loadUsage, soon: loadUsageSoon }, skills: { open: skOpen, count: skCount },
  remote: { start: startRemote, withProjects, withHistory, projectsGone, boxStatus, machineOf: remoteRoute.machineOf, bare: remoteRoute.bare, homeOf: remoteRoute.homeOf, isHome: remoteRoute.isHome, at: remoteRoute.at },
};

setUpFrame();
mountOverlay("pal-host", <LazyPalette />);
installKeys();
mountOverlay("asks-host", <Asks />);
installCopyClean();
bootApp();
if (typeof w.fridaeReady === "function") w.fridaeReady();
loadUsage();
setInterval(() => { if (!document.hidden) loadUsage(); }, 60000);

import "./chat/fileCard.css";
import "./ui/coffee.css";
/* After every screen's own styles above, so its margins hold on them. */
import "./layout.css";
import "./chat/audioCard";
