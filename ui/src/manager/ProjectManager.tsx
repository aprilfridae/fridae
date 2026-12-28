/* The manager's part of a project's panel: on or off, who runs it, and how many chats it may keep going. */
import { useEffect, useState } from "preact/hooks";
import { host } from "../host";
import { machineOf, nameOf } from "../remote/route";
import { Segmented } from "../ui/Segmented";
import { askDeleteChat } from "../sidebar/DeleteChat";
import { BotFaceOf, ProjectFace } from "./ProjectBotFace";
import { bots, canBots } from "../settings/bots";
import { newBot } from "./NewBot";
import { stroke } from "../ui/icons";
import { AI_NAME } from "../ui/AiLogo";
import { useStore } from "../store";
import { boxStatus } from "../remote/remote";
import { giveChat } from "../chat/compose";
import { closeProject } from "../project/strip";
import { openSetup } from "../windows";
import { askManager, botOf, byBot, loadManagers, managers, managersOf, managersReady, projectName, type Manager } from "./model";
import "./manager.css";

const Minus = stroke(12, 12, 1.5, "M2.5 6h7"), Plus = stroke(12, 12, 1.5, "M6 2.5v7M2.5 6h7");

/** `key`: of a project's Bot; the project's path for its first one, which is made when there is none. */
export async function openManager(key: string) {
  const r = botOf(managers.get(), key) || (await askManager(key, { action: "on" }));
  const chat = botOf(managers.get(), key)?.chat;
  if (!chat) { host.sayTop(r?.error || "Could not start the manager."); return; }
  host.openChatById(chat);
}

export function ProjectManager({ project }: { project: string }) {
  const all = managers.use(), ready = managersReady.use()[machineOf(project)], m = botOf(all, project), far = m?.project !== project && !!m, lists = bots.use();
  const [busy, setBusy] = useState(false), [error, setError] = useState("");
  useEffect(() => { void loadManagers(machineOf(project)); setError(""); }, [project]);
  if (ready === false || (!m && (machineOf(project) || !canBots(lists)))) return null;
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
    : far ? `This project's Bot, for all your computers. It lives on ${nameOf(machineOf(m!.project))}.`
    : `This project's Bot. You tell it what you need; it runs the chats and routines here${lives && !m?.there ? `, and ${lives} does what needs a browser or your accounts` : ""}.`;
  return (
    <div class="ps-settings"><div class="pmg-block" id="pd-manager-part">
      <div class="ps-line">
        {bot && (m ? <BotFaceOf m={m} size={40} /> : <ProjectFace project={project} size={40} mood="asleep" />)}
        <div class="pmg-say"><span>{bot ? name : "Project manager"}</span><small role="status" class={m?.bot?.state === "failed" ? "bad" : ""}>{about}</small></div>
        {m ? <>
          <button type="button" class="pd-btn sm" id="pd-manager-open" onClick={() => { closeProject(); void openManager(project); }}>Open</button>
          <button type="button" class="pd-btn sm" onClick={() => askDeleteChat(m.chat)}>Delete…</button>
        </> : <button type="button" class="pd-btn sm" id="pd-manager" disabled={busy || ready === undefined} onClick={() => void change({ action: "on" })}>Give it a Bot</button>}
      </div>
      <div class={"pmg-open" + (m ? " on" : "")} inert={!m}><div>{m && <Options m={m} busy={busy} change={change} />}</div></div>
      {more.map((x) => <div class="ps-line pmg-more" key={x.key}>
        <BotFaceOf m={x} size={28} />
        <span class="pmg-say"><span>{x.name || "Bot"}</span>{x.role && <small>{x.role}</small>}</span>
        <RunBy m={x} busy={busy} change={(b) => askManager(x.key, b)} small />
        <button type="button" class="pd-btn sm" onClick={() => { closeProject(); void openManager(x.key); }}>Open</button>
        <button type="button" class="pd-btn sm" disabled={busy} title="It leaves the project. Its chat stays in your history, and it stays where it lives until you delete it there." onClick={() => void askManager(x.key, { action: "remove" })}>Remove</button>
      </div>)}
      <div class="ps-line pmg-plus"><button type="button" class="pd-btn sm" id="pd-manager-more" onClick={() => newBot(m?.project || project)}>{Plus}<span>Another Bot</span></button></div>
      {error && <p class="pmg-said bad" role="alert">{error}</p>}
    </div></div>
  );
}

