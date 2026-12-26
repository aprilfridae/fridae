/* Another Bot for a project: what it is called, and what it is for. */
import { useEffect, useRef, useState } from "preact/hooks";
import { cell, useStore } from "../store";
import { host } from "../host";
import { ModalShell } from "../sidebar/DeleteChat";
import { machineOf } from "../remote/route";
import { bots } from "../settings/bots";
import { askManager, projectName } from "./model";
import { ProjectFace } from "./ProjectBotFace";
import "./manager.css";

const asking = cell({ on: false, project: "", n: 0 });
/** `project`: "" lets the user pick one. */
export const newBot = (project: string) => asking.set({ on: true, project, n: asking.get().n + 1 });

export function NewBot() {
  const a = asking.use(), b = bots.use(), projects = useStore("projects"), wrap = useRef<HTMLDivElement>(null);
  const [project, setProject] = useState(""), [name, setName] = useState(""), [role, setRole] = useState(""), [by, setBy] = useState(""), [busy, setBusy] = useState(false), [err, setErr] = useState(""), [made, setMade] = useState(0);
  const here = projects.filter((p) => !machineOf(p.path)), ready = b ? b.services.filter((s) => s.ready) : [], lead = (b && b.lead) || "fridae";
  useEffect(() => {
    if (!a.on) return;
    setProject(a.project || here[0]?.path || ""); setName(""); setRole(""); setBy(""); setErr(""); setBusy(false);
    const was = document.activeElement as HTMLElement | null;
    requestAnimationFrame(() => document.getElementById("nb-name")?.focus());
    return () => was?.isConnected && was.focus();
  }, [a.n, a.on]);
  const close = () => { if (!busy) asking.set({ ...asking.get(), on: false }); };
  const go = async () => {
    if (busy || !name.trim()) return;
    setBusy(true); setErr("");
    const r = await askManager(project, { action: "add", name: name.trim(), role: role.trim(), by: by || lead });
    setBusy(false);
    if (!r.ok) { setErr(r.error || "That did not work."); return; }
    setMade((n) => n + 1);
    const chat = r.manager?.chat;
    setTimeout(() => { asking.set({ ...asking.get(), on: false }); if (chat) host.openChatById(chat); }, 650);
  };
  const enter = (e: KeyboardEvent) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); void go(); } };
  const get = (id: string) => document.getElementById(id);
  return (
    <ModalShell id="nb" on={a.on} busy={busy} title="New Bot" err={err} descId="nb-about" okLabel="Make it" onClose={close} onConfirm={() => void go()} wrapRef={wrap}
      getStops={() => [get("nb-name"), get("nb-role"), get("nb-project"), get("nb-by"), get("nb-no"), get("nb-go")]}>
      <div class="nb-face">{a.on && project && <ProjectFace project={project} size={76} done={made} />}</div>
      <p class="sub" id="nb-about">{a.project ? `Another one for ${projectName(a.project)}. It has its own chat and its own jobs.` : "It has its own chat and its own jobs."}</p>
      <label class="nb-f"><span>Name</span><input class="field" id="nb-name" maxLength={40} autocomplete="off" placeholder="Scout" value={name} onInput={(e) => setName(e.currentTarget.value)} onKeyDown={enter} /></label>
      <label class="nb-f"><span>What is it for?</span><input class="field" id="nb-role" maxLength={300} autocomplete="off" placeholder="Answers support mail" value={role} onInput={(e) => setRole(e.currentTarget.value)} onKeyDown={enter} /></label>
      {!a.project && <label class="nb-f"><span>Project</span><select class="r-sel" id="nb-project" value={project} onChange={(e) => setProject(e.currentTarget.value)}>{here.map((p) => <option key={p.path} value={p.path}>{p.name}</option>)}</select></label>}
      {ready.length > 0 && <label class="nb-f"><span>Lives on</span><select class="r-sel" id="nb-by" value={by || lead} onChange={(e) => setBy(e.currentTarget.value)}>{ready.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}<option value="fridae">This computer, with one of your AIs</option></select></label>}
    </ModalShell>
  );
}
