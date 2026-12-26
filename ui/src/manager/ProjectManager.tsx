/* The manager's part of a project's panel: on or off, who runs it, and how many chats it may keep going. */
import { useEffect, useState } from "preact/hooks";
import { host } from "../host";
import { machineOf } from "../remote/route";
import { Segmented } from "../ui/Segmented";
import { Switch } from "../ui/Switch";
import { BotFace } from "../ui/BotFace";
import { projectBadgeFor } from "../sidebar/ProjectBar";
import { stroke } from "../ui/icons";
import { AI_NAME } from "../ui/AiLogo";
import { useStore } from "../store";
import { boxStatus } from "../remote/remote";
import { giveChat } from "../chat/compose";
import { closeProject } from "../project/strip";
import { openSetup } from "../windows";
import { askManager, countJobs, loadManagers, moodOf, managers, managersReady, projectName, type Manager } from "./model";
import "./manager.css";

const Minus = stroke(12, 12, 1.5, "M2.5 6h7"), Plus = stroke(12, 12, 1.5, "M6 2.5v7M2.5 6h7");

export async function openManager(project: string) {
  const r = managers.get()[project] || (await askManager(project, { action: "on" }));
  const chat = managers.get()[project]?.chat;
  if (!chat) { host.sayTop(r?.error || "Could not start the manager."); return; }
  host.openChatById(chat);
}

export function ProjectManager({ project }: { project: string }) {
  const all = managers.use(), ready = managersReady.use()[machineOf(project)], m = all[project] || null;
  const projects = useStore("projects"), chats = useStore("chats");
  const [busy, setBusy] = useState(false), [error, setError] = useState("");
  useEffect(() => { void loadManagers(machineOf(project)); setError(""); }, [project]);
  if (ready === false) return null;
  const change = async (body: Record<string, unknown>) => {
    setBusy(true); setError("");
    const r = await askManager(project, body);
    setBusy(false);
    if (!r.ok) setError(r.error || "That did not work.");
    return r;
  };
  const byBot = !m || m.by === "grok", name = m?.bot?.name || projectName(project) + " Bot", making = m?.bot?.state === "making";
  const about = making ? "Making it in Grok Bot. This takes about a minute."
    : m && m.bot?.state === "failed" ? m.bot.error || "Grok Bot could not make it. Switch it off and on to try again."
    : byBot ? "Its own Bot in Grok Bot. It runs the chats here, and does what needs a browser, your mail or your accounts itself."
    : "One chat you tell what you need. It starts the other chats, follows them and reports back.";
  return (
    <div class="ps-settings"><div class="pmg-block" id="pd-manager-part">
      <div class="ps-line">
        {byBot && <BotFace name={projectName(project)} color={projectBadgeFor(projects, project, projectName(project)).bg} size={40} alive mood={!m ? "asleep" : moodOf(m, countJobs(m, chats))} />}
        <label class="pmg-say" for="pd-manager"><span>{byBot ? name : "Project manager"}</span><small role="status" class={m?.bot?.state === "failed" ? "bad" : ""}>{about}</small></label>
        {m && !making && <button type="button" class="pd-btn sm" id="pd-manager-open" onClick={() => { closeProject(); void openManager(project); }}>Open</button>}
        <Switch id="pd-manager" on={!!m} disabled={busy || making || ready === undefined} onChange={(on) => change({ action: on ? "on" : "off" })} />
      </div>
      <div class={"pmg-open" + (m && !making ? " on" : "")} inert={!m || making}><div>{m && <Options m={m} busy={busy} change={change} />}</div></div>
      {error && <p class="pmg-said bad" role="alert">{error}</p>}
    </div></div>
  );
}

function Options({ m, busy, change }: { m: Manager; busy: boolean; change(b: Record<string, unknown>): Promise<any> }) {
  const machine = machineOf(m.project), own = useStore("status"), status: any = machine ? boxStatus(machine) : own;
  const ai = useStore((s) => s.chats.find((c) => c.id === m.chat)?.ai || ""), all = status?.ai || {};
  const here = ["claude", "chatgpt", "gemini"].filter((id) => all.installed?.[id] && (!all.offered || all.offered.includes(id)));
  const [moving, setMoving] = useState(""), [error, setError] = useState("");
  const now = m.by === "grok" ? "grok" : here.includes(ai) ? ai : null;
  const pick = async (id: string) => {
    if (id === now) return;
    setError("");
    if (id === "grok" && !m.grok_ready) {
      if (machine) setError("Grok Bot is not connected on that computer yet. Connect it there, in Settings, Computers & Tools."); else openSetup("grokbot");
      return;
    }
    setMoving(id);
    if (id === "grok" || m.by === "grok") await change({ action: "set", by: id === "grok" ? "grok" : "fridae" });
    if (id !== "grok") setError(await giveChat(m.chat, id, ""));
    setMoving("");
  };
  return <>
    <div class="ps-line">
      <span class="ps-label">Run by</span><span class="grow" />
      <Segmented id="pd-manager-by" label="Who runs the manager" value={moving || now} disabled={busy || !!moving} onPick={(id) => void pick(id)}
        options={[{ value: "grok", label: "Grok Bot", title: m.grok_ready ? "Its own Bot, with a browser and your connected accounts." : "Connect it first. This opens Settings." },
          ...here.map((id) => ({ value: id, label: AI_NAME[id], title: "One of your AIs runs the chats instead. It has no browser or accounts of its own." }))]} />
    </div>
    {error && <p class="pmg-said bad" role="alert">{error}</p>}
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
