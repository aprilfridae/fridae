import { useEffect, useState } from "preact/hooks";
import { KIND_NOTE } from "../project/NewProject";
import { api } from "../api";
import { host } from "../host";
import { store, useStore } from "../store";
import { aiName } from "../ai";
import { closeRoutines, openSetup } from "../windows";
import { isAutonomousAgentsEnabled, useHeadlessServers } from "../agents/servers";
import { H } from "./host";
import "./onboard.css";
import { effortOf, focusBox, kickoffChat, modelOf } from "./compose";
import { draftTargetFor } from "../remote/remote";
import { at, machineOf, nameOf } from "../remote/route";

export function StartCard({ p }: { p: any }) {
  const st = p.start;
  if (!st) return null;
  const projects = H.projects, pr = p.project;
  const dt = p.draft ? draftTargetFor(p.key) : null;
  const m = dt ? dt.to : machineOf(p.draft ? p.key : p.id);
  if (m && st.there === undefined) {
    st.there = null;
    api(at(m, "/api/projects")).then((r) => { st.there = r || {}; st.paint(); }, () => { st.there = {}; st.paint(); });
  }
  const there = m ? st.there || {} : null, hasGit = there ? !!there.git : !!projects.git;
  const usual = (k: string) => (there ? (k === "plain" ? there.default_parent_plain : there.default_parent) || (k === "plain" ? "its projects folder" : "its Roblox games folder") : H.parentFor(k));
  const go = (step: string, msg?: string) => { st.step = step; st.msg = msg || ""; st.paint(); };
  const getPane = async () => {
    const id = p.draft ? await H.ensureChat(p.key) : p.id;
    return id ? H.agents.get(id) : null;
  };
  const runBusy = async (fn: (q: any) => Promise<void>) => {
    if (st.busy) return;
    st.busy = true; st.paint();
    try { const q = await getPane(); if (q) await fn(q); } catch {} finally { st.busy = false; st.paint(); }
  };

  async function use(body: any) {
    if (st.busy) return;
    st.busy = true; st.paint();
    let q: any = null;
    const setQ = (step: string, msg: string) => { if (q && q !== p && q.start) { q.start.step = step; q.start.msg = msg; q.start.paint(); } };
    try {
      q = await getPane();
      if (!q) return;
      if (q !== p && q.start) Object.assign(q.start, { step: st.step, name: st.name, parent: st.parent, git: st.git, kind: st.kind, msg: st.msg });
      const r = await api("/api/project", { agent: q.id, ...body });
      if (!r.ok) { const msg = r.error || "That did not work."; setQ(st.step, msg); return go(st.step, msg); }
      q.project = r.project; H.paintProject(); H.loadProjects();
      if (store.get().status.first_run) void finish();
      const nextStep = H.startStep(r.project), note = r.project.note || "";
      if (q !== p) { setQ(nextStep, note); return; }
      go(nextStep, note);
    } catch {
      setQ(st.step, "Could not reach the app.");
      go(st.step, "Could not reach the app.");
    } finally { st.busy = false; st.paint(); }
  }

  const create = () => void use({ action: "create", name: st.name, parent: st.parent || null, git: st.git && hasGit, kind: st.kind });
  const pickFolder = async (onPath: (path: string) => void | Promise<void>) => {
    try { const r = await api("/api/project", { action: "pick" }); if (r?.path) await onPath(r.path); } catch {}
  };

  let body;
  if (st.step === "folder") {
    if (m) return null;
    return <FirstRun card={null} welcome={<Welcome newFolder={() => { st.focus = true; go("new"); }} pick={() => { if (!st.busy) void pickFolder((path) => use({ action: "add", path })); }} skip={() => { p.start = null; st.paint(); focusBox(); }} msg={st.msg} />} />;
  } else if (st.step === "new") {
    body = <>
      <h4>New project folder</h4>
      <div class="seg np-kind" role="radiogroup" aria-label="What kind of project">
        {[["plain", "Project"], ["game", "Roblox game"]].map(([k, t]) => <button role="radio" class={st.kind === k ? "on" : ""} aria-checked={st.kind === k ? "true" : "false"} onClick={() => { st.kind = k; st.paint(); }}>{t}</button>)}
      </div>
      <p class="sub">{KIND_NOTE[st.kind]}</p>
      <div class="keyrow">
        <input type="text" placeholder="Name of the project" aria-label="Name of the project" autocomplete="off" value={st.name}
          ref={(i) => { if (i && st.focus) { st.focus = false; i.focus(); } }}
          onInput={(e) => (st.name = e.currentTarget.value)} onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); create(); } }} />
      </div>
      <p class="sub where">It goes in {(st.parent || usual(st.kind)) + (m ? " on " + nameOf(m) : "")} &nbsp;{!m && <button class="linkish" onClick={() => void pickFolder((path) => { st.parent = path; st.paint(); })}>Change</button>}</p>
      {hasGit
        ? <><div class="act"><button class="switch" role="switch" aria-checked={st.git ? "true" : "false"} onClick={() => { st.git = !st.git; st.paint(); }}><span class="track"><span class="knob" /></span><span class="swl">Start a git repository</span></button></div><p class="sub">Git keeps a history of the project that you can look back through and return to.</p></>
        : <p class="sub">Git is not installed, so no history is kept. You can add it later from git-scm.com.</p>}
      <div class="act"><button class="pill main" onClick={create}>Create</button><button class="pill" onClick={() => go("folder")}>Back</button></div>
    </>;
  } else if (st.step === "kind") {
    body = <>
      <h4>Is this a new game, or one you are already working on?</h4><p>{(pr?.name || "") + (pr?.git ? " · git repository" : "")}</p>
      {dt && <p class="sub">{`Its files will be copied from ${nameOf(dt.from)} to ${nameOf(dt.to)} when you start.`}</p>}
      <div class="act"><button class="pill main" onClick={() => void runBusy(async (q) => kickoffChat(q, "new"))}>New game</button><button class="pill" onClick={() => void runBusy(async (q) => kickoffChat(q, "existing"))}>Already working on it</button></div>
      <p class="sub">New game: I ask about the idea before building. Already working on it: I read the place and the folder first.</p>
    </>;
  } else {
    body = <>
      <h4>{pr?.name || "Project"}</h4><p>{pr?.bible ? "PROJECT.md is read first. Say what you want to work on." : "Say what you want to work on."}</p>
      {dt && <p class="sub">{`Its files will be copied from ${nameOf(dt.from)} to ${nameOf(dt.to)} when you start.`}</p>}
      <div class="act">
        {!H.plainProj(pr)
          ? <button class="pill" onClick={() => void runBusy(async (q) => kickoffChat(q, "existing"))}>Read through the game again</button>
          : <button class="pill" onClick={() => void runBusy(async (q) => { await api("/api/send", { agent: q.id, text: "Read through this project and get up to speed: what it is, how it is built and run, and its tests.", model: modelOf(q) || null, effort: effortOf(q), selftest: false, gemini: false, attachments: [] }); })}>Read through the project</button>}
      </div>
    </>;
  }
  return <div class="ask start">{body}{st.msg && <p class="sub warn">{st.msg}</p>}</div>;
}

