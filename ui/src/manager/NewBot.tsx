/* Another Bot for a project: what it is called, what it is for, and who it is: Grok Bot, a dot, a CLI, or one of the user's AIs. */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell, useStore } from "../store";
import { host } from "../host";
import { ModalShell } from "../sidebar/DeleteChat";
import { at, machineOf, withM } from "../remote/route";
import { boxStatus } from "../remote/remote";
import { giveChat } from "../chat/compose";
import type { Bots } from "../settings/bots";
import { ProgramMark } from "../settings/CliBots";
import { OtherMark } from "../settings/OtherBots";
import { AI_NAME, AiLogo } from "../ui/AiLogo";
import { projectName } from "./model";
import { makeBot, placeFor } from "./place";
import { ProjectFace } from "./ProjectBotFace";
import "./manager.css";

const asking = cell({ on: false, project: "", n: 0 });
export const newBot = (project: string) => asking.set({ on: true, project, n: asking.get().n + 1 });

const AIS = ["claude", "chatgpt", "gemini", "opencode", "cursor"];

export function NewBot() {
  const a = asking.use(), wrap = useRef<HTMLDivElement>(null), project = a.project, place = placeFor(project), m = place.on ? place.on.m : machineOf(project);
  useStore("machines");
  const [name, setName] = useState(""), [role, setRole] = useState(""), [by, setBy] = useState(""), [busy, setBusy] = useState(false), [err, setErr] = useState(""), [made, setMade] = useState(0), [said, setSaid] = useState("");
  /* what is connected where the project is: that may be another computer */
  const [b, setB] = useState<Bots | null>(null), own: any = useStore("status"), ai: any = (m ? boxStatus(m) : own)?.ai || {};
  const live = b ? b.services.filter((s) => s.ready) : [], mine = AIS.filter((id) => ai.installed?.[id]);
  const usual = (b && (b.start || b.lead)) || (mine.includes(ai.default) ? ai.default : mine[0]) || "", pick = by || usual;
  useEffect(() => {
    if (!a.on) return;
    setName(""); setRole(""); setBy(""); setErr(""); setBusy(false); setB(null);
    let on = true;
    void api(at(m, "/api/bots")).then((r: any) => { if (on && r?.bots) setB(r.bots); }, () => {});
    const was = document.activeElement as HTMLElement | null;
    requestAnimationFrame(() => document.getElementById("nb-name")?.focus());
    return () => { on = false; if (was?.isConnected) was.focus(); };
  }, [a.n, a.on, m]);
  const close = () => { if (!busy) asking.set({ ...asking.get(), on: false }); };
  const go = async () => {
    if (busy || !name.trim()) return;
    setBusy(true); setErr("");
    /* an app from before new Bots could be an AI makes it the usual way; it is handed over after that */
    const isAi = AIS.includes(pick), old = isAi && b?.start === undefined;
    const r = await makeBot(project, { action: "add", name: name.trim(), role: role.trim(), ...(pick ? { by: old ? "fridae" : pick } : {}) }, setSaid);
    const id = r.chat;
    const why = r.ok && old && id ? await giveChat(id, pick, "") : "";
    setBusy(false); setSaid("");
    if (!r.ok) { setErr(r.error || "That did not work."); return; }
    setMade((n) => n + 1);
    setTimeout(() => { asking.set({ ...asking.get(), on: false }); if (id) host.openChatById(id); if (why) host.sayTop(why); }, 650);
  };
  const enter = (e: KeyboardEvent) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); void go(); } };
  const get = (id: string) => document.getElementById(id);
  const choices = [...live.map((s) => ({ id: s.id, name: s.name, icon: s.program ? <ProgramMark mark={s.program.mark} size={14} /> : s.kind === "grok" ? <AiLogo ai="grokbot" size={14} /> : <OtherMark kind={s.kind} size={14} /> })), ...mine.map((id) => ({ id, name: AI_NAME[id], icon: <AiLogo ai={id} size={14} /> }))];
  const move = (e: KeyboardEvent) => {
    const step = e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (!step || !choices.length) return;
    e.preventDefault(); e.stopPropagation();
    const to = choices[(choices.findIndex((c) => c.id === pick) + step + choices.length) % choices.length].id;
    setBy(to); requestAnimationFrame(() => get("nb-by-" + to)?.focus());
  };
  return (
    <ModalShell id="nb" on={a.on} busy={busy} title="New Bot" err={err} descId="nb-about" okLabel="Make it" onClose={close} onConfirm={() => void go()} wrapRef={wrap}
      getStops={() => [get("nb-name"), get("nb-role"), get("nb-by-" + pick), get("nb-no"), get("nb-go")]}>
      <div class="nb-face">{a.on && project && <ProjectFace project={project} size={76} done={made} />}</div>
      <p class="sub" id="nb-about">{a.on && `Another one for ${projectName(project)}. It has its own chat and its own jobs${place.on ? `, and works on ${place.on.name}` : ""}.`}</p>
      {place.on && (said || place.error || place.copy) && <p class="sub" role="status">{said || place.error || `${projectName(project)} isn't on ${place.on.name} yet, so its files are copied there first.`}</p>}
      <label class="nb-f"><span>Name</span><input class="field" id="nb-name" maxLength={40} autocomplete="off" placeholder="Scout" value={name} onInput={(e) => setName(e.currentTarget.value)} onKeyDown={enter} /></label>
      <label class="nb-f"><span>What is it for?</span><input class="field" id="nb-role" maxLength={300} autocomplete="off" placeholder="Answers support mail" value={role} onInput={(e) => setRole(e.currentTarget.value)} onKeyDown={enter} /></label>
      {choices.length > 1 && <div class="nb-f"><span id="nb-by-l">Runs on</span>
        <div class={"nb-by" + (choices.some((c) => c.name.length > 10) ? " two" : "")} role="radiogroup" aria-labelledby="nb-by-l" onKeyDown={move}>{choices.map((c) =>
          <button key={c.id} type="button" id={"nb-by-" + c.id} role="radio" aria-checked={c.id === pick} tabIndex={c.id === pick ? 0 : -1} disabled={busy} title={c.name} onClick={() => setBy(c.id)}>{c.icon}<span>{c.name}</span></button>)}</div>
      </div>}
    </ModalShell>
  );
}
