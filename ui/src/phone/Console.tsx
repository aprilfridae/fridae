/* The bar at the foot of a phone: one box of glass with what can be done in the place in front (search the chats, pick a
   map or an AI) over the dock and the round button for a new chat. What it opens grows up out of it. When a chat comes
   up the message box takes its place: the same box, with its round button where this one's was (Phone.tsx). */
import type { ComponentChildren } from "preact";
import { useEffect, useRef } from "preact/hooks";
import { cell, useStore } from "../store";
import { H } from "../chat/host";
import { UsageTabs } from "../usage/UsageTabs";
import { ovMode, setMode, type Mode } from "../overview/mode";
import { ProjectBar, pressNewChat, useScope } from "../sidebar/ProjectBar";
import { closeMenu, menu } from "../sidebar/ProjectMenu";
import { closeSidebarTray, sidebarTray } from "../sidebar/scope";
import { SearchBar } from "../sidebar/SearchBar";
import { ChatIcon, PromosIcon, SetupIcon, Update, UsageIcon, useShorts } from "../sidebar/Foot";
import { SlideTabs } from "../ui/SlideTabs";
import { later } from "../ui/later";
import { KnowledgeIcon, solid } from "../ui/icons";
import { shortsOf } from "./link";
import { goTab, tab, useBack, type Tab } from "./nav";

const ShortsTabs = later(() => import("../promos/ShortsTabs").then((m) => m.ShortsTabs));
const PLACES: [Tab, string, ComponentChildren][] = [["chats", "Chats", ChatIcon], ["shorts", "Shorts", PromosIcon], ["map", "3D Map", KnowledgeIcon], ["stats", "Stats", UsageIcon], ["settings", "Settings", SetupIcon]];
/* the first map is of the chats too, but "Chats" is what the dock right under it says */
const MAPS: { id: Mode; label: string }[] = [{ id: "chats", label: "Projects" }, { id: "knowledge", label: "Knowledge" }, { id: "about", label: "What fridae knows" }];
const COMPOSE = solid(18, 24, <><path d="M12.6 4H7a4 4 0 0 0-4 4v9a4 4 0 0 0 4 4h9a4 4 0 0 0 4-4v-5.6a1.1 1.1 0 0 0-2.2 0V17A1.8 1.8 0 0 1 16 18.8H7A1.8 1.8 0 0 1 5.2 17V8A1.8 1.8 0 0 1 7 6.2h5.6a1.1 1.1 0 0 0 0-2.2Z" /><path d="M17.3 2.9a2.7 2.7 0 0 1 3.8 3.8l-8 8c-.3.3-.6.5-1 .6l-2.6.6a.9.9 0 0 1-1.1-1.1l.6-2.6c.1-.4.3-.7.6-1Z" /></>);

/** What is looked for in Settings: typed here, shown by the tab (Phone.tsx). */
export const settingsFind = cell("");

function Tools({ here }: { here: Tab }) {
  const mode = ovMode.use(), find = settingsFind.use();
  if (here === "map") return <SlideTabs<Mode> label="Which map" items={MAPS} value={mode} onChange={setMode} />;
  if (here === "stats") return <UsageTabs />;
  if (here === "shorts") return <ShortsTabs />;
  return <SearchBar id="settings-search" label="Search settings" placeholder="Search settings" value={find} onValue={(v) => settingsFind.set(v)}
    onKeyDown={(e) => { if (e.key === "Enter") document.getElementById("sf-match-0")?.click(); }} />;
}

export function Console({ off }: { off: boolean }) {
  const here = tab.use(), seg = useRef<HTMLElement>(null), { groups, group } = useScope(), shorts = useShorts(group?.primary.path);
  const tray = sidebarTray.use(), about = menu.use().on, open = tray !== "closed" || about;
  const asks = useStore((s) => s.chats.some((c) => c.asking)), miss = useStore((s) => !!s.notConnected?.length && !s.status.first_run);
  const shut = () => { closeMenu(false); closeSidebarTray(); };
  useBack(open, shut);
  useEffect(() => { H.slideMark?.(seg.current); }, [here, shorts]);
  return <>
    <div class="ph-shade" aria-hidden="true" />
    <div class={"sb-dim ph-dim" + (open ? " on" : "")} aria-hidden="true" onMouseDown={shut} />
    <div class="ph-foot" inert={off}>
      <Update />
      <div id="sb-morph" class={"sb-morph ph-bar" + (open ? " open" : "")}>
        <ProjectBar up={(search) => <div class="ph-tools" key={here}>{here === "chats" ? search : <Tools here={here} />}</div>} />
        <div class="ph-dock">
          <nav class="seg foot-seg" ref={seg} aria-label="Where you are">
            {PLACES.map(([id, name, icon]) => {
              const show = id !== "shorts" || shorts || here === "shorts";
              return (
                <button type="button" key={id} class={(here === id ? "on" : "") + (show ? "" : " gone")} aria-current={here === id ? "page" : undefined}
                  aria-hidden={show ? undefined : "true"} tabIndex={show ? undefined : -1} onClick={() => { shut(); if (id === "shorts" && group) shortsOf(group.primary.path); goTab(id); }}>
                  {icon}<span>{name}</span>
                  {id === "chats" && asks && here !== id && <span class="s-ask" role="img" aria-label="A chat waits for your answer" />}
                  {id === "settings" && miss && <span class="dot miss" role="img" aria-label="Something is not connected" />}
                </button>
              );
            })}
          </nav>
          <button type="button" class="send ph-new" aria-label={group ? "New chat in " + group.name : "New chat"} aria-expanded={tray === "newchat"} onClick={() => pressNewChat(groups, group)}>
            <span class="stars" aria-hidden="true" />{COMPOSE}
          </button>
        </div>
      </div>
    </div>
  </>;
}
