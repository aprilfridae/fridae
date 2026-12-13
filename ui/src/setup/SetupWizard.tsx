import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { host } from "../host";
import { store, useStore } from "../store";
import { closeRoutines, openSetup } from "../windows";
import { isAutonomousAgentsEnabled, useHeadlessServers } from "../agents/servers";
import { openCreatedProject } from "../project/NewProject";
import { SkylineArt } from "../project/Skyline";
import { Brand } from "../ui/Brand";
import { Switch } from "../ui/Switch";
import { Chevron, X } from "../ui/icons";
import { Segmented } from "../ui/Segmented";
import { ProviderStep } from "./ProviderStep";
import { useSheetFocus } from "./focus";
import "./setup.css";

type Step = "ai" | "workspace" | "project";
type Move = { next: () => void; back: () => void };
const Back = ({ back, busy }: { back: () => void; busy?: boolean }) =>
  <button class="ob-link" disabled={busy} onClick={back}>{Chevron}Back</button>;

function Workspace({ next, back }: Move) {
  const st = useStore(s => s.status), { primary } = useHeadlessServers();
  const headless = !!(st.web_mode || st.always_on_capable);
  const [error, setError] = useState(""), [busy, setBusy] = useState(false);
  const enabled = isAutonomousAgentsEnabled(st);
  const pickServer = async (on: boolean) => {
    if (busy) return;
    setBusy(true); setError("");
    try {
      const r = await api("/api/autonomous-agents", { on });
      if (r?.ok === false) { setError(r.error || "Could not save your choice."); return; }
      await host.refresh();
      if (!on) closeRoutines();
    } catch { setError("Could not reach the app. Try again."); }
    finally { setBusy(false); }
  };
  return <>
    <div class="ob-body" id="ob-step-workspace">
      <h1 id="ob-title" tabIndex={-1}>Choose your workspace</h1>
      <p>You can change these options any time in Settings.</p>
      {!headless && <div class="ob-row">
        <label class="ob-grow" for="ob-server">Always-on agents<small>Run scheduled work on a Linux server.</small></label>
        <Switch id="ob-server" label="Always-on agents" disabled={busy} on={enabled} onChange={pickServer} />
      </div>}
      {enabled && <div class="ob-row">
        <div class="ob-grow">{headless ? "This server" : primary ? primary.name : "Your server"}<small>{headless ? "Always-on agents are available here." : primary ? (primary.online ? "Connected" : "Offline") : "Pair a server now or come back later."}</small></div>
        <button class="pill" id="ob-srv-pair" disabled={busy} onClick={() => openSetup("remote")}>{headless || primary ? "Computers" : "Pair server"}{Chevron}</button>
      </div>}
      <h2>Optional tools</h2>
      <div class="ob-row">
        <div class="ob-grow">Roblox Studio<small>{st.studio ? "Connected" : "Build and test Roblox games."}</small></div>
        <button class="pill" onClick={() => openSetup("tools")}>{st.studio ? "Manage" : "Set up"}{Chevron}</button>
      </div>
      <div class="ob-row">
        <div class="ob-grow">Blender<small>{st.blender ? "Found on this computer" : "Create 3D models and animations."}</small></div>
        <button class="pill" onClick={() => openSetup("tools")}>{st.blender ? "Manage" : "Check"}{Chevron}</button>
      </div>
      {!enabled && <button class="ob-link ob-pair" onClick={() => openSetup("remote")}>Pair another computer{Chevron}</button>}
      {error && <p role="alert" class="ob-issue">{error}</p>}
    </div>
    <footer><Back back={back} busy={busy} /><button id="ob-srv-next" class="pill main" disabled={busy} onClick={next}>Continue{Chevron}</button></footer>
  </>;
}

const emptyProject = { kind: "plain", name: "", folder: "", git: true, existing: false, path: "" };
type ProjectDraft = typeof emptyProject;

