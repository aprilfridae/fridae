/* The master's panel: one screen for every project's lead. A screen shows the lead's computer while that is on, and else its
   face; its crew stands in the corner. */
import { host } from "../host";
import { countJobs, lineOf, managers, projectName, type Manager } from "../manager/model";
import { BotFaceOf } from "../manager/ProjectBotFace";
import { nameOf } from "../remote/route";
import { useStore } from "../store";
import { Stars } from "../chat/Twinkle";
import { master, orderOf, teams } from "./page";
import { room, useScreens, type Seen } from "./screens";

/** What a Bot is at, in one line, and whether it needs the user. */
function useLine(m: Manager): { words: string; needs: boolean; busy: boolean } {
  const chats = useStore("chats"), x = master.use(), chat = chats.find((c) => c.id === m.chat), n = countJobs(m, chats), order = orderOf(x, m.chat);
  const needs = !!chat?.asking || n.needs > 0 || order?.state === "needs", busy = !!chat?.busy || n.working > 0;
  return { needs, busy, words: needs ? (order?.state === "needs" && order.note ? "Needs you: " + order.note : "Needs you") : order?.state === "working" ? order.title : (chat?.busy && chat.doing) || lineOf(m, n) || (busy ? "Working" : m.role || "Free") };
}

function Tile({ m, crew, seen }: { m: Manager; crew: Manager[]; seen?: Seen }) {
  const line = useLine(m), name = m.name || projectName(m.project) + " Bot", live = !!seen?.on && !!seen.jpeg;
  return (
    <li>
      <button type="button" class={"wl-tile" + (line.needs ? " needs" : line.busy ? " busy" : "")} aria-label={`${name}: ${line.words}. Open its chat`} onClick={() => host.openChatById(m.chat)}>
        <span class={"wl-pic" + (live ? " live" : "")}>
          {live ? <img src={"data:image/jpeg;base64," + seen!.jpeg} alt="" draggable={false} /> : <BotFaceOf m={m} size={44} />}
          {(live || crew.length > 0) && <span class="wl-who">{live && <BotFaceOf m={m} size={22} />}{crew.slice(0, 4).map((c) => <span key={c.key} title={c.name}><BotFaceOf m={c} size={16} /></span>)}{crew.length > 4 && <small>+{crew.length - 4}</small>}</span>}
        </span>
        <span class="wl-t"><b>{name}</b>{line.busy && !line.needs && <Stars variant="mini" size={14} />}</span>
        <small class="wl-l" title={line.words}>{line.words}</small>
      </button>
    </li>
  );
}

/** Shown once the server is near its limit: then an idle one is turned off for the next that starts. */
function Room() {
  const r = room.use();
  return r.most > 0 && r.on >= r.most - 1 ? <p class="wl-none">{r.on} of the {r.most} computers this server has room for are on. When another one starts, the one idle longest turns off and keeps its sign-ins.</p> : null;
}

export function Wall() {
  const all = managers.use(), x = master.use(), parts = teams(all, x.m, projectName), screens = useScreens(Object.keys(all).join() + x.chat);
  if (!parts.length) return <p class="wl-none">No project has a lead yet. Add one from the list on the left, and its screen shows up here.</p>;
  return <>{parts.map((p) => (
    <section key={p.m} aria-label={parts.length > 1 ? nameOf(p.m) : "Project leads"}>
      {parts.length > 1 && <h3>{nameOf(p.m)}{p.m !== x.m && <small>The master Bot can't reach these</small>}</h3>}
      <ul class="wl">{p.teams.flatMap((t) => (t.lead ? [<Tile key={t.lead.key} m={t.lead} crew={t.crew} seen={screens[t.lead.chat]} />] : t.crew.map((c) => <Tile key={c.key} m={c} crew={[]} seen={screens[c.chat]} />)))}</ul>
    </section>
  ))}<Room /></>;
}

/** A lead's own crew, under its screen. */
export function Crew({ crew }: { crew: Manager[] }) {
  return <ul class="wl-crew">{crew.map((m) => <Mate key={m.key} m={m} />)}</ul>;
}
function Mate({ m }: { m: Manager }) {
  const line = useLine(m);
  return <li><button type="button" title={m.role} onClick={() => host.openChatById(m.chat)}><BotFaceOf m={m} size={24} /><b>{m.name || "Bot"}</b><small class={line.needs ? "needs" : ""}>{line.words}</small></button></li>;
}
