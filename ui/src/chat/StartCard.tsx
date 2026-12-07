/* A new chat's setup: a folder and repository for the project, then (a Roblox game) new game or existing. Its state
   is the chat's own `p.start` ({ step, name, parent, git, kind, msg, paint }), which the page also sets when the chat
   is tied to a project. On an empty page (`p.draft`) the chat is made first; its own card then carries on.
   On a brand-new install (the app's status says `first_run`) the first step is the welcome card instead (`Welcome`),
   whose own first step is the knowledge vault. Otherwise, while the vault is not chosen (on this computer, or on the
   computer the chat is on), the vault choice (`VaultStep`) sits above the card's first step on every new chat. */
import { useEffect, useState } from "preact/hooks";
import { KIND_NOTE } from "../project/NewProject";
import { api } from "../api";
import { host } from "../host";
import { store, useStore } from "../store";
import { aiName } from "../ai";
import { openSetup } from "../windows";
import { closeRoutines } from "../windows";
import { isAutonomousAgentsEnabled, useHeadlessServers } from "../agents/servers";
import { H } from "./host";
import "./onboard.css";
import { effortOf, focusBox, kickoffChat, modelOf } from "./compose";
import { at, machineOf, nameOf } from "../remote/route";

export function StartCard({ p }: { p: any }) {
  const st = p.start;
  if (!st) return null;
  const projects = H.projects, pr = p.project;
  /* On another of the user's computers (ui/src/remote) a new folder is made there by that computer's app, in its usual
     folder for projects (its answer to GET /api/projects, read once for the card); an existing folder could only be
     picked on that computer's own screen, so the card offers its projects instead. */
  const m = machineOf(p.draft ? p.key : p.id);
  if (m && st.there === undefined) { st.there = null; api(at(m, "/api/projects")).then((r) => { st.there = r || {}; st.paint(); }).catch(() => { st.there = {}; st.paint(); }); }
  const there = m ? st.there || {} : null, hasGit = there ? !!there.git : !!projects.git;
  const usual = (k: string) => (there ? (k === "plain" ? there.default_parent_plain : there.default_parent) || (k === "plain" ? "its projects folder" : "its Roblox games folder") : H.parentFor(k));
  const go = (step: string, msg?: string) => { st.step = step; st.msg = msg || ""; st.paint(); };
  async function realize() { if (!p.draft) return p; const id = await H.ensureChat(p.key); return id ? H.agents.get(id) : null; }
  async function use(body: any) {
    if (st.busy) return;
    st.busy = true; st.paint();
    let q: any = null;
    try {
      q = await realize(); if (!q) return;
      if (q !== p && q.start) Object.assign(q.start, { step: st.step, name: st.name, parent: st.parent, git: st.git, kind: st.kind, msg: st.msg });
      const r = await api("/api/project", Object.assign({ agent: q.id }, body));
      if (!r.ok) { if (q.start) { q.start.step = st.step; q.start.msg = r.error || "That did not work."; q.start.paint(); } return go(st.step, r.error || "That did not work."); }
      q.project = r.project; H.paintProject(); H.loadProjects();
      if (store.get().status.first_run) finish();   /* the first project: the welcome card has done its work */
      if (q !== p) { if (q.start) { q.start.step = H.startStep(r.project); q.start.msg = r.project.note || ""; q.start.paint(); } return; }
      go(H.startStep(r.project), r.project.note || "");
    } catch (e) {
      if (q && q !== p && q.start) { q.start.step = st.step; q.start.msg = "Could not reach the app."; q.start.paint(); }
      go(st.step, "Could not reach the app.");
    } finally {
      st.busy = false; st.paint();
    }
  }
  const kickoff = async (kind: string) => { if (st.busy) return; st.busy = true; st.paint(); try { const q = await realize(); if (q) kickoffChat(q, kind); } catch (e) {} finally { st.busy = false; st.paint(); } };
  const create = () => use({ action: "create", name: st.name, parent: st.parent || null, git: st.git && hasGit, kind: st.kind });
  const acts: Record<string, () => void> = {
    new: () => { st.focus = true; go("new"); },
    back: () => go("folder"),
    skip: () => { p.start = null; st.paint(); focusBox(); },
    git: () => { st.git = !st.git; st.paint(); },
    pick: async () => { if (st.busy) return; try { const r = await api("/api/project", { action: "pick" }); if (r && r.path) await use({ action: "add", path: r.path }); } catch (e) {} },
    where: async () => { try { const r = await api("/api/project", { action: "pick" }); if (r && r.path) { st.parent = r.path; st.paint(); } } catch (e) {} },
    kp: async () => { if (st.busy) return; st.busy = true; st.paint(); try { const q = await realize(); if (q) await api("/api/send", { agent: q.id, text: "Read through this project and get up to speed: what it is, how it is built and run, and its tests.", model: modelOf(q) || null, effort: effortOf(q), selftest: false, gemini: false, attachments: [] }); } catch (e) {} finally { st.busy = false; st.paint(); } },
    kn: () => kickoff("new"),
    ke: () => kickoff("existing"),
  };
  let body;
  if (st.step === "folder") {
    /* Pressing + on Chats starts a plain chat directly; only show the onboarding Welcome card on a brand-new install. */
    if (m) return null;
    return <FirstRun card={null} welcome={<Welcome newFolder={acts.new} pick={acts.pick} skip={acts.skip} msg={st.msg} />} />;
  } else if (st.step === "new") {
    body = <>
      <h4>New project folder</h4>
      <div class="seg np-kind" role="radiogroup" aria-label="What kind of project">{[["plain", "Project"], ["game", "Roblox game"]].map(([k, t]) => <button role="radio" class={st.kind === k ? "on" : ""} aria-checked={st.kind === k ? "true" : "false"} onClick={() => { st.kind = k; st.paint(); }}>{t}</button>)}</div>
      <p class="sub">{KIND_NOTE[st.kind]}</p>
      <div class="keyrow"><input type="text" placeholder="Name of the project" aria-label="Name of the project" autocomplete="off" value={st.name} ref={(i) => { if (i && st.focus) { st.focus = false; i.focus(); } }}
        onInput={(e) => (st.name = e.currentTarget.value)} onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); create(); } }} /></div>
      {/* the folder picker opens on this computer's screen: for another computer, its usual folder */}
      <p class="sub where">It goes in {(st.parent || usual(st.kind)) + (m ? " on " + nameOf(m) : "")} &nbsp;{!m && <button class="linkish" onClick={acts.where}>Change</button>}</p>
      {hasGit
        ? <><div class="act"><button class="switch" role="switch" aria-checked={st.git ? "true" : "false"} onClick={acts.git}><span class="track"><span class="knob" /></span><span class="swl">Start a git repository</span></button></div><p class="sub">Git keeps a history of the project that you can look back through and return to.</p></>
        : <p class="sub">Git is not installed, so no history is kept. You can add it later from git-scm.com.</p>}
      <div class="act"><button class="pill main" onClick={create}>Create</button><button class="pill" onClick={acts.back}>Back</button></div>
    </>;
  } else if (st.step === "kind") {
    body = <>
      <h4>Is this a new game, or one you are already working on?</h4><p>{(pr ? pr.name : "") + (pr && pr.git ? " · git repository" : "")}</p>
      <div class="act"><button class="pill main" onClick={acts.kn}>New game</button><button class="pill" onClick={acts.ke}>Already working on it</button></div>
      <p class="sub">New game: I ask about the idea before building. Already working on it: I read the place and the folder first.</p>
    </>;
  } else {
    const game = !H.plainProj(pr);
    body = <>
      <h4>{pr ? pr.name : "Project"}</h4><p>{pr && pr.bible ? "PROJECT.md is read first. Say what you want to work on." : "Say what you want to work on."}</p>
      {game ? <div class="act"><button class="pill" onClick={acts.ke}>Read through the game again</button></div> : <div class="act"><button class="pill" onClick={acts.kp}>Read through the project</button></div>}
    </>;
  }
  return <div class="ask start">{body}{st.msg && <p class="sub warn">{st.msg}</p>}</div>;
}

