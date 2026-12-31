/* The Bots' part of a project's panel: open them, delete them, make another. Who a Bot runs on is picked when it is made. */
import { useEffect, useState } from "preact/hooks";
import { host } from "../host";
import { machineOf, nameOf } from "../remote/route";
import { askDeleteChat } from "../sidebar/DeleteChat";
import { BotFaceOf, ProjectFace } from "./ProjectBotFace";
import { bots, canBots } from "../settings/bots";
import { newBot } from "./NewBot";
import { leadFor, makeBot, placeFor } from "./place";
import { stroke } from "../ui/icons";
import { closeProject } from "../project/strip";
import { askManager, botOf, byBot, loadManagers, managers, managersOf, managersReady, projectName } from "./model";
import "./manager.css";

const Plus = stroke(12, 12, 1.5, "M6 2.5v7M2.5 6h7");

/** `key`: of a project's Bot; the project's path for its first one, which is made when there is none. */
export async function openManager(key: string) {
  const had = botOf(managers.get(), key) || leadFor(key);
  if (had?.chat) { host.openChatById(had.chat); return; }
  if (placeFor(key).copy) host.sayTop("The project's files are being copied to your server, where its Bot will live. It opens when they are there.");
  const r = await makeBot(key, { action: "on" });
  if (r.chat) host.openChatById(r.chat); else host.sayTop(r.error || "The lead could not be added.");
}

export function ProjectManager({ project }: { project: string }) {
  const all = managers.use(), ready = managersReady.use()[machineOf(project)], m = botOf(all, project) || leadFor(project), far = m?.project !== project && !!m, lists = bots.use();
  const [busy, setBusy] = useState(false), [error, setError] = useState(""), [said, setSaid] = useState("");
  useEffect(() => { void loadManagers(machineOf(project)); setError(""); }, [project]);
  const place = placeFor(project);
  if ((ready === false && !m && !place.on) || (!m && !canBots(lists) && !ready)) return null;
  const add = async () => {
    setBusy(true); setError("");
    const r = await makeBot(project, { action: "on" }, setSaid);
    setBusy(false); setSaid("");
    if (!r.ok) setError(r.error || "That did not work.");
  };
  const change = async (body: Record<string, unknown>) => {
    setBusy(true); setError("");
    const r = await askManager(m?.key || project, body);
    setBusy(false);
    if (!r.ok) setError(r.error || "That did not work.");
    return r;
  };
  const bot = m ? byBot(m) : true, name = m?.bot?.name || projectName(project) + " Bot", making = m?.bot?.state === "making";
  const lives = m && lists ? lists.services.find((s) => s.id === m.by)?.name || "" : "", more = managersOf(all, project).filter((x) => x.id);
  const about = making ? `It is being made${lives ? " on " + lives : ""}.`
    : m && m.bot?.state === "failed" ? m.bot.error || "It could not be made. Write to it to try again."
    : far ? `This project's lead, for all your computers. It lives on ${nameOf(machineOf(m!.project))}.`
    : `${m ? "This project's lead" : "A lead is a Bot that runs this project for you" + (place.on ? `, on ${place.on.name}` : "")}. You tell it what you need; it runs the chats and routines here${lives && !m?.there ? `, and ${lives} does what needs a browser or your accounts` : ""}.`;
  return (
    <div class="ps-settings"><div class="pmg-block" id="pd-manager-part">
      <div class="ps-line">
        {bot && (m ? <BotFaceOf m={m} size={40} /> : <ProjectFace project={project} size={40} mood="asleep" />)}
        <div class="pmg-say"><span>{bot ? name : "Project manager"}</span><small role="status" class={m?.bot?.state === "failed" ? "bad" : ""}>{about}</small></div>
        {m ? <>
          <button type="button" class="pd-btn sm" id="pd-manager-open" onClick={() => { closeProject(); void openManager(project); }}>Open</button>
          <button type="button" class="pd-btn sm" onClick={() => askDeleteChat(m.chat)}>Delete…</button>
        </> : <button type="button" class="pd-btn sm" id="pd-manager" disabled={busy || (ready === undefined && !place.on)} onClick={() => void add()}>{busy ? said || "Adding…" : "Add a lead"}</button>}
      </div>
      {more.map((x) => <div class="ps-line pmg-more" key={x.key}>
        <BotFaceOf m={x} size={28} />
        <span class="pmg-say"><span>{x.name || "Bot"}</span>{x.role && <small>{x.role}</small>}</span>
        <button type="button" class="pd-btn sm" onClick={() => { closeProject(); void openManager(x.key); }}>Open</button>
        <button type="button" class="pd-btn sm" disabled={busy} title="It leaves the project. Its chat stays in your history, and it stays where it lives until you delete it there." onClick={() => void askManager(x.key, { action: "remove" })}>Remove</button>
      </div>)}
      <div class="ps-line pmg-plus"><button type="button" class="pd-btn sm" id="pd-manager-more" onClick={() => newBot(m?.project || project)}>{Plus}<span>{m ? "Add a Bot to its crew" : "Another Bot"}</span></button></div>
      {error && <p class="pmg-said bad" role="alert">{error}</p>}
    </div></div>
  );
}
