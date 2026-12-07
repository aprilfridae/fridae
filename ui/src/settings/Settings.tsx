/* Settings: the 7 consolidated pages in the sidebar, with collapsible Advanced sections inside AIs, Memory, and About. */
import { useEffect, useRef } from "preact/hooks";
import { useStore } from "../store";
import { host } from "../host";
import { Chevron } from "../ui/icons";
import { useNavSlide } from "../ui/slide";
import { NAV, PAGES } from "./nav";
import { resolvePage, showPage, whenPageChanges } from "./state";
import { changed, skillsWaiting } from "./skills-data";
import { General } from "./General";
import { Appearance } from "./Appearance";
import { Remote } from "./Remote";
import { Connections } from "./Connections";
import { Tools } from "./Tools";
import { Experts } from "./Experts";
import { Permissions } from "./Permissions";
import { Images } from "./Images";
import { Skills } from "./Skills";
import { AboutYou } from "./AboutYou";
import { Learning } from "./Learning";
import { SkillsCleanup } from "./SkillsCleanup";
import { History } from "./History";
import { Rag } from "./Rag";
import { Chats } from "./Chats";
import { Guide } from "./Guide";
import { About } from "./About";
import { MemoryPanel } from "../routines/MemoryPanel";
import { useHeadlessServers } from "../agents/servers";
import { Brand } from "../ui/Brand";
import { Grip } from "../sidebar/Grip";

function AIsPage() {
  return (
    <>
      <Connections />
      <details class="st-adv">
        <summary>Advanced (experts, permissions &amp; image generation)</summary>
        <div class="st-adv-body">
          <Experts />
          <Permissions />
          <Images />
        </div>
      </details>
    </>
  );
}

function MemoryPage() {
  changed.use();
  const { primary } = useHeadlessServers();
  const machine = primary ? primary.id : "";
  return (
    <>
      <section class="st-sec">
        <div class="st-sec-head"><h2>Unified memory</h2></div>
        <MemoryPanel machine={machine} serverName={primary?.name || ""} />
      </section>
      <AboutYou machine={machine} />
      <details class="st-adv" id="st-adv-memory">
        <summary>Advanced (learning, saved chats, cleanup &amp; indexing)</summary>
        <div class="st-adv-body">
          <Learning />
          <SkillsCleanup />
          <History />
          <Rag />
          <Chats />
        </div>
      </details>
    </>
  );
}

function ComputersToolsPage() {
  return <><Remote /><Tools /></>;
}

function AboutPage() {
  return (
    <>
      <About />
      <details class="st-adv">
        <summary>Quick guide &amp; prompt examples</summary>
        <div class="st-adv-body">
          <Guide />
        </div>
      </details>
    </>
  );
}

export function Settings() {
  const { open, page, n } = useStore((s) => s.settings), status = useStore((s) => s.status);
  const waiting = skillsWaiting.use();
  const body = useRef<HTMLDivElement>(null), nav = useRef<HTMLDivElement>(null), navPill = useRef<HTMLSpanElement>(null);
  const currentId = resolvePage(page);
  const here = PAGES.find((p) => p.id === currentId) || PAGES[0];

  useNavSlide(nav, navPill, "button.on", here.id, { open });
  useEffect(() => whenPageChanges(() => { if (body.current) body.current.scrollTop = 0; }), []);
  /* opened: the keyboard is on the page's button in the list */
  useEffect(() => { if (open && n) host.panelOpened(nav.current && nav.current.querySelector("button.on")); }, [open, n]);
  if (!open) return null;
  /* the arrow keys walk the list of pages without opening them */
  const navKey = (e: KeyboardEvent) => {
    const t = e.target;
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || !(t instanceof HTMLElement) || !t.matches("[data-s]")) return;
    const all = [...nav.current!.querySelectorAll<HTMLElement>("[data-s]")], i = all.indexOf(t);
    const next = e.key === "ArrowDown" ? Math.min(i + 1, all.length - 1) : e.key === "ArrowUp" ? Math.max(i - 1, 0) : e.key === "Home" ? 0 : e.key === "End" ? all.length - 1 : -1;
    if (next < 0) return;
    e.preventDefault(); all[next].scrollIntoView({ block: "nearest" }); all[next].focus({ preventScroll: true });
  };
  const version = "version" in status || "ai" in status ? "Version " + (status.version || "") : "";
  const sec = (id: string, name: string, Page: () => any) => {
    const lede = PAGES.find((p) => p.id === id)?.lede;
    return <section key={id} data-s={id} data-name={name} class="on"><div class="st-page">
      <header class="st-title"><h1>{name}</h1>{lede && <p>{lede}</p>}</header><Page /></div></section>;
  };

  return (
    <>
      <nav class="st-nav" aria-label="Settings sections">
        <div class="side-head" data-drag><Brand /></div>
        <div class="st-nav-in">
          <div class="st-groups" id="su-nav" ref={nav} onKeyDown={navKey}>
            <span class="slide-hi" ref={navPill} aria-hidden="true" />
            {NAV.map((g, gi) => (
              <div class="st-group"><h3 id={"st-g" + gi}>{g.title}</h3><ul class="st-menu" role="group" aria-labelledby={"st-g" + gi}>
                {g.pages.map((p) => (
                  <li><button data-s={p.id} class={here.id === p.id ? "on" : ""} aria-current={here.id === p.id ? "page" : undefined} onClick={() => showPage(p.id)}>{p.icon}<span>{p.name}</span>
                    {p.id === "skills" && <span class="su-n" id="sk-nav-n" hidden={!waiting} title={waiting ? waiting + (waiting === 1 ? " decision waits" : " decisions wait") : undefined}>{waiting || ""}</span>}</button></li>
                ))}
              </ul></div>
            ))}
          </div>
        </div>
        <div class="st-nav-foot"><span class="ver" id="su-ver">{version}</span></div>
        <Grip />
      </nav>
      <div class="st-main">
        <header class="st-head" data-drag>
          <nav aria-label="Settings breadcrumb"><ol class="st-crumb"><li>Settings</li><li aria-hidden="true" class="st-sep">{Chevron}</li><li id="st-here" aria-current="page">{here.name}</li></ol></nav>
        </header>
        <div class="su-body" data-settings-page-scroll="" ref={body}>
          {sec(here.id, here.name, ({
            general: General, appearance: Appearance, ais: AIsPage,
            memory: MemoryPage, skills: Skills, computers: ComputersToolsPage, about: AboutPage,
          } as Record<string, () => any>)[here.id] || General)}
        </div>
      </div>
    </>
  );
}
