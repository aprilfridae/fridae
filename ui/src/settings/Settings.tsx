/* Settings: the 7 consolidated pages in the sidebar, with collapsible Advanced sections. */
import { useEffect, useRef, useState } from "preact/hooks";
import { useStore } from "../store";
import { host } from "../host";
import { Chevron } from "../ui/icons";
import { navListKey, useNavSlide } from "../ui/slide";
import { NAV, PAGES } from "./nav";
import { resolvePage, showPage, whenPageChanges } from "./state";
import { changed, skillsWaiting } from "./skills-data";
import { General } from "./General";
import { Appearance } from "./Appearance";
import { Remote } from "./Remote";
import { Connections } from "./Connections";
import { Tools } from "./Tools";
import { Experts, Images, Permissions } from "./Experts";
import { Skills } from "./Skills";
import { AboutYou } from "./AboutYou";
import { Learning } from "./Learning";
import { SkillsCleanup } from "./SkillsCleanup";
import { History } from "./History";
import { Rag } from "./Rag";
import { Chats } from "./Chats";
import { About, Guide, appVersion } from "./About";
import { MemoryPanel } from "../routines/MemoryPanel";
import { useHeadlessServers } from "../agents/servers";
import { SideHead } from "../sidebar/SideHead";
import { Grip } from "../sidebar/Grip";

const Adv = ({ id, title, children }: { id?: string; title: string; children: any }) => {
  const [seen, setSeen] = useState(false);
  return (
    <details class="st-adv" id={id} onToggle={(e) => { if ((e.currentTarget as HTMLDetailsElement).open && !seen) setSeen(true); }}>
      <summary>{title}</summary>
      {seen && <div class="st-adv-body">{children}</div>}
    </details>
  );
};

const AIsPage = () => <><Connections /><Adv title="Advanced (experts, permissions & image generation)"><Experts /><Permissions /><Images /></Adv></>;
const ComputersToolsPage = () => <><Remote /><Tools /></>;
const AboutPage = () => <><About /><Adv title="Quick guide & prompt examples"><Guide /></Adv></>;

function MemoryPage() {
  changed.use();
  const { primary } = useHeadlessServers(), machine = primary ? primary.id : "";
  return (
    <>
      <section class="st-sec"><div class="st-sec-head"><h2>Memories</h2></div><MemoryPanel machine={machine} serverName={primary?.name || ""} /></section>
      <AboutYou machine={machine} />
      <Adv id="st-adv-memory" title="Advanced (learning, saved chats, cleanup & indexing)"><Learning /><SkillsCleanup /><History /><Rag /><Chats /></Adv>
    </>
  );
}

const VIEWS: Record<string, () => any> = {
  general: General, appearance: Appearance, ais: AIsPage,
  memory: MemoryPage, skills: Skills, computers: ComputersToolsPage, about: AboutPage,
};

export function Settings() {
  const { open, page, n } = useStore((s) => s.settings), status = useStore((s) => s.status), waiting = skillsWaiting.use();
  const body = useRef<HTMLDivElement>(null), nav = useRef<HTMLDivElement>(null), navPill = useRef<HTMLSpanElement>(null);
  const here = PAGES.find((p) => p.id === resolvePage(page)) || PAGES[0];

  useNavSlide(nav, navPill, "button.on", here.id, { open });
  useEffect(() => whenPageChanges(() => { if (body.current) body.current.scrollTop = 0; }), []);
  useEffect(() => { if (open && n) host.panelOpened(nav.current?.querySelector("button.on")); }, [open, n]);
  if (!open) return null;

  const navKey = navListKey(nav, "[data-s]");
  const version = "version" in status || "ai" in status ? "Version " + appVersion(status) : "";
  const Page = VIEWS[here.id] || General;

  return (
    <>
      <nav class="st-nav" aria-label="Settings sections">
        <div class="side-head" data-drag><SideHead /></div>
        <div class="st-nav-in">
          <div class="st-groups" id="su-nav" ref={nav} onKeyDown={navKey}>
            <span class="slide-hi" ref={navPill} aria-hidden="true" />
            {NAV.map((g, gi) => (
              <div class="st-group"><h3 id={"st-g" + gi}>{g.title}</h3><ul class="st-menu" role="group" aria-labelledby={"st-g" + gi}>
                {g.pages.map((p) => (
                  <li><button data-s={p.id} class={here.id === p.id ? "on" : ""} aria-current={here.id === p.id ? "page" : undefined} onClick={() => showPage(p.id)}>{p.icon}<span>{p.name}</span>
                    {p.id === "skills" && <span class="su-n" id="sk-nav-n" hidden={!waiting} title={waiting ? `${waiting} ${waiting === 1 ? "decision waits" : "decisions wait"}` : undefined}>{waiting || ""}</span>}</button></li>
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
          <section key={here.id} data-s={here.id} data-name={here.name} class="on">
            <div class="st-page"><header class="st-title"><h1>{here.name}</h1>{here.lede && <p>{here.lede}</p>}</header><Page /></div>
          </section>
        </div>
      </div>
    </>
  );
}
