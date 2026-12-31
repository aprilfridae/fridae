import type { ComponentChildren, ComponentType } from "preact";
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { useStore } from "../store";
import { host } from "../host";
import { Chevron, X } from "../ui/icons";
import { navListKey, useNavSlide } from "../ui/slide";
import { match } from "../palette/keys";
import { closeSetup } from "../windows";
import { SearchBar } from "../sidebar/SearchBar";
import { SideHead } from "../sidebar/SideHead";
import { onConsole } from "../console/mode";
import { Grip } from "../sidebar/Grip";
import { resolvePage, showPage, theNav, thePages } from "./state";
import { searchSettings, type Hit } from "./search";
import { changed, skillsWaiting } from "./skills-data";
import { SettingsRow } from "../ui/SettingsRow";
import { Group } from "../ui/Group";
import { Fold } from "./Fold";
import { catalog, installs } from "./catalog";
import { Marketplace, PluginPage, Workspaces, PluginNotice } from "./Plugins";
import { General } from "./General";
import { useHeadlessServers } from "../agents/servers";
import "./sheet.css";
import { halt, listen, still } from "../util";

/* `asks`: the page has to ask what it shows, and says itself when that is there. */
export function lazyPage(load: () => Promise<ComponentType<any>>, asks?: boolean): ComponentType<{ onReady?: () => void }> {
  let Cached: ComponentType<any> | null = null, pending: Promise<ComponentType<any>> | null = null;
  return function LazySettingsPage({ onReady }: { onReady?: () => void }) {
    const [Comp, setComp] = useState<ComponentType<any> | null>(() => Cached);
    const wasAsync = useRef(!Cached);
    useEffect(() => {
      if (Cached) return;
      let alive = true;
      pending = pending || load().then((c) => (Cached = c));
      void pending.then((c) => { if (alive) setComp(() => c); }, () => { pending = null; });
      return () => { alive = false; };
    }, []);
    useLayoutEffect(() => { if (Comp && !asks && wasAsync.current && onReady) { wasAsync.current = false; onReady(); } }, [Comp]);
    return Comp ? asks ? <Comp onReady={onReady} /> : <Comp /> : null;
  };
}

const LazyAppearance = lazyPage(() => import("./Appearance").then((m) => m.Appearance));
const LazyConnections = lazyPage(() => import("./Connections").then((m) => m.Connections));

const LazySkills = lazyPage(() => import("./Skills").then((m) => m.Skills));
const LazyCleanup = lazyPage(() => import("./Cleanup").then((m) => m.Cleanup));
const LazyAbout = lazyPage(() => import("./About").then((m) => m.About));

const LazyImport = lazyPage(() => import("./ImportChats").then((m) => m.ImportChats), true);

const LazyComputersToolsPage = lazyPage(async () => {
  const [{ Remote }, { Tools }, { IntegrationsTab }] = await Promise.all([
    import("./Remote"),
    import("./Tools"),
    import("../agents/IntegrationsTab"),
  ]);
  return function ComputersToolsPage() {
    const { primary } = useHeadlessServers();
    return <><Remote /><Tools />{primary && <Group id="set-connections" title="Integrations">
      <Fold id="set-connections-fold" title="App integrations" hint={primary.name}>
        <IntegrationsTab machine={primary.id} />
      </Fold>
    </Group>}</>;
  };
});

const LazyMemoryPage = lazyPage(async () => {
  const [{ SkillsCleanup }, { History }, { Chats }] = await Promise.all([
    import("./SkillsCleanup"),
    import("./History"),
    import("./Chats"),
  ]);
  return function MemoryPage() {
    changed.use();
    return <>
      <Group title="Notes">
        <SettingsRow id="set-markdown" title="Markdown files"
          desc="Use /remember to save a note and /recall to read it. Project decisions go in PROJECT.md and private preferences go in USER.md."
          more="Jobs keep separate progress notes. For older notes, open Files and notes in General on the computer where they were saved." />
      </Group>
      <Group id="st-adv-memory" title="History and storage">
        <Fold title="Memory and skill changes"><History /></Fold>
        <Fold title="Saved chats and compaction"><Chats /></Fold>
        <Fold title="Skill recovery" id="st-cleanup"><SkillsCleanup /></Fold>
      </Group>
    </>;
  };
});