const ROBLOX_LATER = "ob-no-roblox";
const said = (k: string) => { try { return localStorage.getItem(k) === "1"; } catch { return false; } };
const keep = (k: string) => { try { localStorage.setItem(k, "1"); } catch {} };
let finishing = false;
async function finish() {
  if (finishing) return;
  finishing = true;
  try { await api("/api/first-run", {}); await host.refresh(); } finally { finishing = false; }
}

type StepId = "ai" | "server" | "tools" | "project";
const TICK_ICON = <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 6.2l2.3 2.3 4.7-5" /></svg>;
const DESKTOP_ICON = <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2" y="3" width="12" height="8.5" rx="1.5" /><path d="M5.5 13.5h5M8 11.5v2" /></svg>;
const SERVER_ICON = <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="2.5" y="2.2" width="11" height="4.8" rx="1.2" /><rect x="2.5" y="9" width="11" height="4.8" rx="1.2" /><path d="M5 4.6h.01M5 11.4h.01M8 4.6h3M8 11.4h3" /></svg>;

function Step({ n, title, done, open, line, optional, wide, onPick, children }: {
  n: number; title: string; done: boolean; open: boolean; line: string; optional?: boolean; wide?: boolean; onPick?: () => void; children?: any;
}) {
  const label = <b>{title}{optional && <span class="ob-opt">Optional</span>}{done && <span class="ob-said"> (done)</span>}</b>;
  return (
    <li class={"ob-step" + (done ? " done" : "") + (open ? " ob-now" : "")} aria-current={open ? "step" : undefined}>
      <span class="ob-mark" aria-hidden="true">{done ? TICK_ICON : n}</span>
      <div class="ob-text">
        {onPick ? <button type="button" class="ob-head-btn" aria-expanded={open ? "true" : "false"} onClick={onPick}>{label}</button> : label}
        <small>{line}</small>
        <div class="ob-body" inert={!open}><div class="ob-body-in">{wide ? children : <div class="act">{children}</div>}</div></div>
      </div>
    </li>
  );
}