/** Who runs one of a project's Bots: a service it lives on, or one of the user's AIs. */
function RunBy({ m, busy, change, small }: { m: Manager; busy: boolean; change(b: Record<string, unknown>): Promise<any>; small?: boolean }) {
  const machine = machineOf(m.project), own = useStore("status"), status: any = machine ? boxStatus(machine) : own;
  const ai = useStore((s) => s.chats.find((c) => c.id === m.chat)?.ai || ""), all = status?.ai || {};
  const here = ["claude", "chatgpt", "gemini", "opencode", "cursor"].filter((id) => all.installed?.[id] && (!all.offered || all.offered.includes(id)));
  const [moving, setMoving] = useState(""), [error, setError] = useState("");
  const lists = bots.use(), services = !machine && lists ? lists.services.filter((s) => (s.ready || s.id === m.by) && !s.via) : [];
  const now = m.there ? m.by : here.includes(ai) ? ai : null, isAi = (id: string) => here.includes(id);
  const pick = async (id: string) => {
    if (id === now) return;
    setError("");
    if (id === "+") { openSetup("bots"); return; }
    setMoving(id);
    if (!isAi(id) || m.there) await change({ action: "set", by: isAi(id) ? "fridae" : id });
    if (isAi(id)) setError(await giveChat(m.chat, id, ""));
    setMoving("");
  };
  const choices: [string, string, string][] = [...services.map((s): [string, string, string] => [s.id, s.name, s.direct ? "Your Grok Bot answers itself, in a few seconds." : "Sign in to it in Settings first: the old way takes up to a minute."]), ...(!machine && lists && !services.length ? [["+", "Grok Bot…", "Sign in to it first. This opens Settings."] as [string, string, string]] : []),
    ...here.map((id): [string, string, string] => [id, AI_NAME[id], services.length ? `Answers at once. ${services[0].name} still does what needs a browser or your accounts.` : "Answers at once. It has no browser or accounts of its own."])];
  const list = <select class="r-sel" id={small ? undefined : "pd-manager-by"} aria-label="Who answers" value={moving || now || ""} disabled={busy || !!moving} onChange={(e) => void pick(e.currentTarget.value)}>{now ? null : <option value="">Choose…</option>}{choices.map(([value, label]) => <option key={value} value={value}>{label}</option>)}</select>;
  if (small) return <>{list}{error && <p class="pmg-said bad" role="alert">{error}</p>}</>;
  return <>
    <div class="ps-line">
      <span class="ps-label">Answered by</span><span class="grow" />
      {choices.length < 6 ? <Segmented id="pd-manager-by" label="Who answers" value={moving || now} disabled={busy || !!moving} onPick={(id) => void pick(id)} options={choices.map(([value, label, title]) => ({ value, label, title }))} /> : list}
    </div>
    {error && <p class="pmg-said bad" role="alert">{error}</p>}
  </>;
}

function Options({ m, busy, change }: { m: Manager; busy: boolean; change(b: Record<string, unknown>): Promise<any> }) {
  return <>
    <RunBy m={m} busy={busy} change={change} />
    <div class="ps-line">
      <span class="ps-label">Chats at once</span><span class="grow" />
      <span class="pmg-step" role="group" aria-label="Chats at once">
        <button type="button" aria-label="One fewer" disabled={busy || m.at_once <= 1} onClick={() => void change({ action: "set", at_once: m.at_once - 1 })}>{Minus}</button>
        <output>{m.at_once}</output>
        <button type="button" aria-label="One more" disabled={busy || m.at_once >= 8} onClick={() => void change({ action: "set", at_once: m.at_once + 1 })}>{Plus}</button>
      </span>
    </div>
  </>;
}
