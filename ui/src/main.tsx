/* Entry bundle: core chat & sidebar load immediately; secondary screens split into lazy /chunks/* modules. */
import { render, type ComponentType } from "preact";
import { useEffect, useState } from "preact/hooks";
import { Asks } from "./remote/Pair";
import { bootApp } from "./app/events";
import { store, useStore, type State } from "./store";
import { host, setHost } from "./host";
import * as ai from "./ai";
import { Lightbox, zoom } from "./review/Lightbox";
import { closeSettings, openSettings, showPage } from "./settings/state";
import { skCount, skOpen } from "./settings/skills-data";
import { Sidebar, SideOver } from "./sidebar/Sidebar";
import * as windows from "./windows";
import { loadUsage, loadUsageSoon } from "./usage/usage";
import { loadRoutines, loadRoutinesSoon } from "./routines/routines";
import { installCopyClean } from "./copyClean";
/* All screen stylesheets live here so esbuild emits one consolidated /app.css without unloaded chunk styles. */
import "./review/review.css";
import "./settings/settings.css";
import "./settings/skills-cleanup.css";
import "./settings/learning.css";
import "./settings/AboutYou.css";
import "./settings/history.css";
import "./usage/usage.css";
import "./routines/routines.css";
import "./agents/agents.css";
import "./overview/overview.css";
import "./remote/remote.css";
import "./ui/window.css";
import "./ui/side-drawer.css";
import { ChatMain, TopBar, chat } from "./chat/index";
import { onEngine } from "./promos/engine";
import { addPaths, loadPromos, prNote, promoPick, promoProj, upsert } from "./promos/lib";
import { NewProject, newProject } from "./project/NewProject";
import { ProjectPanel, project } from "./project/Project";
import { WindowBar, setUpFrame } from "./ui/WindowBar";
import { api } from "./api";
import { Palette } from "./palette/Palette";
import { installKeys, run as runCommand } from "./palette/commands";
import * as remoteRoute from "./remote/route";
import { boxStatus, start as startRemote, withHistory, withProjects } from "./remote/remote";

let ovMod: { stats?: () => any; kstats?: (w?: boolean, h?: string) => any } = {};

function gatedLazy<P extends Record<string, any>>(
  pickOpen: (s: State) => boolean,
  load: () => Promise<ComponentType<P>>
): ComponentType<P> {
  let Cached: ComponentType<P> | null = null;
  let pending: Promise<ComponentType<P>> | null = null;
  return function LazyScreen(props: P) {
    const active = useStore(pickOpen);
    const [Comp, setComp] = useState<ComponentType<P> | null>(() => Cached);
    useEffect(() => {
      if (!active || Cached) return;
      let alive = true;
      pending = pending || load().then((c) => { Cached = c; return c; });
      void pending.then(
        (c) => { if (alive) setComp(() => c); },
        () => {
          /* Stale chunk hash after an in-place UI update: never leave pending poisoned; reload once cleanly. */
          pending = null;
          try {
            const k = "fridae_chunk_reload";
            const last = Number(sessionStorage.getItem(k) || "0");
            if (Date.now() - last > 5000) {
              sessionStorage.setItem(k, String(Date.now()));
              location.reload();
            }
          } catch {}
        },
      );
      return () => { alive = false; };
    }, [active]);
    return active && Comp ? <Comp {...props} /> : null;
  };
}

const SettingsLazy = gatedLazy(
  (s) => s.settings.open,
  () => import("./settings/Settings").then((m) => m.Settings)
);
const UsageLazy = gatedLazy(
  (s) => s.usageOpen,
  () => import("./usage/UsageWindow").then((m) => m.UsageWindow)
);
const RoutinesLazy = gatedLazy(
  (s) => s.routinesOpen,
  () => import("./routines/RoutinesWindow").then((m) => m.RoutinesWindow)
);
const OverviewLazy = gatedLazy(
  (s) => s.nav.view === "all",
  async () => {
    const [ov, g, k] = await Promise.all([
      import("./overview/Overview"),
      import("./overview/graph"),
      import("./overview/Knowledge"),
    ]);
    ovMod = { stats: g.stats, kstats: k.kstats };
    return ov.Overview;
  }
);
const PromosLazy = gatedLazy(
  (s) => s.nav.view === "promos",
  () => import("./promos/Promos").then((m) => m.Promos)
);

const promosProxy = {
  open: () => import("./promos/Promos").then((m) => m.promos.open()),
  load: () => loadPromos(),
  add: upsert,
  addPaths,
  note: (text: string) => { promoPick.set("new"); prNote(text); },
  dragIn: () => { if (promoPick.get() !== "new") promoPick.set("new"); },
  show(id: string, agent?: string) {
    void import("./promos/Promos").then((m) => m.promos.show(id, agent)).catch(() => {
      const k = promoProj(agent), cur = store.get().nav.proj;
      promoPick.set(id);
      if (k && k !== cur) host.showProject(k, "promos"); else host.setView("promos");
    });
  },
  onEngine,
};

const screens: Record<string, ComponentType<any>> = {
  lightbox: Lightbox,
  settings: SettingsLazy,
  usage: UsageLazy,
  routines: RoutinesLazy,
  sidebar: Sidebar,
  "side-over": SideOver,
  overview: OverviewLazy,
  chat: ChatMain,
  "chat-top": TopBar,
  promos: PromosLazy,
  newproj: NewProject,
  project: ProjectPanel,
  "win-bar": WindowBar,
};

function mount(name: string, el: Element, props?: Record<string, unknown>) {
  const Screen = screens[name];
  if (!Screen) throw new Error("No screen called " + name);
  render(<Screen {...(props || {})} />, el);
}

const w = window as any;
w.fridae = {
  mount, store, zoom, setHost, ai, windows,
  overview: {
    stats: () => (ovMod.stats ? ovMod.stats() : null),
    knowledge: (where?: boolean, how?: string) => (ovMod.kstats ? ovMod.kstats(where, how) : null),
  },
  settings: {
    open: openSettings,
    close: closeSettings,
    show: showPage,
    rag: () => import("./settings/Rag").then((m) => m.loadRag()),
  },
  usage: { load: loadUsage, soon: loadUsageSoon },
  routines: { load: loadRoutines, soon: loadRoutinesSoon },
  skills: { open: skOpen, count: skCount },
  chat,
  command: runCommand,
  promos: promosProxy, project, newProject,
  api,
  remote: {
    start: startRemote, withProjects, withHistory, boxStatus,
    machineOf: remoteRoute.machineOf, bare: remoteRoute.bare, homeOf: remoteRoute.homeOf,
    isHome: remoteRoute.isHome, at: remoteRoute.at,
  },
};
setUpFrame();
{ const box = document.createElement("div"); box.id = "pal-host"; document.body.appendChild(box); render(<Palette />, box); installKeys(); }
{ const box = document.createElement("div"); box.id = "asks-host"; document.body.appendChild(box); render(<Asks />, box); }
installCopyClean();
bootApp();
if (typeof w.fridaeReady === "function") w.fridaeReady();
loadUsage();
setInterval(() => { if (!document.hidden) loadUsage(); }, 60000);