function FirstRun({ card, welcome }: { card: any; welcome: any }) {
  return useStore((s) => !!s.status?.first_run) ? welcome : card;
}

export function Welcome({ newFolder, pick, skip, msg, preview, onClose }: {
  newFolder: () => void; pick: () => void; skip: () => void; msg: string; preview?: boolean; onClose?: () => void;
}) {
  const status = useStore((s) => s.status), projects = useStore((s) => s.projects), { primary } = useHeadlessServers();
  const isHeadlessHost = !!(status.web_mode || status.always_on_capable);
  const ai = status.ai || {}, si = ai.sign_in || {}, have = ai.installed || {};
  const signed = Object.keys(si).filter((id) => !id.includes(":") && si[id]?.offered && si[id].state === "in");
  if (ai.opencode?.signed_in?.length && !signed.includes("opencode")) signed.push("opencode");
  const offers = Object.keys(si).some((id) => si[id]?.offered), installed = Object.keys(have).filter((id) => have[id]);
  const aiDone = signed.length > 0 || (!offers && installed.length > 0);
  const serverChosen = !!status.autonomous_agents_chosen, serverOn = isAutonomousAgentsEnabled(status);
  const [serverBusy, setServerBusy] = useState(false), [serverAck, setServerAck] = useState(false), [serverErr, setServerErr] = useState("");
  const serverDone = isHeadlessHost || (serverChosen && (!serverOn || serverAck || !!primary));
  const [noRoblox, setNoRoblox] = useState(() => said(ROBLOX_LATER));
  const tools = !!status.studio && !!status.blender, toolsDone = tools || noRoblox, projDone = projects.some((x) => !x.machine);
  const [manualStep, setManualStep] = useState<StepId | null>(() => (preview ? (!aiDone ? "ai" : !isHeadlessHost ? "server" : "tools") : null));

  useEffect(() => { if (!preview && projDone) void finish(); }, [preview, projDone]);
  const now: StepId = manualStep ?? (!aiDone ? "ai" : !isHeadlessHost && !serverDone ? "server" : !toolsDone ? "tools" : "project");
  const goSetup = (tab: string) => { if (preview) onClose?.(); openSetup(tab); };

  const pickServer = async (on: boolean) => {
    if (serverBusy) return;
    setServerBusy(true); setServerErr("");
    try {
      const r = await api("/api/autonomous-agents", { on });
      if (r?.ok === false) { setServerErr(r.error || "Could not save your choice."); return; }
      await host.refresh();
      setServerAck(false);
      if (!on) { closeRoutines(); setManualStep(null); } else setManualStep("server");
    } catch { setServerErr("Could not reach the app."); } finally { setServerBusy(false); }
  };

  const names = (ids: string[]) => ids.map(aiName).join(" and ");
  const aiLine = signed.length ? `Signed in to ${names(signed.slice(0, 2))}. New chats start on ${aiName(ai.default || signed[0])}.`
    : aiDone ? `${names(installed.slice(0, 2))} is ready.`
    : installed.length ? `${names(installed.slice(0, 2))} ${installed.length > 1 ? "are" : "is"} on this computer. Sign in to one so it can work for you.`
    : "Fridae works through an AI on your computer: Claude, Gemini, Cursor or OpenCode. Settings shows how to install one and sign in.";
  const serverLine = serverChosen
    ? (serverOn ? (primary ? `Enabled — connected to ${primary.name}. Agents, Director, jobs & plans are active.` : "Enabled for a 24/7 VPS or homelab. Pair your Linux server in Settings › Computers & Tools.")
      : "Using this computer only. Server agent features stay out of your version (can be turned on anytime in Settings › Computers & Tools).")
    : "Have a 24/7 Linux VPS or homelab? You can include always-on autonomous agents, Director, and background jobs — or leave them out to keep Fridae focused on this computer.";
  const toolsLine = tools ? "Roblox Studio and Blender are both ready."
    : noRoblox ? "Passed over. You can check them any time in Settings, Tools."
    : "Only for Roblox games. Studio lets agents build in your place, and Blender makes 3D models. " + (status.studio ? "Studio is ready; Blender was not found." : status.blender ? "Blender is ready; Studio's MCP server is not on yet." : "Neither is set up yet.");

  const serverChoices: [string, boolean, any, string, string][] = [
    ["ob-srv-no", false, DESKTOP_ICON, "Just this computer", "No VPS or homelab needed. Clean chat, projects, and local tools — server agent features stay out of your version."],
    ["ob-srv-yes", true, SERVER_ICON, "I have a VPS / homelab", "Include the Agents panel, Director, scheduled plans, and 24/7 background jobs for a Linux server."],
  ];

  return (
    <div class="ask start ob" role="group" aria-labelledby="ob-title">
      <h4 id="ob-title">Welcome to Fridae</h4>
      <p>{isHeadlessHost ? "Three quick steps and you are ready to build. Skip any of them." : "Four quick steps and you are ready to build. Skip any of them."}</p>
      <ol class="ob-steps">
        <Step n={1} title="Pick an AI and sign in" done={aiDone} open={now === "ai"} line={aiLine} onPick={() => setManualStep("ai")}>
          <button class="pill main" onClick={() => goSetup("connections")}>Choose and sign in to an AI</button>
        </Step>
        {!isHeadlessHost && (
          <Step n={2} title="Autonomous agents on a server" optional done={serverDone} open={now === "server"} line={serverLine} wide onPick={() => setManualStep("server")}>
            <div class="ob-choices" role="radiogroup" aria-label="Autonomous agent server setup">
              {serverChoices.map(([id, on, ico, label, desc]) => {
                const picked = serverChosen && serverOn === on;
                return (
                  <button type="button" id={id} role="radio" aria-checked={picked ? "true" : "false"} class={"ob-choice" + (picked ? " on" : "")} disabled={serverBusy} onClick={() => void pickServer(on)}>
                    <span class="ob-ch-head"><span class="ob-ch-ico">{ico}</span><span>{label}</span>{picked && <span class="ob-ch-badge" aria-hidden="true">{TICK_ICON}</span>}</span>
                    <small>{desc}</small>
                  </button>
                );
              })}
            </div>
            {serverChosen && serverOn && (
              <div class="ob-srv-act">
                <button type="button" class="pill main" id="ob-srv-pair" onClick={() => goSetup("computers")}>Pair your server</button>
                <button type="button" class="pill" id="ob-srv-next" onClick={() => { setServerAck(true); setManualStep(null); }}>Continue</button>
              </div>
            )}
            {serverErr && <p class="sub warn">{serverErr}</p>}
          </Step>
        )}
        <Step n={isHeadlessHost ? 2 : 3} title="Check Roblox Studio and Blender" optional done={toolsDone} open={now === "tools"} line={toolsLine} onPick={() => setManualStep("tools")}>
          <button class="pill main" onClick={() => goSetup("tools")}>Check Studio and Blender</button>
          <button class="pill" onClick={() => { keep(ROBLOX_LATER); setNoRoblox(true); setManualStep(null); }}>Not making Roblox games</button>
        </Step>
        <Step n={isHeadlessHost ? 3 : 4} title="Open or create your first project" done={projDone} open={now === "project"} line="A project is a folder for one game or piece of work. Its notes, files and history stay together there." onPick={() => setManualStep("project")}>
          <button class="pill main" onClick={newFolder}>New project folder</button>
          <button class="pill" onClick={pick}>Open an existing folder</button>
        </Step>
      </ol>
      {now !== "project" && <p class="sub ob-jump">Ready already? <button class="linkish" onClick={newFolder}>Start a project now</button></p>}
      {msg && <p class="sub warn">{msg}</p>}
      <div class="ob-foot">
        {preview ? <button type="button" class="pill" id="ob-close" onClick={onClose}>Done</button>
          : <button class="linkish" onClick={() => { void finish(); skip(); }}>Skip the welcome, just chat</button>}
      </div>
    </div>
  );
}

export function WizardPreviewModal() {
  const open = useStore((s) => s.wizardPreview), close = () => store.set({ wizardPreview: false });
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); close(); } };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [open]);
  if (!open) return null;
  const pickExisting = async () => {
    try {
      const r = await api("/api/project", { action: "pick" });
      if (!r?.path) return;
      const res = await api("/api/project", { action: "add", path: r.path });
      if (res?.ok) { H.loadProjects(); close(); if (res.project?.path) host.showProject(res.project.path, "chat"); }
    } catch {}
  };
  return (
    <div class="dlg-wrap ob-preview-wrap" id="ob-preview" role="dialog" aria-modal="true" aria-labelledby="ob-title" onMouseDown={(e) => { if (e.target === e.currentTarget) close(); }}>
      <Welcome preview onClose={close} newFolder={() => { close(); host.showNewProject(); }} pick={() => void pickExisting()} skip={close} msg="" />
    </div>
  );
}