export type Views = Record<string, ComponentType<{ onReady?: () => void }>>;
export const VIEWS: Views = {
  general: General, appearance: LazyAppearance, import: LazyImport, ais: LazyConnections, plugins: Marketplace, workspaces: Workspaces,
  ...Object.fromEntries(catalog.map(item => [item.id, PluginPage])),
  memory: LazyMemoryPage, skills: LazySkills, computers: LazyComputersToolsPage, cleanup: LazyCleanup, about: LazyAbout,
};

function reveal(body: HTMLElement, id: string) {
  const item = document.getElementById(id);
  if (!item || !body.contains(item)) return;
  let opened = false;
  for (let el: HTMLElement | null = item; el && el !== body; el = el.parentElement) {
    if (el instanceof HTMLDetailsElement) { el.open = true; opened = true; }
    else if (el.classList.contains("sf-fold") && el.getAttribute("data-open") !== "true") {
      el.dispatchEvent(new CustomEvent("sf-open"));
      opened = true;
    }
  }
  const focusNow = () => {
    item.tabIndex = -1;
    item.focus({ preventScroll: true });
    item.scrollIntoView({ block: "nearest", inline: "nearest" });
    if (!still()) {
      item.animate([{ background: "var(--press)" }, { background: "transparent" }], { duration: 750, easing: "ease-out" });
    }
  };
  if (opened) requestAnimationFrame(focusNow);
  else focusNow();
}

/** The window. A server's own page is the same one with its own pages: `views` draws them, `root` names it, `end` is what
 *  the bar ends in and `find` its search. */