function ProjectStep({ back, complete, draft, patch, busy, setBusy }: {
  back: () => void; complete: (project: any) => Promise<void>;
  draft: ProjectDraft; patch: (change: Partial<ProjectDraft>) => void;
  busy: boolean; setBusy: (on: boolean) => void;
}) {
  const web = useStore(s => !!s.status.web_mode), reply = useStore(s => s.projReply);
  const { kind, name, folder, git, existing, path } = draft;
  const [error, setError] = useState("");
  const field = useRef<HTMLInputElement>(null);
  const usual = (kind === "plain" ? reply.default_parent_plain : reply.default_parent) || "Default projects folder";
  const submit = async () => {
    if (busy) return;
    const value = (existing ? path : name).trim();
    if (!value) { setError(existing ? "Choose a project folder." : "Give your project a name."); field.current?.focus(); return; }
    setBusy(true); setError("");
    try {
      const r = await api("/api/project", existing
        ? { action: "add", path: value, kind }
        : { action: "create", name: value, parent: folder.trim() || null, git: git && !!reply.git, kind });
      if (!r?.ok || !r.project?.path) { setError(r?.error || "Couldn't open the project. Try again."); return; }
      await complete(r.project);
    } catch { setError("Couldn't reach fridae. Check your connection and try again."); }
    finally { setBusy(false); }
  };
  const pick = async (add: boolean) => {
    if (busy) return;
    setBusy(true); setError("");
    try {
      const r = await api("/api/project", { action: "pick" });
      if (r?.path) { patch(add ? { path: r.path } : { folder: r.path }); }
      else if (r?.error) setError(r.error);
    } catch { setError("Couldn't open the folder picker. Try again."); }
    finally { setBusy(false); }
  };
  const enter = (e: KeyboardEvent) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); void submit(); } };
  return <>
    <div class="ob-body" id="ob-step-project">
      <h1 id="ob-title" tabIndex={-1}>Start a project</h1>
      <p>{existing ? "Use a folder you already have." : "Give your project a name and choose where to save it."}</p>
      <div class="ob-row">
        <span class="ob-grow">Project type</span>
        <Segmented label="Project type" value={kind} disabled={busy} onPick={kind => patch({ kind })}
          options={[{ value: "plain", label: "General" }, { value: "game", label: "Roblox game" }]} />
      </div>
      {existing ? <>
        <h2><label for="ob-path">{web ? "Project folder on this server" : "Project folder"}</label></h2>
        <div class="ob-paste">
          <input ref={field} class="field" id="ob-path" placeholder={web ? "/path/to/project" : "Folder path"} disabled={busy}
            value={path} onInput={e => patch({ path: e.currentTarget.value })} onKeyDown={enter} />
          {!web && <button class="pill" disabled={busy} onClick={() => pick(true)}>Choose folder</button>}
        </div>
      </> : <>
        <h2><label for="ob-name">Project name</label></h2>
        <input ref={field} class="field" type="text" id="ob-name" placeholder="My first project" autocomplete="off" disabled={busy}
          value={name} onInput={e => patch({ name: e.currentTarget.value })} onKeyDown={enter} />
        <h2><label for={web ? "ob-parent" : undefined}>{web ? "Save to this server" : "Save to"}</label></h2>
        {web ? <input class="field" id="ob-parent" value={folder} placeholder={usual} disabled={busy} onInput={e => patch({ folder: e.currentTarget.value })} onKeyDown={enter} />
          : <div class="ob-row"><span class="ob-grow ob-path" title={folder || usual}>{folder || usual}</span><button class="pill" disabled={busy} onClick={() => pick(false)}>Choose folder</button></div>}
        <div class="ob-row">
          <label class="ob-grow" for="ob-git">Track changes with Git{!reply.git && <small>Git wasn’t detected on this computer.</small>}</label>
          <Switch id="ob-git" on={!!reply.git && git} label="Track changes with Git" disabled={!reply.git || busy} onChange={git => patch({ git })} />
        </div>
      </>}
      <button class="ob-link ob-pair" disabled={busy} onClick={() => { patch({ existing: !existing }); setError(""); }}>
        {existing ? "Create a new project" : "Open an existing folder"}{Chevron}
      </button>
      {error && <p class="ob-issue" role="alert">{error}</p>}
    </div>
    <footer><Back back={back} busy={busy} /><button class="pill main" id="ob-submit" disabled={busy} onClick={submit}>{busy ? "Working…" : existing ? "Open project" : "Create project"}</button></footer>
  </>;
}