/* ---------- the welcome card: a brand-new install's first screen ---------- */
const ROBLOX_LATER = "ob-no-roblox";
const said = (k: string) => { try { return localStorage.getItem(k) === "1"; } catch (e) { return false; } };
const keep = (k: string) => { try { localStorage.setItem(k, "1"); } catch (e) {} };
let finishing = false;
async function finish() {
  if (finishing) return;
  finishing = true;
  try { await api("/api/first-run", {}); await host.refresh(); } finally { finishing = false; }
}

type StepId = "ai" | "server" | "tools" | "project";

const TICK_ICON = (
  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M2.5 6.2l2.3 2.3 4.7-5" />
  </svg>
);

const DESKTOP_ICON = (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="2" y="3" width="12" height="8.5" rx="1.5" />
    <path d="M5.5 13.5h5M8 11.5v2" />
  </svg>
);

const SERVER_ICON = (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="2.5" y="2.2" width="11" height="4.8" rx="1.2" />
    <rect x="2.5" y="9" width="11" height="4.8" rx="1.2" />
    <path d="M5 4.6h.01M5 11.4h.01M8 4.6h3M8 11.4h3" />
  </svg>
);

/* one step: its number (a tick once done), its name, one line, and what can be pressed while it is the open one */
function Step({ n, title, done, open, line, optional, wide, onPick, children }: {
  n: number; title: string; done: boolean; open: boolean; line: string; optional?: boolean; wide?: boolean; onPick?: () => void; children?: any;
}) {
  return (
    <li class={"ob-step" + (done ? " done" : "") + (open ? " ob-now" : "")} aria-current={open ? "step" : undefined}>
      <span class="ob-mark" aria-hidden="true">{done ? TICK_ICON : n}</span>
      <div class="ob-text">
        {onPick ? (
          <button type="button" class="ob-head-btn" aria-expanded={open ? "true" : "false"} onClick={onPick}>
            <b>{title}{optional && <span class="ob-opt">Optional</span>}{done && <span class="ob-said"> (done)</span>}</b>
          </button>
        ) : (
          <b>{title}{optional && <span class="ob-opt">Optional</span>}{done && <span class="ob-said"> (done)</span>}</b>
        )}
        <small>{line}</small>
        <div class="ob-body" inert={!open}><div class="ob-body-in">{wide ? children : <div class="act">{children}</div>}</div></div>
      </div>
    </li>
  );
}

