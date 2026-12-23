/* The last tab: Settings' own pages as a list to go into. */
import { useState } from "preact/hooks";
import { api } from "../api";
import { useStore } from "../store";
import { catalog, installs } from "../settings/catalog";
import { NAV, PAGES } from "../settings/nav";
import { searchSettings } from "../settings/search";
import { showPage } from "../settings/state";
import { skillsWaiting } from "../settings/skills-data";
import { valOf } from "../util";
import { phoneSettings } from "./link";
import { Line, Lines } from "./Sheet";
import { RefreshIcon, SearchIcon } from "./icons";

/** Says an update is ready, where it is seen; nothing otherwise. */
export function UpdateLine() {
  const u = useStore((s) => s.status?.update || null) || {}, busy = useStore((s) => s.chats.some((c) => c.busy));
  const [sure, setSure] = useState(false), [going, setGoing] = useState(false);
  if (u.status !== "ready") return null;
  return <div class="ph-update"><Line icon={RefreshIcon} name={going ? "Restarting…" : sure ? "Chats are working. Restart anyway?" : "Restart to update"} hint={going || sure ? undefined : "Version " + u.latest + " is ready."} off={going}
    onClick={() => { if (busy && !sure) { setSure(true); setTimeout(() => setSure(false), 4000); return; } setGoing(true); void api("/api/update", { action: "install" }); }} /></div>;
}

export function SettingsTab() {
  const [q, setQ] = useState(""), status = useStore("status"), installed = installs.use(), waiting = skillsWaiting.use(), off = useStore("notConnected");
  const found = q.trim() ? searchSettings(q, !!status.web_mode) : null;
  return <>
    <header class="ph-head"><h1>Settings</h1></header>
    <div class="ph-scroll">
      <label class="ph-find">{SearchIcon}<input type="search" value={q} placeholder="Search settings" aria-label="Search settings" enterkeyhint="search" autocomplete="off" onInput={(e) => setQ(valOf(e))} /></label>
      <UpdateLine />
      {found ? found.length ? <Lines>{found.map((r) => <Line key={r.target + r.title} name={r.title} hint={PAGES.find((p) => p.id === r.page)?.name} more onClick={() => { phoneSettings(r.page); showPage(r.page, r.target); }} />)}</Lines>
          : <p class="ph-quiet">No settings match “{q}”.</p>
        : NAV.map((g) => <Lines key={g.title} title={g.title}>
          {g.pages.filter((p) => !catalog.some((c) => c.id === p.id) || installed[p.id]).map((p) => (
            <Line key={p.id} icon={p.icon} name={p.name} more onClick={() => phoneSettings(p.id)}
              value={p.id === "skills" && waiting ? <span class="ph-n">{waiting}</span> : p.id === "ais" && off?.length ? <span class="ph-warn">{off[0]} is off</span> : undefined} />
          ))}
        </Lines>)}
    </div>
  </>;
}
