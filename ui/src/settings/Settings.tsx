/* Settings: the sidebar turns into the list of pages, with a way back at its top, and the page takes the chat's place,
   its name at the top. Three levels on every page: the page (its title, and a line on what it is for), its sections
   (small grey capitals over their cards, `Group`) and their rows. (Command+K still finds a setting.) */
import { useEffect, useRef } from "preact/hooks";
import { useStore } from "../store";
import { host } from "../host";
import { Chevron } from "../ui/icons";
import { NAV, PAGES } from "./nav";
import { showPage, whenPageChanges } from "./state";
import { skillsWaiting } from "./skills-data";
import { General } from "./General";
import { Appearance } from "./Appearance";
import { Remote } from "./Remote";
import { Connections } from "./Connections";
import { Tools } from "./Tools";
import { Experts } from "./Experts";
import { Permissions } from "./Permissions";
import { Images } from "./Images";
import { Skills } from "./Skills";
import { Knowledge } from "./Knowledge";
import { Chats } from "./Chats";
import { Guide } from "./Guide";
import { About } from "./About";
import { Brand } from "../ui/Brand";

export function Settings() {
  const { page, n } = useStore((s) => s.settings), status = useStore((s) => s.status);
  const waiting = skillsWaiting.use();
  const body = useRef<HTMLDivElement>(null), nav = useRef<HTMLDivElement>(null);
  const here = PAGES.find((p) => p.id === page) || PAGES[0];

  useEffect(() => whenPageChanges(() => { if (body.current) body.current.scrollTop = 0; }), []);
  /* opened: the keyboard is on the page's button in the list */
  useEffect(() => { if (n) host.panelOpened(nav.current && nav.current.querySelector("button.on")); }, [n]);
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
    return <section data-s={id} data-name={name} class={page === id ? "on" : ""}><div class="st-page">
      <header class="st-title"><h1>{name}</h1>{lede && <p>{lede}</p>}</header><Page /></div></section>;
  };

  return (
    <>
      <nav class="st-nav" aria-label="Settings sections">
        <div class="side-head" data-drag><Brand /></div>
        <div class="st-nav-in">
          <div class="st-groups" id="su-nav" ref={nav} onKeyDown={navKey}>
            {NAV.map((g, gi) => (
              <div class="st-group"><h3 id={"st-g" + gi}>{g.title}</h3><ul class="st-menu" role="group" aria-labelledby={"st-g" + gi}>
                {g.pages.map((p) => (
                  <li><button data-s={p.id} class={page === p.id ? "on" : ""} aria-current={page === p.id ? "page" : undefined} onClick={() => showPage(p.id)}>{p.icon}<span>{p.name}</span>
                    {p.id === "skills" && <span class="su-n" id="sk-nav-n" hidden={!waiting} title={waiting ? waiting + (waiting === 1 ? " decision waits" : " decisions wait") : undefined}>{waiting || ""}</span>}</button></li>
                ))}
              </ul></div>
            ))}
          </div>
        </div>
        <div class="st-nav-foot"><span class="ver" id="su-ver">{version}</span></div>
      </nav>
      <div class="st-main">
        <header class="st-head" data-drag>
          <nav aria-label="Settings breadcrumb"><ol class="st-crumb"><li>Settings</li><li aria-hidden="true" class="st-sep">{Chevron}</li><li id="st-here" aria-current="page">{here.name}</li></ol></nav>
        </header>
        <div class="su-body" data-settings-page-scroll="" ref={body}>
          {sec("general", "General", General)}
          {sec("appearance", "Appearance", Appearance)}
          {sec("chats", "Chats", Chats)}
          {sec("connections", "Connections", Connections)}
          {sec("experts", "Experts", Experts)}
          {sec("permissions", "Permissions", Permissions)}
          {sec("images", "Images", Images)}
          {sec("remote", "Other computers", Remote)}
          {sec("tools", "Tools", Tools)}
          {sec("skills", "Skills", Skills)}
          {sec("knowledge", "Knowledge", Knowledge)}
          {sec("guide", "Guide", Guide)}
          {sec("about", "About", About)}
        </div>
      </div>
    </>
  );
}
