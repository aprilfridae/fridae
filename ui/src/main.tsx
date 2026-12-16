/* Entry bundle: core chat & sidebar load immediately; secondary screens split into lazy /chunks/* modules. */
import "./base.css";
import { render, type ComponentType } from "preact";
import { useEffect, useState } from "preact/hooks";
import { Asks } from "./remote/Pair";
import { bootApp } from "./app/events";
import { store, useStore, type State } from "./store";
import { host, setHost } from "./host";
import * as ai from "./ai";
import { zoom } from "./review/zoom";
import { closeSettings, openSettings, showPage } from "./settings/state";
import { skCount, skOpen } from "./settings/skills-data";
import { Sidebar, SideOver } from "./sidebar/Sidebar";
import * as windows from "./windows";
import { loadUsage, loadUsageSoon } from "./usage/usage";
import { loadRoutines, loadRoutinesSoon } from "./routines/routines";
import { installCopyClean } from "./util";
/* All screen stylesheets live here so esbuild emits one consolidated /app.css without unloaded chunk styles. */
import "./review/review.css";
import "./settings/settings.css";
import "./usage/usage.css";
import "./routines/routines.css";
import "./agents/agents.css";
import "./overview/overview.css";
import "./remote/remote.css";
import "./setup/setup.css";
import "./palette/palette.css";
import "./project/issues.css";
import "./project/projectScripts.css";
import "./ui/window.css";
import "./ui/slide.css";
import { ChatMain, TopBar, chat } from "./chat/index";
import { onEngine } from "./promos/engine";
import { addPaths, loadPromos, prNote, promoPick, promoProj, upsert } from "./promos/lib";
import { ProjectPanel, project } from "./project/Project";
import { WindowBar, setUpFrame } from "./ui/WindowBar";
import { api } from "./api";
import { pal } from "./palette/state";
import { installKeys, run as runCommand } from "./palette/commands";
import * as remoteRoute from "./remote/route";
import { boxStatus, start as startRemote, withHistory, withProjects } from "./remote/remote";

let ovMod: { stats?: () => any; kstats?: (w?: boolean, h?: string) => any } = {};

function gatedLazy<P extends Record<string, any>>(pickOpen: (s: State) => boolean, load: () => Promise<ComponentType<P>>, keepMounted = false): ComponentType<P> {
  let Cached: ComponentType<P> | null = null, pending: Promise<ComponentType<P>> | null = null;
  return function LazyScreen(props: P) {
    const active = useStore(pickOpen), [Comp, setComp] = useState<ComponentType<P> | null>(() => Cached);
    useEffect(() => {
      if (!active || Cached) return;
      let alive = true;
      pending = pending || load().then((c) => (Cached = c));
      void pending.then((c) => { if (alive) setComp(() => c); }, () => {
        pending = null;
        try { const k = "fridae_chunk_reload"; if (Date.now() - Number(sessionStorage.getItem(k) || "0") > 5000) { sessionStorage.setItem(k, String(Date.now())); location.reload(); } } catch {}
      });
      return () => { alive = false; };
    }, [active]);
    return Comp && (active || keepMounted) ? <Comp {...props} /> : null;
  };
}

const newProject = {
  open() { host.loadProjects(); setTimeout(() => (document.getElementById("np-name") as HTMLInputElement | null)?.focus(), 0); },
};

let PaletteCached: ComponentType<any> | null = null, palettePending: Promise<ComponentType<any>> | null = null;
function LazyPalette() {
  const open = pal.use().open, [Comp, setComp] = useState<ComponentType<any> | null>(() => PaletteCached);
  useEffect(() => {
    if (!open || PaletteCached) return;
    let alive = true;
    palettePending = palettePending || import("./palette/Palette").then((m) => {
      PaletteCached = m.Palette;
      const cur = pal.get();
      if (cur.open) pal.set({ ...cur, n: cur.n + 1 });
      return m.Palette;
    });
    void palettePending.then((c) => { if (alive) setComp(() => c); }, () => { palettePending = null; });
    return () => { alive = false; };
  }, [open]);
  return Comp ? <Comp /> : null;
}