/* the welcome card while the app's status says this is a brand-new install, else the usual card */
function FirstRun({ card, welcome }: { card: any; welcome: any }) {
  const on = useStore((s) => !!(s.status && s.status.first_run));
  return on ? welcome : card;
}

export function Welcome({ newFolder, pick, skip, msg, preview, onClose }: {
  newFolder: () => void; pick: () => void; skip: () => void; msg: string; preview?: boolean; onClose?: () => void;
}) {
  const status = useStore((s) => s.status), projects = useStore((s) => s.projects);
  const { primary } = useHeadlessServers();
  const isHeadlessHost = !!(status.web_mode || status.always_on_capable);
  const ai = status.ai || {}, si = ai.sign_in || {}, have = ai.installed || {};
  /* signed in: an AI's own sign-in, or Fridae's OpenCode account. Where no sign-in is offered (Windows) an installed AI is enough. */
  const signed = Object.keys(si).filter((id) => !id.includes(":") && si[id] && si[id].offered && si[id].state === "in");
  if (((ai.opencode || {}).signed_in || []).length && !signed.includes("opencode")) signed.push("opencode");
  const offers = Object.keys(si).some((id) => si[id] && si[id].offered);
  const installed = Object.keys(have).filter((id) => have[id]);
  const aiDone = signed.length > 0 || (!offers && installed.length > 0);

  const serverChosen = !!status.autonomous_agents_chosen;
  const serverOn = isAutonomousAgentsEnabled(status);
  const [serverBusy, setServerBusy] = useState(false);
  const [serverAck, setServerAck] = useState(false);
  const [serverErr, setServerErr] = useState("");
  const serverDone = isHeadlessHost || (serverChosen && (!serverOn || serverAck || !!primary));

  const [noRoblox, setNoRoblox] = useState(() => said(ROBLOX_LATER));
  const tools = !!status.studio && !!status.blender, toolsDone = tools || noRoblox;
  const projDone = projects.some((x) => !x.machine);

  const [manualStep, setManualStep] = useState<StepId | null>(() => (preview ? (!aiDone ? "ai" : !isHeadlessHost ? "server" : "tools") : null));

  /* a project now: the real first-run card has done its work (never auto-finish in preview mode) */
  useEffect(() => { if (!preview && projDone) finish(); }, [preview, projDone]);

  const autoNow: StepId = !aiDone ? "ai" : !isHeadlessHost && !serverDone ? "server" : !toolsDone ? "tools" : "project";
  const now: StepId = manualStep ?? autoNow;

  const pickServer = async (on: boolean) => {
    if (serverBusy) return;
    setServerBusy(true);
    setServerErr("");
    try {
      const r = await api("/api/autonomous-agents", { on });
      if (r && r.ok === false) {
        setServerErr(r.error || "Could not save your choice.");
        return;
      }
      await host.refresh();
      if (!on) {
        closeRoutines();
        setServerAck(false);
        setManualStep(null);
      } else {
        setServerAck(false);
        setManualStep("server");
      }
    } catch {
      setServerErr("Could not reach the app.");
    } finally {
      setServerBusy(false);
    }
  };

  const names = (ids: string[]) => ids.map(aiName).join(" and ");
  const aiLine = signed.length ? "Signed in to " + names(signed.slice(0, 2)) + ". New chats start on " + aiName(ai.default || signed[0]) + "."
    : aiDone ? names(installed.slice(0, 2)) + " is ready."
    : installed.length ? names(installed.slice(0, 2)) + (installed.length > 1 ? " are" : " is") + " on this computer. Sign in to one so it can work for you."
    : "Fridae works through an AI on your computer: Claude, Gemini, Cursor or OpenCode. Settings shows how to install one and sign in.";
  const serverLine = serverChosen
    ? (serverOn
        ? (primary ? "Enabled — connected to " + primary.name + ". Agents, Director, jobs & plans are active." : "Enabled for a 24/7 VPS or homelab. Pair your Linux server in Settings › Computers & Tools.")
        : "Using this computer only. Server agent features stay out of your version (can be turned on anytime in Settings › Computers & Tools).")
    : "Have a 24/7 Linux VPS or homelab? You can include always-on autonomous agents, Director, and background jobs — or leave them out to keep Fridae focused on this computer.";
  const toolsLine = tools ? "Roblox Studio and Blender are both ready."
    : noRoblox ? "Passed over. You can check them any time in Settings, Tools."
    : "Only for Roblox games. Studio lets agents build in your place, and Blender makes 3D models. " + (status.studio ? "Studio is ready; Blender was not found." : status.blender ? "Blender is ready; Studio's MCP server is not on yet." : "Neither is set up yet.");

  const stepToolsNum = isHeadlessHost ? 2 : 3;
  const stepProjNum = isHeadlessHost ? 3 : 4;

  return (
    <div class="ask start ob" role="group" aria-labelledby="ob-title">
      <h4 id="ob-title">Welcome to Fridae</h4>
      <p>{isHeadlessHost ? "Three quick steps and you are ready to build. Skip any of them." : "Four quick steps and you are ready to build. Skip any of them."}</p>
      <ol class="ob-steps">
        <Step n={1} title="Pick an AI and sign in" done={aiDone} open={now === "ai"} line={aiLine} onPick={() => setManualStep("ai")}>
          <button class="pill main" onClick={() => { if (preview && onClose) onClose(); openSetup("connections"); }}>Choose and sign in to an AI</button>
        </Step>
        {!isHeadlessHost && (
          <Step n={2} title="Autonomous agents on a server" optional done={serverDone} open={now === "server"} line={serverLine} wide onPick={() => setManualStep("server")}>
            <div class="ob-choices" role="radiogroup" aria-label="Autonomous agent server setup">
              <button
                type="button"
                id="ob-srv-no"
                role="radio"
                aria-checked={serverChosen && !serverOn ? "true" : "false"}
                class={"ob-choice" + (serverChosen && !serverOn ? " on" : "")}
                disabled={serverBusy}
                onClick={() => void pickServer(false)}
              >
                <span class="ob-ch-head">
                  <span class="ob-ch-ico">{DESKTOP_ICON}</span>
                  <span>Just this computer</span>
                  {serverChosen && !serverOn && <span class="ob-ch-badge" aria-hidden="true">{TICK_ICON}</span>}
                </span>
                <small>No VPS or homelab needed. Clean chat, projects, and local tools — server agent features stay out of your version.</small>
              </button>
              <button
                type="button"
                id="ob-srv-yes"
                role="radio"
                aria-checked={serverChosen && serverOn ? "true" : "false"}
                class={"ob-choice" + (serverChosen && serverOn ? " on" : "")}
                disabled={serverBusy}
                onClick={() => void pickServer(true)}
              >
                <span class="ob-ch-head">
                  <span class="ob-ch-ico">{SERVER_ICON}</span>
                  <span>I have a VPS / homelab</span>
                  {serverChosen && serverOn && <span class="ob-ch-badge" aria-hidden="true">{TICK_ICON}</span>}
                </span>
                <small>Include the Agents panel, Director, scheduled plans, and 24/7 background jobs for a Linux server.</small>
              </button>
            </div>
            {serverChosen && serverOn && (
              <div class="ob-srv-act">
                <button type="button" class="pill main" id="ob-srv-pair" onClick={() => { if (preview && onClose) onClose(); openSetup("computers"); }}>
                  Pair your server
                </button>
                <button type="button" class="pill" id="ob-srv-next" onClick={() => { setServerAck(true); setManualStep(null); }}>
                  Continue
                </button>
              </div>
            )}
            {serverErr && <p class="sub warn">{serverErr}</p>}
          </Step>
        )}
        <Step n={stepToolsNum} title="Check Roblox Studio and Blender" optional done={toolsDone} open={now === "tools"} line={toolsLine} onPick={() => setManualStep("tools")}>
          <button class="pill main" onClick={() => { if (preview && onClose) onClose(); openSetup("tools"); }}>Check Studio and Blender</button>
          <button class="pill" onClick={() => { keep(ROBLOX_LATER); setNoRoblox(true); setManualStep(null); }}>Not making Roblox games</button>
        </Step>
        <Step n={stepProjNum} title="Open or create your first project" done={projDone} open={now === "project"} line="A project is a folder for one game or piece of work. Its notes, files and history stay together there." onPick={() => setManualStep("project")}>
          <button class="pill main" onClick={newFolder}>New project folder</button>
          <button class="pill" onClick={pick}>Open an existing folder</button>
        </Step>
      </ol>
      {now !== "project" && <p class="sub ob-jump">Ready already? <button class="linkish" onClick={newFolder}>Start a project now</button></p>}
      {msg && <p class="sub warn">{msg}</p>}
      <div class="ob-foot">
        {preview
          ? <button type="button" class="pill" id="ob-close" onClick={onClose}>Done</button>
          : <button class="linkish" onClick={() => { finish(); skip(); }}>Skip the welcome, just chat</button>}
      </div>
    </div>
  );
}

/* Modal preview opened from Settings › About › "Show setup wizard" so users can revisit or screenshot the live onboarding card anytime */
export function WizardPreviewModal() {
  const open = useStore((s) => s.wizardPreview);
  const close = () => store.set({ wizardPreview: false });
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        close();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [open]);
  if (!open) return null;
  const pickExisting = async () => {
    try {
      const r = await api("/api/project", { action: "pick" });
      if (r && r.path) {
        const res = await api("/api/project", { action: "add", path: r.path });
        if (res && res.ok) {
          H.loadProjects();
          close();
          if (res.project && res.project.path) host.showProject(res.project.path, "chat");
        }
      }
    } catch {}
  };
  return (
    <div class="dlg-wrap ob-preview-wrap" id="ob-preview" role="dialog" aria-modal="true" aria-labelledby="ob-title"
      onMouseDown={(e) => { if (e.target === e.currentTarget) close(); }}>
      <Welcome
        preview
        onClose={close}
        newFolder={() => { close(); host.showNewProject(); }}
        pick={() => void pickExisting()}
        skip={close}
        msg=""
      />
    </div>
  );
}
