/* The part of a project's panel for its Bots or leads: open them, delete them, make another. Who a Bot runs on is picked when it is made. */
import { useEffect, useState } from "preact/hooks";
import { host } from "../host";
import { machineOf, nameOf } from "../remote/route";
import { askDeleteChat } from "../sidebar/DeleteChat";
import { BotFaceOf, ProjectFace } from "./ProjectBotFace";
import { bots, canBots } from "../settings/bots";
import { newBot } from "./NewBot";
import { kindFor, leadFor, makeBot } from "./place";
import { stroke } from "../ui/icons";
import { closeProject } from "../project/strip";
import { askManager, botOf, byBot, loadManagers, managers, managersOf, managersReady, projectName } from "./model";
import "./manager.css";

const Plus = stroke(12, 12, 1.5, "M6 2.5v7M2.5 6h7");

/** `key`: of a project's Bot; the project's path for its first one, which is made when there is none. */
export async function openManager(key: string) {
  const had = botOf(managers.get(), key) || leadFor(key), r = had ? null : await makeBot(key, { action: "on" });
  const chat = had?.chat || r?.chat;
  if (chat) host.openChatById(chat); else host.sayTop(r?.error || `The ${kindFor(key)} could not be added.`);
}

export function ProjectManager({ project }: { project: string }) {
  const all = managers.use(), ready = managersReady.use()[machineOf(project)], m = botOf(all, project) || leadFor(project), far = m?.project !== project && !!m, lists = bots.use();
  const [busy, setBusy] = useState(false), [error, setError] = useState("");
  useEffect(() => { void loadManagers(machineOf(project)); setError(""); }, [project]);
  if (ready === false || (!m && !canBots(lists))) return null;
  const add = async () => { setBusy(true); setError(""); const r = await makeBot(project, { action: "on" }); setBusy(false); if (!r.ok) setError(r.error || "That did not work."); };
  const change = async (body: Record<string, unknown>) => {
    setBusy(true); setError("");
    const r = await askManager(m?.key || project, body);
    setBusy(false);
    if (!r.ok) setError(r.error || "That did not work.");
    return r;
  };
  const bot = m ? byBot(m) : true, kind = kindFor(project), name = m?.bot?.name || `${projectName(project)} ${kind}`, making = m?.bot?.state === "making";
  const lives = m && lists ? lists.services.find((s) => s.id === m.by)?.name || "" : "", more = managersOf(all, project).filter((x) => x.id);
  const about = making ? `It is being made${lives ? " on " + lives : ""}.`
    : m && m.bot?.state === "failed" ? m.bot.error || "It could not be made. Write to it to try again."
    : far ? `This project's ${kind}, for all your computers. It lives on ${nameOf(machineOf(m!.project))}.`
    : `${m ? `This project's ${kind}` : kind === "Bot" ? "A Bot runs this project for you, on the server and with a computer of its own" : "A lead runs this project for you"}. You tell it what you need; it runs the chats and routines here${lives && !m?.there ? `, and ${lives} does what needs a browser or your accounts` : ""}.`;
  return (
    <div class="ps-settings"><div class="pmg-block" id="pd-manager-part">
      <div class="ps-line">
        {bot && (m ? <BotFaceOf m={m} size={40} /> : <ProjectFace project={project} size={40} mood="asleep" />)}
        <div class="pmg-say"><span>{bot ? name : "Project manager"}</span><small role="status" class={m?.bot?.state === "failed" ? "bad" : ""}>{about}</small></div>
        {m ? <>
          <button type="button" class="pd-btn sm" id="pd-manager-open" onClick={() => { closeProject(); void openManager(project); }}>Open</button>
          <button type="button" class="pd-btn sm" onClick={() => askDeleteChat(m.chat)}>Delete…</button>
        </> : <button type="button" class="pd-btn sm" id="pd-manager" disabled={busy || ready === undefined} onClick={() => void add()}>Add a {kind}</button>}
      </div>
      {more.map((x) => <div class="ps-line pmg-more" key={x.key}>
        <BotFaceOf m={x} size={28} />
        <span class="pmg-say"><span>{x.name || projectName(x.project)}</span>{x.role && <small>{x.role}</small>}</span>
        <button type="button" class="pd-btn sm" onClick={() => { closeProject(); void openManager(x.key); }}>Open</button>
        <button type="button" class="pd-btn sm" disabled={busy} title="It leaves the project. Its chat stays in your history, and it stays where it lives until you delete it there." onClick={() => void askManager(x.key, { action: "remove" })}>Remove</button>
      </div>)}
      <div class="ps-line pmg-plus"><button type="button" class="pd-btn sm" id="pd-manager-more" onClick={() => newBot(m?.project || project)}>{Plus}<span>{m ? "Add to its crew" : "Another " + kind}</span></button></div>
      {error && <p class="pmg-said bad" role="alert">{error}</p>}
    </div></div>
  );
}
