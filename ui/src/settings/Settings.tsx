import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { useStore } from "../store";
import { host } from "../host";
import { Chevron, X } from "../ui/icons";
import { navListKey, useNavSlide } from "../ui/slide";
import { match } from "../palette/keys";
import { closeSetup } from "../windows";
import { SearchBar } from "../sidebar/SearchBar";
import { SideHead } from "../sidebar/SideHead";
import { Grip } from "../sidebar/Grip";
import { NAV, PAGES } from "./nav";
import { resolvePage, showPage } from "./state";
import { searchSettings } from "./search";
import { changed, skillsWaiting } from "./skills-data";
import { Group } from "../ui/Group";
import { Fold } from "./Fold";
import { General } from "./General";
import { Appearance } from "./Appearance";
import { Remote } from "./Remote";
import { Connections } from "./Connections";
import { Tools } from "./Tools";
import { Skills } from "./Skills";
import { AboutYou } from "./AboutYou";
import { Learning } from "./Learning";
import { SkillsCleanup } from "./SkillsCleanup";
import { History } from "./History";
import { Rag } from "./Rag";
import { Chats } from "./Chats";
import { About } from "./About";
import { MemoryPanel } from "../routines/MemoryPanel";
import { useHeadlessServers } from "../agents/servers";
import "./sheet.css";

import { IntegrationsTab } from "../agents/IntegrationsTab";
function ComputersToolsPage() {
  const { primary } = useHeadlessServers();
  return <><Remote /><Tools />{primary && <details><summary>Connections</summary>
    <IntegrationsTab machine={primary.id} agents={[]} /></details>}</>;
}

function MemoryPage() {
  changed.use();
  const { primary } = useHeadlessServers(), machine = primary ? primary.id : "";
  return <>
    <Group title="What your AIs remember">
      <Fold title="About you"><AboutYou machine={machine} /></Fold>
      <Fold id="st-memories" title="Memories and rules" hint={primary?.name}><MemoryPanel machine={machine} serverName={primary?.name || ""} /></Fold>
      <Fold title="Learning"><Learning /></Fold>
    </Group>
    <Group id="st-adv-memory" title="History and storage">
      <Fold title="Memory and skill changes"><History /></Fold>
      <Fold title="Saved chats and compaction"><Chats /></Fold>
      <Fold title="Search index"><Rag /></Fold>
      <Fold title="Skills cleanup" id="st-cleanup"><SkillsCleanup /></Fold>
    </Group>
  </>;
}

const VIEWS: Record<string, () => any> = {
  general: General, appearance: Appearance, ais: Connections,
  memory: MemoryPage, skills: Skills, computers: ComputersToolsPage, about: About,
};

function reveal(body: HTMLElement, id: string) {
  const item = document.getElementById(id);
  if (!item || !body.contains(item)) return;
  for (let el: HTMLElement | null = item; el && el !== body; el = el.parentElement) {
    if (el instanceof HTMLDetailsElement) el.open = true;
  }
  item.tabIndex = -1;
  item.focus({ preventScroll: true });
  item.scrollIntoView({ block: "nearest", inline: "nearest" });
  if (!matchMedia("(prefers-reduced-motion: reduce)").matches) {
    item.animate([{ background: "var(--press)" }, { background: "transparent" }], { duration: 750, easing: "ease-out" });
  }
}

export function Settings() {
  const s = useStore(s => s.settings), status = useStore(s => s.status), waiting = skillsWaiting.use();
  const { open, n } = s;
  const body = useRef<HTMLDivElement>(null), nav = useRef<HTMLDivElement>(null), navPill = useRef<HTMLSpanElement>(null);
  const search = useRef<HTMLInputElement>(null);
  const [query, setQuery] = useState(""), [index, setIndex] = useState(0);
  const searching = !!query.trim();
  const here = PAGES.find(p => p.id === resolvePage(s.page)) || PAGES[0];
  const results = searchSettings(query, !!status.web_mode, !!(status.web_mode || status.always_on_capable));
  const selected = results[index];
  const go = (id: string, target?: string) => {
    setQuery(""); setIndex(0);
    showPage(id, target);
  };
  useNavSlide(nav, navPill, "button.on", searching ? "hit-" + index : here.id, { open, freshKey: query });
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
    const find = (e: KeyboardEvent) => {
      if (e.defaultPrevented || match(e)?.cmd !== "find") return;
      if (document.querySelector(".pal[aria-modal=true], .dlg-wrap:not([hidden])")) return;
      e.preventDefault();
      if (document.documentElement.classList.contains("compact-nav") && !document.body.classList.contains("nav-open")) {
        document.getElementById("nav-toggle")?.click();
        frame = requestAnimationFrame(() => search.current?.select());
      } else search.current?.select();
    };
    window.addEventListener("keydown", find, true);
    return () => { window.removeEventListener("keydown", find, true); cancelAnimationFrame(frame); };
  }, [open]);
  if (!open) return null;

  const navKey = navListKey(nav, "[data-s]");
  const Page = VIEWS[here.id] || General;
  const keys = (e: KeyboardEvent) => {
    if (e.isComposing || e.defaultPrevented) return;
    if (e.key === "Escape" && query) { e.preventDefault(); e.stopPropagation(); setQuery(""); search.current?.focus(); }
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
    <nav class="st-nav sf-nav" aria-label="Settings sections" onKeyDown={keys}>
      <div class="side-head" data-drag><SideHead /></div>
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
              {g.pages.map(p => <li key={p.id}>
                <button data-s={p.id} class={here.id === p.id ? "on" : ""} aria-current={here.id === p.id ? "page" : undefined} onClick={() => go(p.id)}>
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
        <nav aria-label="Settings breadcrumb">
          <ol class="st-crumb">
            <li>Settings</li>
            <li aria-hidden="true" class="st-sep">{Chevron}</li>
            <li id="st-here" aria-current="page">{here.name}</li>
          </ol>
        </nav>
        <span class="grow" />
        <button class="icon sf-close" aria-label="Close settings" onClick={closeSetup}>{X}</button>
      </header>
      <div class="su-body sf-main" data-settings-page-scroll="" ref={body}>
        <section key={here.id} data-s={here.id} data-name={here.name} class="on">
          <div class="st-page">
            <Page />
          </div>
        </section>
      </div>
    </div>
  </>;
}