// One surface for fresh installs and About → First setup. Keep the step mounted
// while Settings is in front, including when a user is pairing another computer.
function Wizard({ preview }: { preview: boolean }) {
  const settings = useStore(s => s.settings.open || s.usageOpen || s.routinesOpen);
  const [step, go] = useState<Step>("ai"), [error, setError] = useState("");
  const [project, setProject] = useState(emptyProject);
  const [saving, setSaving] = useState(false), [leaving, setLeaving] = useState(false);
  const panel = useRef<HTMLDivElement>(null);
  useSheetFocus(panel, !settings);
  const index = ["ai", "workspace", "project"].indexOf(step);
  const finish = async (project?: any) => {
    if (leaving) return;
    setLeaving(true);
    try {
      if (project) await openCreatedProject(project);
      if (!preview) {
        const r = await api("/api/first-run", {});
        if (!r?.ok) throw new Error();
        await host.refresh();
      }
      store.set({ wizardPreview: false });
      if (project?.note) host.sayTop(project.note);
    } catch { setError("Couldn't finish setup. Try closing this window again."); }
    finally { setLeaving(false); }
  };
  useLayoutEffect(() => {
    if (settings) return;
    const root = panel.current;
    if (root) root.scrollTop = 0;
    root?.querySelector<HTMLElement>("#ob-title")?.focus({ preventScroll: true });
  }, [step, settings]);
  return (
    <div class="dlg-wrap setup-shade" hidden={settings} id={preview ? "ob-preview" : "ob-first"}>
      <div class="setup-sheet ob" ref={panel} tabIndex={-1} role="dialog" aria-modal="true" aria-labelledby="ob-title"
        onKeyDown={e => { if (e.key === "Escape" && !e.isComposing) { e.stopPropagation(); e.preventDefault(); if (leaving || saving) return; if (preview) void finish(); else if (step !== "ai") go(step === "project" ? "workspace" : "ai"); else panel.current?.querySelector<HTMLElement>("#ob-close")?.focus(); } }}>
        <header class="setup-header" data-drag>
          <SkylineArt />
          <Brand />
          <button id="ob-close" class="sf-close" aria-label={preview ? "Close setup" : "Skip setup and chat"} title={preview ? "Close setup" : "Skip setup and chat"} disabled={leaving || saving} onClick={() => finish()}>{X}</button>
          <div class="ob-steps" aria-live="polite">{[0, 1, 2].map(n => <i key={n} class={n <= index ? "on" : ""} />)}<span>Step {index + 1} of 3</span></div>
        </header>
        <div class="ob-stage" key={step}>
          {step === "ai" && <ProviderStep preview={preview} next={() => go("workspace")} />}
          {step === "workspace" && <Workspace next={() => go("project")} back={() => go("ai")} />}
          {step === "project" && <ProjectStep back={() => go("workspace")} complete={finish}
            draft={project} patch={change => setProject(prev => ({ ...prev, ...change }))}
            busy={saving || leaving} setBusy={setSaving} />}
        </div>
        {error && <p class="ob-issue" role="alert">{error}</p>}
      </div>
    </div>
  );
}

export function SetupWizard() {
  const first = useStore(s => !!s.status.first_run), preview = useStore(s => s.wizardPreview);
  return first || preview ? <Wizard preview={preview && !first} /> : null;
}