const screens: Record<string, ComponentType<any>> = {
  sidebar: Sidebar, "side-over": SideOver, chat: ChatMain, "chat-top": TopBar, project: ProjectPanel, "win-bar": WindowBar,
  lightbox: gatedLazy((s) => !!s.light, () => import("./review/Lightbox").then((m) => m.Lightbox), true),
  newproj: gatedLazy((s) => s.nav.view === "newproj", () => import("./project/NewProject").then((m) => m.NewProject)),
  settings: gatedLazy((s) => s.settings.open, () => import("./settings/Settings").then((m) => m.Settings)),
  usage: gatedLazy((s) => s.usageOpen, () => import("./usage/UsageWindow").then((m) => m.UsageWindow)),
  promos: gatedLazy((s) => s.nav.view === "promos", () => import("./promos/Promos").then((m) => m.Promos)),
  overview: gatedLazy((s) => s.nav.view === "all", async () => {
    const [ov, g, k] = await Promise.all([import("./overview/Overview"), import("./overview/graph"), import("./overview/Knowledge")]);
    ovMod = { stats: g.stats, kstats: k.kstats };
    return ov.Overview;
  }),
};

const promosProxy = {
  open: () => import("./promos/Promos").then((m) => m.promos.open()), load: () => loadPromos(), add: upsert, addPaths, onEngine,
  note: (text: string) => { promoPick.set("new"); prNote(text); },
  dragIn: () => { if (promoPick.get() !== "new") promoPick.set("new"); },
  show(id: string, agent?: string) {
    void import("./promos/Promos").then((m) => m.promos.show(id, agent)).catch(() => {
      const k = promoProj(agent), cur = store.get().nav.proj;
      promoPick.set(id);
      if (k && k !== cur) host.showProject(k, "promos"); else host.setView("promos");
    });
  },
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
  usage: { load: loadUsage, soon: loadUsageSoon }, routines: { load: loadRoutines, soon: loadRoutinesSoon }, skills: { open: skOpen, count: skCount },
  remote: { start: startRemote, withProjects, withHistory, boxStatus, machineOf: remoteRoute.machineOf, bare: remoteRoute.bare, homeOf: remoteRoute.homeOf, isHome: remoteRoute.isHome, at: remoteRoute.at },
};

const overlayParams = typeof location !== "undefined" ? new URLSearchParams(location.search) : null;
const isSkydiveOverlayWin = overlayParams?.get("skydive_overlay") === "1";
const isIslandOverlayWin = overlayParams?.get("island_overlay") === "1";

if (isIslandOverlayWin) {
  document.documentElement.classList.add("sk-overlay-win");
  document.body.classList.add("sk-overlay-win");
  document.body.innerHTML = "";
  mountOverlay("island-host", <NotchIsland />);
  void loadIsland();
  void (async () => {
    let after = 0;
    for (;;) {
      try {
        const r: any = await api("/api/events?after=" + after + (after === 0 ? "&wait=0" : ""));
        if (typeof r?.last === "number") after = r.last;
        if (Array.isArray(r?.events)) {
          for (const e of r.events) {
            if (typeof e?.id === "number" && e.id > after) after = e.id;
            const k = e?.kind || e?.type;
            if (k === "island") onIslandEvent(e.data || e);
            else if (k === "island_audio") onIslandAudioEvent(e.data || e);
            else if (k === "skydive") onSkydiveEvent(e.data || e);
          }
        }
      } catch {
        await new Promise((ok) => setTimeout(ok, 600));
      }
    }
  })();
} else if (isSkydiveOverlayWin) {
  document.documentElement.classList.add("sk-overlay-win");
  document.body.classList.add("sk-overlay-win");
  document.body.innerHTML = "";
  mountOverlay("skydive-host", <SkydiveOverlay />);
  void loadSkydive();
  void (async () => {
    let after = 0;
    for (;;) {
      try {
        const r: any = await api("/api/events?after=" + after + (after === 0 ? "&wait=0" : ""));
        if (typeof r?.last === "number") after = r.last;
        if (Array.isArray(r?.events)) {
          for (const e of r.events) {
            if (typeof e?.id === "number" && e.id > after) after = e.id;
            if (e?.kind === "skydive" || e?.type === "skydive") onSkydiveEvent(e.data || e);
          }
        }
      } catch {
        await new Promise((ok) => setTimeout(ok, 600));
      }
    }
  })();
} else {
  setUpFrame();
  mountOverlay("pal-host", <LazyPalette />);
  installKeys();
  mountOverlay("asks-host", <Asks />);
  installSkydiveKeys();
  installCopyClean();
  bootApp();
  void loadIsland();
  if (typeof w.fridaeReady === "function") w.fridaeReady();
  loadUsage();
  setInterval(() => { if (!document.hidden) loadUsage(); }, 60000);
}

import "./chat/fileCard.css";
import "./chat/skydive.css";
import "./ui/coffee.css";
import "./chat/audioCard";
import { SkydiveOverlay } from "./chat/SkydiveOverlay";
import { NotchIsland } from "./chat/NotchIsland";
import { loadIsland, onIslandAudioEvent, onIslandEvent } from "./chat/island";
import { installSkydiveKeys, loadSkydive, onSkydiveEvent } from "./chat/skydive";