export function Settings({ views = VIEWS, root = "Settings", end, find = searchSettings }: {
  views?: Views; root?: string; end?: ComponentChildren; find?: (query: string, web?: boolean) => Hit[];
}) {
  const NAV = theNav(), PAGES = thePages();
  const s = useStore("settings"), status = useStore("status"), waiting = skillsWaiting.use();
  const { open, n } = s;
  const body = useRef<HTMLDivElement>(null), nav = useRef<HTMLDivElement>(null), navPill = useRef<HTMLSpanElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState(""), [index, setIndex] = useState(0);
  const searching = !!query.trim();
  const here = PAGES.find(p => p.id === resolvePage(s.page)) || PAGES[0];
  const installed = installs.use();
  const plugin = catalog.find(p => p.id === here.id);
  const navId = plugin && !installed[plugin.id] ? "plugins" : here.id;
  const results = find(query, !!status.web_mode);
  const selected = results[index];
  const go = (id: string, target?: string) => {
    setQuery(""); setIndex(0);
    showPage(id, target);
  };
  useNavSlide(nav, navPill, "button.on", searching ? "hit-" + index : navId, { open, freshKey: query + Object.keys(installed).join() });
  useEffect(() => {
    if (!open) { setQuery(""); setIndex(0); return; }
    host.panelOpened(document.documentElement.classList.contains("compact-nav") ? document.getElementById("nav-toggle") : nav.current?.querySelector("button.on"));
  }, [open, n]);
  useLayoutEffect(() => {
    if (!open || !body.current) return;
    body.current.scrollTop = 0;
    const active = nav.current?.querySelector<HTMLElement>("button.on");
    active?.scrollIntoView({ block: "nearest", inline: "nearest" });
    if (s.target) {
      const frame = requestAnimationFrame(() => { if (body.current) reveal(body.current, s.target!); });
      return () => cancelAnimationFrame(frame);
    }
  }, [s]);
  useEffect(() => {
    nav.current?.querySelector("button.on")?.scrollIntoView({ block: "nearest" });
  }, [query, index]);
  useEffect(() => {
    if (!open) return;
    let frame = 0;
    const toSearch = (e: KeyboardEvent) => {
      if (e.defaultPrevented || match(e)?.cmd !== "find") return;
      if (document.querySelector(".pal[aria-modal=true], .dlg-wrap:not([hidden])")) return;
      e.preventDefault();
      if (document.documentElement.classList.contains("compact-nav") && !document.body.classList.contains("nav-open")) {
        document.getElementById("nav-toggle")?.click();
        frame = requestAnimationFrame(() => search.current?.select());
      } else search.current?.select();
    };
    const off = listen(window, "keydown", toSearch, true);
    return () => { off(); cancelAnimationFrame(frame); };
  }, [open]);
  if (!open) return null;

  const navKey = navListKey(nav, "[data-s]");
  const Page = views[here.id] || General;
  const keys = (e: KeyboardEvent) => {
    if (e.isComposing || e.defaultPrevented) return;
    if (e.key === "Escape" && query) { halt(e); setQuery(""); search.current?.focus(); }
  };
  const searchKey = (e: KeyboardEvent) => {
    if (e.isComposing || e.altKey || e.metaKey || e.ctrlKey || !results.length) return;
    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault(); setIndex((index + (e.key === "ArrowUp" ? -1 : 1) + results.length) % results.length);
    } else if (e.key === "Enter" && selected) {
      e.preventDefault(); document.getElementById("sf-match-" + index)?.click();
    }
  };
  return <>
    <nav class="st-nav sf-nav" aria-label={root + " sections"} onKeyDown={keys}>
      <div class="side-head" data-drag><SideHead arrows={!onConsole} /></div>
      <div class="sb-morph sf-search">
        <SearchBar id="settings-search" inputRef={search} label="Search settings" value={query}
          onValue={value => { setQuery(value); setIndex(0); }} onKeyDown={searchKey} />
      </div>
      <div class="st-nav-in">
        <div class="st-groups" id="su-nav" ref={nav} onKeyDown={navKey}>
          <span class="slide-hi" ref={navPill} aria-hidden="true" />
          {searching ? <div class="st-group sf-results">
            <h3 aria-live="polite" aria-atomic="true">
              {results.length ? "Results (" + results.length + ")" : "No matching settings"}
              {selected && <span class="sf-announce"> · {index + 1} of {results.length} · {selected.title} · {PAGES.find(p => p.id === selected.page)?.name}</span>}
            </h3>
            <ul class="st-menu" aria-label="Search results">
              {results.map((r, i) => <li key={r.target}>
                <button type="button" id={"sf-match-" + i} class={"sf-jump" + (index === i ? " on" : "")}
                  data-s={r.page} aria-current={index === i ? "true" : undefined} onFocus={() => setIndex(i)} onClick={() => go(r.page, r.target)}>
                  <span>{r.title}<small>{PAGES.find(p => p.id === r.page)?.name}</small></span>{Chevron}
                </button>
              </li>)}
            </ul>
          </div> : NAV.map(g => <div key={g.title} class="st-group">
            <h3>{g.title}</h3>
            <ul class="st-menu" aria-label={g.title}>
              {g.pages.filter(p => !catalog.some(item => item.id === p.id) || installed[p.id]).map(p => <li key={p.id}>
                <button data-s={p.id} class={navId === p.id ? "on" : ""} aria-current={navId === p.id ? "page" : undefined} onClick={() => go(p.id)}>
                  {p.icon}<span>{p.name}</span>
                  {p.id === "skills" && !!waiting && <span class="su-n" id="sk-nav-n" title="Decisions waiting">{waiting}</span>}
                </button>
              </li>)}
            </ul>
          </div>)}
        </div>
      </div>
      <Grip />
    </nav>
    <div class="st-main sf-panel" onKeyDown={keys}>
      <header class="st-head" data-drag>
        <nav aria-label={root + " breadcrumb"}>
          <ol class="st-crumb">
            <li class={plugin ? "pl-root" : ""}>{root}</li>
            {(plugin || here.id === "plugins") && <>
              <li aria-hidden="true" class="st-sep pl-root">{Chevron}</li>
              <li>{plugin ? <button type="button" class="pl-back" data-back-plugins="" onClick={() => go("plugins")}>Plugins</button> : "Plugins"}</li>
            </>}
            <li aria-hidden="true" class="st-sep">{Chevron}</li>
            <li id="st-here" aria-current="page">{here.name}</li>
          </ol>
        </nav>
        <span class="grow" />
        {end === undefined ? <button class="icon sf-close" aria-label="Close settings" onClick={closeSetup}>{X}</button> : end}
      </header>
      <div class="su-body sf-main" data-settings-page-scroll="" ref={body}>
        <section key={here.id} data-s={here.id} data-name={here.name} class="on">
          <div class="st-page">
            {(plugin || ["plugins","workspaces"].includes(here.id)) && <PluginNotice/>}
            <Page onReady={s.target ? () => { if (body.current && s.target) reveal(body.current, s.target); } : undefined} />
          </div>
        </section>
      </div>
    </div>
  </>;
}
