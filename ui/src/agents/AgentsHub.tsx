/* Always-On Server Agents & Durable Task Queue sub-views.
   Shared identically by Desktop Fridae (controlling paired Linux servers via `machine`)
   and the Headless Linux Web UI (local host when `machine === ""`). */
import type { ComponentChildren } from "preact";
import { useEffect, useMemo, useState } from "preact/hooks";
import { aiName } from "../ai";
import { api } from "../api";
import { at, bare } from "../remote/route";
import { useStore } from "../store";
import { Group } from "../ui/Group";
import { Segmented } from "../ui/Segmented";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { fmtTokens } from "../util";
import "./agents.css";
import {
  activeTaskCountForAgent,
  agentStatusClass,
  agentStatusLabel,
  DEFAULT_AGENT_LIMITS,
  deriveAgentStatus,
  formatShortTime,
  formatSpan,
  isTaskActive,
  isTaskTerminal,
  postServerAgent,
  postTask,
  priorityLabel,
  priorityRank,
  qualifyId,
  taskStateClass,
  taskStateLabel,
  type ServerAgent,
  type ServerAgentLimits,
  type TaskItem,
  type VerifyMode,
  type WorktreeMode,
} from "./agents";
import { findDirectorAgent } from "./servers";
import { defaultModelFor, serverAis, serverModelsFor, useServerAiCatalog } from "./serverModels";
import { AG_ICONS as I, Banners, FormField, MetaItems, onEnter, shortPathName, useMachineProjects, usePending } from "./shared";

export type AgentsTabProps = {
  machine: string;
  agents: ServerAgent[];
  tasks: TaskItem[];
  loading?: boolean;
  limits?: ServerAgentLimits;
  onReload: () => void | Promise<void>;
  onOpenChat: (chatId: string) => void;
  onQuickQueueForAgent?: (agentId: string) => void;
  editorRequest?: { mode: "create" | "edit"; agent?: ServerAgent | null; onDone?: () => void } | null;
};

export type TaskQueueTabProps = {
  machine: string;
  agents: ServerAgent[];
  tasks: TaskItem[];
  loading?: boolean;
  onReload: () => void | Promise<void>;
  onOpenChat: (chatId: string) => void;
};

type AgentDraft = {
  id: string | null;
  name: string;
  role_summary: string;
  system_prompt: string;
  ai: string;
  account: string;
  model: string;
  effort: string;
  full_auto: boolean;
  projects: string[];
  skills: string[];
  worktree_mode: WorktreeMode;
  concurrency: number;
  daily_token_cap: number;
  max_run_minutes: number;
  max_consecutive_failures: number;
  notepad: Record<string, string>;
  reflections: string[];
};

type QueueFilter = "all" | "queued" | "active" | "blocked" | "done";

const EMPTY_AGENT_DRAFT = (): AgentDraft => ({
  id: null,
  name: "",
  role_summary: "",
  system_prompt: "",
  ai: "",
  account: "",
  model: "",
  effort: "",
  full_auto: true,
  projects: [],
  skills: [],
  worktree_mode: "per_task",
  concurrency: 1,
  daily_token_cap: 1_500_000,
  max_run_minutes: 30,
  max_consecutive_failures: 3,
  notepad: {},
  reflections: [],
});

function draftFromAgent(a: ServerAgent): AgentDraft {
  return {
    id: a.id,
    name: a.name || "",
    role_summary: a.role_summary || "",
    system_prompt: a.system_prompt || "",
    ai: a.ai || "",
    account: a.account === null || a.account === undefined ? "" : a.account === "" ? "__own__" : a.account,
    model: a.model || "",
    effort: a.effort || "",
    full_auto: a.full_auto !== false,
    projects: (a.projects || []).map((p) => bare(p)).filter(Boolean),
    skills: [...(a.skills || [])],
    worktree_mode: a.worktree_mode === "always" || a.worktree_mode === "off" ? a.worktree_mode : "per_task",
    concurrency: Math.min(4, Math.max(1, a.concurrency || 1)),
    daily_token_cap: Math.max(0, a.daily_token_cap ?? 0),
    max_run_minutes: Math.max(0, a.max_run_minutes ?? 30),
    max_consecutive_failures: Math.max(0, a.max_consecutive_failures ?? 3),
    notepad: { ...(a.notepad || {}) },
    reflections: [...(a.reflections || [])],
  };
}

const UTF8 = new TextEncoder();
const bytesOfNotepad = (np: Record<string, string>) =>
  Object.entries(np).reduce((acc, [k, v]) => acc + UTF8.encode(k).length + UTF8.encode(v).length, 0);

const TOKEN_CAP_OPTIONS: [number, string][] = [
  [0, "Unlimited"], [250_000, "250k tokens / day"], [500_000, "500k tokens / day"],
  [1_000_000, "1M tokens / day"], [1_500_000, "1.5M tokens / day"], [3_000_000, "3M tokens / day"],
  [5_000_000, "5M tokens / day"], [10_000_000, "10M tokens / day"],
];
const RUN_MINUTE_OPTIONS: [number, string][] = [
  [0, "No hard ceiling"], [10, "10 minutes"], [15, "15 minutes"], [20, "20 minutes"],
  [30, "30 minutes"], [45, "45 minutes"], [60, "60 minutes"], [120, "2 hours"],
];
const CB_OPTIONS: [number, string][] = [
  [0, "Off"], [2, "Trip after 2 failures"], [3, "Trip after 3 failures"],
  [5, "Trip after 5 failures"], [10, "Trip after 10 failures"],
];
const EFFORT_OPTIONS: [string, string][] = [
  ["", "Default effort"], ["low", "Low"], ["medium", "Medium"], ["high", "High"], ["max", "Max"],
];
const VERIFY_LABELS: Record<VerifyMode, string> = {
  none: "None", command: "Command", critic: "Critic", command_then_critic: "Command + Critic",
};
const WORKTREE_LABELS: Record<WorktreeMode, string> = {
  per_task: "Worktree: per task", always: "Worktree: always", off: "No worktree",
};

function DrawerSec(p: { label: ComponentChildren; extra?: ComponentChildren; children: ComponentChildren }) {
  return (
    <div class="tq-drawer-sec">
      <div class="tq-drawer-lbl">
        <span>{p.label}</span>
        {p.extra}
      </div>
      {p.children}
    </div>
  );
}

/* ============================================================================
   AgentsTab — Always-On Server Agents Fleet & Inline Editor
   ============================================================================ */

export function AgentsTab({
  machine, agents, tasks, loading, limits, onReload, onOpenChat, onQuickQueueForAgent, editorRequest,
}: AgentsTabProps) {
  const curProj = useStore((s) => s.curProj);
  const webMode = useStore((s) => !!s.status?.web_mode);
  const aiCatalog = useServerAiCatalog(machine);
  const machineProjects = useMachineProjects(machine);
  const { pending, run: runPending } = usePending();

  const effLimits = limits || DEFAULT_AGENT_LIMITS;
  const allowPathInput = webMode || !!machine;

  const defaultProject = useMemo(() => {
    const clean = curProj ? bare(curProj) : "";
    return clean && machineProjects.some((p) => p.path === clean) ? clean : "";
  }, [curProj, machineProjects]);

  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState<AgentDraft>(EMPTY_AGENT_DRAFT);
  const [availableSkills, setAvailableSkills] = useState<string[]>([]);
  const [skillInput, setSkillInput] = useState("");
  const [pathInput, setPathInput] = useState("");
  const [npKey, setNpKey] = useState("");
  const [npVal, setNpVal] = useState("");
  const [npErr, setNpErr] = useState("");
  const [npBusy, setNpBusy] = useState(false);
  const [refInput, setRefInput] = useState("");
  const [refErr, setRefErr] = useState("");
  const [refBusy, setRefBusy] = useState(false);
  const [formErr, setFormErr] = useState("");
  const [actionErr, setActionErr] = useState("");
  const [saving, setSaving] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);

  const patchDraft = (patch: Partial<AgentDraft>) => setDraft((d) => ({ ...d, ...patch }));

  useEffect(() => {
    setEditing(false);
    setActionErr("");
    setFormErr("");
    setConfirmDelete(false);
  }, [machine]);

  const openEditor = (next: AgentDraft) => {
    setDraft(next);
    setSkillInput("");
    setPathInput("");
    setNpKey("");
    setNpVal("");
    setNpErr("");
    setRefInput("");
    setRefErr("");
    setFormErr("");
    setConfirmDelete(false);
    setEditing(true);
  };

  const openNew = () => {
    const base = EMPTY_AGENT_DRAFT();
    if (defaultProject) base.projects = [defaultProject];
    openEditor(base);
  };

  const reqMode = editorRequest?.mode ?? null;
  const reqAgentId = editorRequest?.agent?.id ?? null;
  useEffect(() => {
    if (reqMode === "edit" && editorRequest?.agent) openEditor(draftFromAgent(editorRequest.agent));
    else if (reqMode === "create") openNew();
  }, [reqMode, reqAgentId]);

  const closeEditor = () => {
    setEditing(false);
    editorRequest?.onDone?.();
  };

  /* Load available skills on target machine while editing */
  useEffect(() => {
    if (!editing) return;
    let alive = true;
    const firstProj = draft.projects[0] || "";
    const qs = firstProj ? `?path=${encodeURIComponent(firstProj)}` : "";
    api(at(machine, "/api/skill-list") + qs).then(
      (r: any) => {
        if (!alive || !r || !Array.isArray(r.skills)) return;
        setAvailableSkills(r.skills.map((x: any) => (typeof x === "string" ? x : x && (x.id || x.name))).filter(Boolean));
      },
      () => {}
    );
    return () => { alive = false; };
  }, [editing, machine, draft.projects.join("|")]);

  const runAgentAction = (id: string, fn: () => Promise<{ ok?: boolean; error?: string } | null>) =>
    runPending(id, async () => {
      setActionErr("");
      try {
        const r = await fn();
        if (r && r.ok === false) setActionErr(r.error || "Action failed.");
        else await onReload();
      } catch {
        setActionErr("Could not reach server.");
      }
    });

  const handleOpenAgentChat = (agent: ServerAgent) =>
    runPending(agent.id, async () => {
      setActionErr("");
      const r = await postServerAgent(machine, { action: "chat_open", id: agent.id });
      const rawChatId = r.ok ? r.chat_id || agent.standing_chat_id || agent.chat_id || agent.last_chat_id : null;
      if (rawChatId) onOpenChat(qualifyId(machine, rawChatId));
      else setActionErr(r.error || "Could not open agent chat.");
    });

  const toggleItem = (field: "projects" | "skills", raw: string) => {
    const clean = field === "projects" ? bare(raw).trim() : raw;
    if (!clean) return;
    setDraft((d) => ({
      ...d,
      [field]: d[field].includes(clean) ? d[field].filter((x) => x !== clean) : [...d[field], clean],
    }));
  };

  const addServerPath = () => {
    const clean = bare(pathInput).trim();
    if (clean && !draft.projects.includes(clean)) patchDraft({ projects: [...draft.projects, clean] });
    setPathInput("");
  };

  const addSkillTag = () => {
    const clean = skillInput.trim().replace(/^\/+/, "");
    if (clean && !draft.skills.includes(clean)) patchDraft({ skills: [...draft.skills, clean] });
    setSkillInput("");
  };

  const mutateDraftMemory = async (opts: {
    setBusy: (b: boolean) => void;
    setErr: (s: string) => void;
    payload: Record<string, unknown>;
    fallbackErr: string;
    applyLocal: (agent?: ServerAgent) => void;
    after?: () => void;
  }) => {
    opts.setErr("");
    if (!draft.id) {
      opts.applyLocal();
      opts.after?.();
      return;
    }
    opts.setBusy(true);
    try {
      const r = await postServerAgent(machine, { ...opts.payload, id: draft.id });
      if (!r.ok) { opts.setErr(r.error || opts.fallbackErr); return; }
      opts.applyLocal(r.agent);
      opts.after?.();
      void onReload();
    } finally {
      opts.setBusy(false);
    }
  };

  const handleNotepadSet = async () => {
    const k = npKey.trim();
    if (!k) return setNpErr("Enter a key name.");
    if (k.length > 80 || /[\r\n]/.test(k)) return setNpErr("Key must be 1 to 80 single-line characters.");
    if (UTF8.encode(npVal).length > effLimits.max_notepad_value_bytes) {
      return setNpErr(`Each value can hold at most ${Math.round(effLimits.max_notepad_value_bytes / 1024)} KB.`);
    }
    const next = { ...draft.notepad, [k]: npVal };
    if (Object.keys(next).length > effLimits.max_notepad_keys) {
      return setNpErr(`Notepad allows at most ${effLimits.max_notepad_keys} keys.`);
    }
    if (bytesOfNotepad(next) > effLimits.max_notepad_total_bytes) {
      return setNpErr(`Notepad exceeds the ${Math.round(effLimits.max_notepad_total_bytes / 1024)} KB limit.`);
    }
    await mutateDraftMemory({
      setBusy: setNpBusy,
      setErr: setNpErr,
      payload: { action: "notepad_set", key: k, value: npVal },
      fallbackErr: "Could not update notepad.",
      applyLocal: (ag) => setDraft((d) => ({ ...d, notepad: ag?.notepad ? { ...ag.notepad } : { ...d.notepad, [k]: npVal } })),
      after: () => { setNpKey(""); setNpVal(""); },
    });
  };

  const handleNotepadDelete = (k: string) =>
    mutateDraftMemory({
      setBusy: setNpBusy,
      setErr: setNpErr,
      payload: { action: "notepad_delete", key: k },
      fallbackErr: "Could not delete notepad key.",
      applyLocal: (ag) => setDraft((d) => {
        const next = { ...d.notepad };
        delete next[k];
        return { ...d, notepad: ag?.notepad ? { ...ag.notepad } : next };
      }),
    });

  const handleReflectionAdd = async () => {
    const text = refInput.trim();
    if (!text) return;
    if (draft.reflections.length >= effLimits.max_reflections) {
      return setRefErr(`At most ${effLimits.max_reflections} reflections are allowed per agent.`);
    }
    await mutateDraftMemory({
      setBusy: setRefBusy,
      setErr: setRefErr,
      payload: { action: "reflection_add", text },
      fallbackErr: "Could not add reflection.",
      applyLocal: (ag) => setDraft((d) => ({ ...d, reflections: ag?.reflections ? [...ag.reflections] : [...d.reflections, text] })),
      after: () => setRefInput(""),
    });
  };

  const handleReflectionRemove = (index: number) =>
    mutateDraftMemory({
      setBusy: setRefBusy,
      setErr: setRefErr,
      payload: { action: "reflection_remove", index },
      fallbackErr: "Could not remove reflection.",
      applyLocal: (ag) => setDraft((d) => ({
        ...d,
        reflections: ag?.reflections ? [...ag.reflections] : d.reflections.filter((_, i) => i !== index),
      })),
    });

  const handleSave = async (e: Event) => {
    e.preventDefault();
    if (!draft.name.trim()) return setFormErr("Give this agent a name.");
    if (!draft.system_prompt.trim()) return setFormErr("Write standing instructions or a persona for this agent.");

    setSaving(true);
    setFormErr("");
    try {
      const payload: Record<string, unknown> = {
        action: draft.id ? "update" : "create",
        ...(draft.id ? { id: draft.id } : {}),
        name: draft.name.trim(),
        role_summary: draft.role_summary.trim(),
        system_prompt: draft.system_prompt.trim(),
        ai: draft.ai || null,
        account: draft.account === "" ? null : draft.account === "__own__" ? "" : draft.account,
        model: draft.model.trim() || null,
        effort: draft.effort || null,
        full_auto: draft.full_auto,
        projects: draft.projects.map((p) => bare(p)),
        skills: draft.skills,
        worktree_mode: draft.worktree_mode,
        concurrency: Math.min(4, Math.max(1, draft.concurrency || 1)),
        daily_token_cap: Math.max(0, draft.daily_token_cap || 0),
        max_run_minutes: Math.max(0, draft.max_run_minutes || 0),
        max_consecutive_failures: Math.max(0, draft.max_consecutive_failures || 0),
      };

      const res = await postServerAgent(machine, payload);
      if (!res.ok) { setFormErr(res.error || "Could not save agent."); return; }

      /* Persist any draft notepad/reflections created alongside a brand-new agent */
      const newId = !draft.id ? res.agent?.id : null;
      if (newId) {
        for (const [k, v] of Object.entries(draft.notepad)) {
          await postServerAgent(machine, { action: "notepad_set", id: newId, key: k, value: v });
        }
        for (const text of draft.reflections) {
          await postServerAgent(machine, { action: "reflection_add", id: newId, text });
        }
      }
      await onReload();
      closeEditor();
    } finally {
      setSaving(false);
    }
  };

  const handleDelete = async () => {
    if (!draft.id) return;
    setSaving(true);
    setFormErr("");
    try {
      const res = await postServerAgent(machine, { action: "delete", id: draft.id });
      if (!res.ok) { setFormErr(res.error || "Could not delete agent."); setConfirmDelete(false); return; }
      await onReload();
      closeEditor();
    } finally {
      setSaving(false);
    }
  };

  const directorAgent = findDirectorAgent(agents);
  const orderedAgents = useMemo(
    () => (directorAgent ? [directorAgent, ...agents.filter((a) => a.id !== directorAgent.id)] : agents),
    [agents, directorAgent]
  );

  /* ---- Editor View ---- */
  if (editing) {
    const skillOptions = [...new Set([...availableSkills, ...draft.skills])].sort((a, b) => a.localeCompare(b));
    const customPaths = draft.projects.filter((p) => !machineProjects.some((mp) => mp.path === p));
    const noteBytes = bytesOfNotepad(draft.notepad);
    const noteMaxKb = Math.max(1, Math.round(effLimits.max_notepad_total_bytes / 1024));
    const editAis = serverAis(aiCatalog);
    const editEffectiveAi = draft.ai || aiCatalog?.defaultAi || "claude";
    const editModels = serverModelsFor(aiCatalog, editEffectiveAi);
    const editDefaultModel = defaultModelFor(aiCatalog, editEffectiveAi);
    const hasCustomModel = !!draft.model && !editModels.some(([id]) => id === draft.model);
    const rawAi = aiCatalog?.rawAi || {};
    const signIn = rawAi.sign_in || {};
    const readyAccts = (((rawAi.accounts || {})[editEffectiveAi] || {}).accounts || []).filter((a: any) => a.ready);
    const showAcct = readyAccts.length > 0 || (draft.account !== "" && draft.account !== "__own__");
    const hasTokenPreset = TOKEN_CAP_OPTIONS.some(([v]) => v === draft.daily_token_cap);
    const hasRunPreset = RUN_MINUTE_OPTIONS.some(([v]) => v === draft.max_run_minutes);
    const hasCbPreset = CB_OPTIONS.some(([v]) => v === draft.max_consecutive_failures);

    return (
      <form class="ag-form" onSubmit={handleSave}>
        <div class="ag-head">
          <div class="st-title">
            <h1>{draft.id ? `Edit ${draft.name || "agent"}` : "New persistent agent"}</h1>
            <p>Configure standing instructions, bound repositories, execution guardrails, persistent notepad, and learned reflections.</p>
          </div>
          <div class="ag-head-acts">
            <button type="button" class="pill sm quiet" onClick={closeEditor}>
              {I.back}<span>{editorRequest ? "Close" : "Back to agents"}</span>
            </button>
          </div>
        </div>

        <Banners err={formErr} />

        <Group title="Identity & Standing Persona" bare>
          <div class="sg ag-fields">
            <FormField id="ag-name" label="Name">
              <input id="ag-name" type="text" class="field" placeholder="QA & Test Watcher" value={draft.name}
                onInput={(e) => patchDraft({ name: (e.target as HTMLInputElement).value })} />
            </FormField>
            <FormField id="ag-role" label="Role summary">
              <input id="ag-role" type="text" class="field" placeholder="One-line summary of what this agent owns" value={draft.role_summary}
                onInput={(e) => patchDraft({ role_summary: (e.target as HTMLInputElement).value })} />
            </FormField>
            <FormField id="ag-sys" label="Standing persona & instructions">
              <textarea id="ag-sys" class="field ag-textarea" rows={5}
                placeholder="Describe how this agent investigates tasks, verifies edits, uses its notepad, and reports results..."
                value={draft.system_prompt}
                onInput={(e) => patchDraft({ system_prompt: (e.target as HTMLTextAreaElement).value })} />
            </FormField>
          </div>
        </Group>

        <Group title="Bound Projects" bare>
          <div class="sg ag-fields">
            <p class="ag-hint">Select repositories this agent is scoped to work in, or leave empty to let it claim tasks for any project on this host.</p>
            {machineProjects.length > 0 && (
              <div class="ag-chips">
                {machineProjects.map((p) => {
                  const on = draft.projects.includes(p.path);
                  return (
                    <button type="button" key={p.path} class={"ag-chip" + (on ? " on" : "")} title={p.path}
                      aria-pressed={on ? "true" : "false"} onClick={() => toggleItem("projects", p.path)}>
                      {p.name}
                    </button>
                  );
                })}
              </div>
            )}
            {customPaths.length > 0 && (
              <div class="ag-chips">
                {customPaths.map((p) => (
                  <button type="button" key={p} class="ag-chip on" title={p} onClick={() => toggleItem("projects", p)}>
                    <span class="ag-mono-in">{p}</span>
                    <span class="ag-chip-x" aria-hidden="true">×</span>
                  </button>
                ))}
              </div>
            )}
            {(allowPathInput || machineProjects.length === 0) && (
              <FormField id="ag-path-in" label={allowPathInput ? "Server folder path" : "Project folder path"}>
                <div class="ag-add-inline">
                  <input id="ag-path-in" type="text" class="field ag-mono-in" placeholder="/srv/projects/my-app"
                    value={pathInput} onInput={(e) => setPathInput((e.target as HTMLInputElement).value)} onKeyDown={onEnter(addServerPath)} />
                  <button type="button" class="pill sm" onClick={addServerPath}>Add path</button>
                </div>
              </FormField>
            )}
          </div>
        </Group>

        <Group title="AI, Skills & Execution">
          <SettingsRow
            labelFor="ag-ai"
            title="AI & model"
            desc="Choose which AI provider, model, and thinking effort this agent uses everywhere (chat, @director, Telegram, and jobs)."
            ctlCls="ag-ai-ctl"
            ctl={
              <>
                <select id="ag-ai" class="r-sel ag-select-sm" value={draft.ai}
                  onChange={(e) => patchDraft({ ai: (e.target as HTMLSelectElement).value, account: "", model: "" })}>
                  <option value="">Default ({aiName(aiCatalog?.defaultAi || "claude")})</option>
                  {editAis.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
                </select>
                <select id="ag-model" class="r-sel ag-model-sel" aria-label="Model" value={draft.model}
                  onChange={(e) => patchDraft({ model: (e.target as HTMLSelectElement).value })}>
                  <option value="">{editDefaultModel.label ? `Default (${editDefaultModel.label})` : "Default model"}</option>
                  {editModels.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
                  {hasCustomModel && <option value={draft.model}>{draft.model}</option>}
                </select>
                <select class="r-sel ag-select-xs" aria-label="Reasoning effort" value={draft.effort}
                  onChange={(e) => patchDraft({ effort: (e.target as HTMLSelectElement).value })}>
                  {EFFORT_OPTIONS.map(([v, label]) => <option key={v} value={v}>{label}</option>)}
                </select>
                {showAcct && (
                  <select class="r-sel ag-select-sm" aria-label="Account" value={draft.account}
                    onChange={(e) => patchDraft({ account: (e.target as HTMLSelectElement).value })}>
                    <option value="">Auto (best available)</option>
                    <option value="__own__">{"Account 1" + (signIn[editEffectiveAi]?.who ? ` · ${signIn[editEffectiveAi].who}` : "")}</option>
                    {readyAccts.map((a: any) => (
                      <option key={a.name} value={a.name}>
                        {`Account ${a.n}` + (signIn[a.id]?.who ? ` · ${signIn[a.id].who}` : "") + (a.used ? " · Out of usage" : "")}
                      </option>
                    ))}
                  </select>
                )}
              </>
            }
          />
          <SettingsRow
            labelFor="ag-full-auto"
            title="Full auto"
            desc="Allow this agent to execute tools and commands unattended while working queued tasks."
            ctl={<Switch id="ag-full-auto" on={draft.full_auto} onChange={(full_auto) => patchDraft({ full_auto })} />}
          />
          <SettingsRow
            title="Worktree isolation"
            desc="Isolate task edits in git worktrees so the agent never mutates your primary checkout."
            ctl={
              <Segmented<WorktreeMode> label="Worktree mode" pressed value={draft.worktree_mode}
                onPick={(worktree_mode) => patchDraft({ worktree_mode })}
                options={[{ value: "per_task", label: "Per task" }, { value: "always", label: "Always" }, { value: "off", label: "Off" }]} />
            }
          />
          <SettingsRow
            title="Concurrency"
            desc="Maximum simultaneous tasks this agent can claim at once."
            ctl={
              <Segmented<number> label="Concurrency limit" pressed value={draft.concurrency}
                onPick={(concurrency) => patchDraft({ concurrency })}
                options={[1, 2, 3, 4].map((n) => ({ value: n, label: String(n) }))} />
            }
          />
          <div class="sr">
            <div class="ag-field">
              <div class="ag-field-head">
                <h3>Attached skills</h3>
                <span class="ag-hint">Loaded into every task claimed by this agent.</span>
              </div>
              {skillOptions.length > 0 && (
                <div class="ag-chips">
                  {skillOptions.slice(0, 24).map((name) => {
                    const on = draft.skills.includes(name);
                    return (
                      <button type="button" key={name} class={"ag-chip" + (on ? " on" : "")}
                        aria-pressed={on ? "true" : "false"} onClick={() => toggleItem("skills", name)}>
                        /{name}
                      </button>
                    );
                  })}
                </div>
              )}
              <div class="ag-add-inline">
                <input type="text" class="field" aria-label="Attach skill by name" placeholder="Attach skill by name (e.g. workflow)…"
                  value={skillInput} onInput={(e) => setSkillInput((e.target as HTMLInputElement).value)} onKeyDown={onEnter(addSkillTag)} />
                <button type="button" class="pill sm" onClick={addSkillTag}>Attach</button>
              </div>
            </div>
          </div>
        </Group>

        <Group title="Budgets & Guardrails">
          <SettingsRow
            labelFor="ag-tokcap"
            title="Daily token cap"
            desc="Pause claiming new tasks once this agent reaches its daily token ceiling. Set 0 for unlimited."
            ctl={
              <>
                <select id="ag-tokcap" class="r-sel ag-select-sm"
                  value={hasTokenPreset ? String(draft.daily_token_cap) : "custom"}
                  onChange={(e) => {
                    const v = (e.target as HTMLSelectElement).value;
                    if (v !== "custom") patchDraft({ daily_token_cap: parseInt(v, 10) || 0 });
                  }}>
                  {TOKEN_CAP_OPTIONS.map(([v, label]) => <option key={v} value={String(v)}>{label}</option>)}
                  {!hasTokenPreset && <option value="custom">{fmtTokens(draft.daily_token_cap)} tokens / day</option>}
                </select>
                <input type="number" min={0} step={50000} class="field ag-num-in" aria-label="Custom daily token cap"
                  value={draft.daily_token_cap}
                  onInput={(e) => patchDraft({ daily_token_cap: Math.max(0, parseInt((e.target as HTMLInputElement).value, 10) || 0) })} />
              </>
            }
          />
          <SettingsRow
            labelFor="ag-maxmin"
            title="Max run minutes"
            desc="Time ceiling per task execution before the agent checkpoints and stops."
            ctl={
              <select id="ag-maxmin" class="r-sel ag-select-sm" value={String(draft.max_run_minutes)}
                onChange={(e) => patchDraft({ max_run_minutes: parseInt((e.target as HTMLSelectElement).value, 10) || 0 })}>
                {RUN_MINUTE_OPTIONS.map(([v, label]) => <option key={v} value={String(v)}>{label}</option>)}
                {!hasRunPreset && <option value={String(draft.max_run_minutes)}>{draft.max_run_minutes} minutes</option>}
              </select>
            }
          />
          <SettingsRow
            labelFor="ag-cb"
            title="Circuit breaker threshold"
            desc="Automatically trip the circuit breaker and pause after repeated consecutive task failures."
            ctl={
              <select id="ag-cb" class="r-sel ag-select-sm" value={String(draft.max_consecutive_failures)}
                onChange={(e) => patchDraft({ max_consecutive_failures: parseInt((e.target as HTMLSelectElement).value, 10) || 0 })}>
                {CB_OPTIONS.map(([v, label]) => <option key={v} value={String(v)}>{label}</option>)}
                {!hasCbPreset && <option value={String(draft.max_consecutive_failures)}>Trip after {draft.max_consecutive_failures} failures</option>}
              </select>
            }
          />
        </Group>

        <Group title={`Persistent Notepad (${Object.keys(draft.notepad).length}/${effLimits.max_notepad_keys} keys · ${Math.ceil(noteBytes / 1024)}/${noteMaxKb} KB)`} bare>
          <div class="sg ag-fields">
            <p class="ag-hint">Durable key-value memory carried across tasks and restarts. Click any key to edit its value.</p>
            {Object.entries(draft.notepad).length > 0 && (
              <div class="ag-np-list">
                {Object.entries(draft.notepad).map(([k, v]) => (
                  <div class="ag-np-row" key={k}>
                    <button type="button" class="ag-np-key" title={`Edit ${k}`}
                      onClick={() => { setNpKey(k); setNpVal(v); setNpErr(""); }}>{k}</button>
                    <span class="ag-np-val">{v}</span>
                    <button type="button" class="ag-link-btn danger" disabled={npBusy}
                      aria-label={`Remove notepad entry ${k}`} onClick={() => void handleNotepadDelete(k)}>Remove</button>
                  </div>
                ))}
              </div>
            )}
            {npErr && <p class="ag-card-err">{npErr}</p>}
            <div class="ag-np-add">
              <input type="text" class="field ag-mono-in" aria-label="Notepad key" placeholder="Key (e.g. test_cmd)"
                value={npKey} onInput={(e) => setNpKey((e.target as HTMLInputElement).value)} onKeyDown={onEnter(() => void handleNotepadSet())} />
              <input type="text" class="field" aria-label="Notepad value" placeholder="Value"
                value={npVal} onInput={(e) => setNpVal((e.target as HTMLInputElement).value)} onKeyDown={onEnter(() => void handleNotepadSet())} />
              <button type="button" class="pill sm" disabled={npBusy} onClick={() => void handleNotepadSet()}>
                {draft.notepad[npKey.trim()] !== undefined && npKey.trim() ? "Update" : "Add"}
              </button>
            </div>
          </div>
        </Group>

        <Group title={`Dialectic Reflections (${draft.reflections.length}/${effLimits.max_reflections})`} bare>
          <div class="sg ag-fields">
            <p class="ag-hint">Learned working-style rules and post-mortem takeaways injected into this agent's standing context.</p>
            {draft.reflections.length > 0 && (
              <div class="ag-ref-list">
                {draft.reflections.map((text, idx) => (
                  <div class="ag-ref-row" key={`${idx}-${text.slice(0, 24)}`}>
                    <span class="ag-ref-num">{String(idx + 1).padStart(2, "0")}</span>
                    <span class="ag-ref-txt">{text}</span>
                    <button type="button" class="ag-link-btn danger" disabled={refBusy}
                      aria-label={`Remove reflection ${idx + 1}`} onClick={() => void handleReflectionRemove(idx)}>Remove</button>
                  </div>
                ))}
              </div>
            )}
            {refErr && <p class="ag-card-err">{refErr}</p>}
            <div class="ag-add-inline">
              <input type="text" class="field" aria-label="New reflection rule"
                placeholder="Add a learned rule (e.g. Always run type checks before merging)…"
                value={refInput} onInput={(e) => setRefInput((e.target as HTMLInputElement).value)} onKeyDown={onEnter(() => void handleReflectionAdd())} />
              <button type="button" class="pill sm" disabled={refBusy || !refInput.trim()} onClick={() => void handleReflectionAdd()}>Add rule</button>
            </div>
          </div>
        </Group>

        <div class="ag-form-foot">
          {draft.id && !confirmDelete && (
            <button type="button" class="pill ag-danger-btn" onClick={() => setConfirmDelete(true)}>Delete</button>
          )}
          {draft.id && confirmDelete && (
            <div class="ag-confirm-del">
              <span>Delete this agent?</span>
              <button type="button" class="pill ag-danger-btn" disabled={saving} onClick={() => void handleDelete()}>Confirm delete</button>
              <button type="button" class="pill sm" onClick={() => setConfirmDelete(false)}>Keep</button>
            </div>
          )}
          <span class="grow"></span>
          <button type="button" class="pill" onClick={closeEditor}>Cancel</button>
          <button type="submit" class="pill main" disabled={saving}>
            {saving ? "Saving…" : draft.id ? "Save changes" : "Create agent"}
          </button>
        </div>
      </form>
    );
  }

  /* ---- Fleet List View ---- */
  return (
    <div class="ag-wrap">
      <div class="ag-head">
        <div class="st-title">
          <h2>Autonomous Agents &amp; Bots</h2>
          <p>Director and specialist bots on this server. Ask Director in chat to spawn or update bots, or inspect notepads and reflections here.</p>
        </div>
        <div class="ag-head-acts">
          <button type="button" class="pill sm quiet" disabled={loading} onClick={() => void onReload()}>
            {I.refresh}<span>{loading ? "Refreshing…" : "Refresh"}</span>
          </button>
          <button type="button" class="pill sm quiet" onClick={openNew}>
            {I.plus}<span>Spawn bot manually</span>
          </button>
        </div>
      </div>

      <Banners err={actionErr} />

      {loading && agents.length === 0 ? (
        <div class="ag-empty"><p>Loading server agents…</p></div>
      ) : agents.length === 0 ? (
        <section class="ag-empty">
          <p>Director initializes automatically on your first message above — or spawn a specialist bot manually.</p>
          <div class="ag-empty-acts">
            <button type="button" class="pill sm quiet" onClick={openNew}>{I.plus}<span>Spawn bot manually</span></button>
          </div>
        </section>
      ) : (
        <div class="ag-list">
          {orderedAgents.map((agent) => {
            const st = deriveAgentStatus(agent, tasks);
            const cls = agentStatusClass(st);
            const busy = !!pending[agent.id];
            const activeCount = activeTaskCountForAgent(agent, tasks);
            const completed = agent.tasks_done ?? agent.completed_tasks ?? 0;
            const failed = agent.tasks_failed ?? agent.failed_tasks ?? 0;
            const notesCount = Object.keys(agent.notepad || {}).length;
            const refsCount = (agent.reflections || []).length;
            const boundProjects = (agent.projects || []).map((p) => bare(p)).filter(Boolean);
            const isPaused = st === "paused";
            const isTripped = st === "circuit_open";
            const isDir = !!(directorAgent && agent.id === directorAgent.id);

            return (
              <article class={"ag-card" + (isPaused ? " is-paused" : "")} key={agent.id}>
                <div class="ag-card-top">
                  <div class="ag-card-title">
                    <span class={"ag-dot " + cls} aria-hidden="true"></span>
                    <h3>{agent.name}</h3>
                    {isDir && <span class="ag-chip-meta is-accent">Lead</span>}
                    <span class={"ag-badge " + cls}>{agentStatusLabel(st)}</span>
                    {activeCount > 0 && (
                      <span class="ag-chip-meta is-accent">{activeCount} active {activeCount === 1 ? "job" : "jobs"}</span>
                    )}
                    <span class="ag-chip-meta">
                      {agent.ai ? aiName(agent.ai) : "Default AI"}
                      {agent.model ? ` · ${agent.model}` : ""}
                      {agent.effort ? ` (${agent.effort})` : ""}
                    </span>
                    <span class="ag-chip-meta">{WORKTREE_LABELS[agent.worktree_mode || "per_task"]}</span>
                    {isTripped && (agent.consecutive_failures || 0) > 0 && (
                      <span class="ag-chip-meta is-bad">
                        Failures {agent.consecutive_failures}/{agent.max_consecutive_failures || agent.consecutive_failures}
                      </span>
                    )}
                  </div>

                  <div class="ag-card-acts">
                    {isTripped && (
                      <button type="button" class="pill sm main" disabled={busy}
                        onClick={() => void runAgentAction(agent.id, () => postServerAgent(machine, { action: "reset_circuit", id: agent.id }))}>
                        Reset circuit
                      </button>
                    )}
                    {onQuickQueueForAgent && (
                      <button type="button" class="pill sm" disabled={busy} onClick={() => onQuickQueueForAgent(agent.id)}>
                        {I.plus}<span>Queue job</span>
                      </button>
                    )}
                    <button type="button" class="pill sm" disabled={busy} onClick={() => void handleOpenAgentChat(agent)}>
                      {I.chat}<span>Open chat</span>
                    </button>
                    <button type="button" class="pill sm" disabled={busy}
                      onClick={() => void runAgentAction(agent.id, () => postServerAgent(machine, { action: isPaused ? "resume" : "pause", id: agent.id }))}>
                      {isPaused ? "Resume" : "Pause"}
                    </button>
                    <button type="button" class="pill sm" onClick={() => openEditor(draftFromAgent(agent))}>Edit</button>
                  </div>
                </div>

                {agent.role_summary && <p class="ag-card-role">{agent.role_summary}</p>}

                <div class="ag-card-meta">
                  <MetaItems
                    sepCls="ag-sep-dot"
                    items={[
                      boundProjects.length > 0
                        ? <span title={boundProjects.join(", ")}>{boundProjects.map((p) => shortPathName(p, machineProjects)).join(", ")}</span>
                        : <span>Any project</span>,
                      <span>{completed} done</span>,
                      failed > 0 && <span>{failed} failed</span>,
                      <span>Concurrency {agent.concurrency || 1}</span>,
                      agent.daily_token_cap > 0 && <span>{fmtTokens(agent.tokens_today || 0)}/{fmtTokens(agent.daily_token_cap)} tokens today</span>,
                      notesCount > 0 && <span>{notesCount} note{notesCount === 1 ? "" : "s"}</span>,
                      refsCount > 0 && <span>{refsCount} reflection{refsCount === 1 ? "" : "s"}</span>,
                    ]}
                  />
                </div>

                {agent.last_error && <p class="ag-card-err">{agent.last_error}</p>}
              </article>
            );
          })}
        </div>
      )}
    </div>
  );
}

/* ============================================================================
   TaskQueueTab — View-only Durable Task Queue & Detail Drawer
   ============================================================================ */

export function TaskQueueTab({ machine, agents, tasks, loading, onReload, onOpenChat }: TaskQueueTabProps) {
  const machineProjects = useMachineProjects(machine);
  const { pending, run: runPending } = usePending();
  const [filter, setFilter] = useState<QueueFilter>("all");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [actionErr, setActionErr] = useState("");
  const [actionNotice, setActionNotice] = useState("");

  useEffect(() => {
    setSelectedId(null);
    setActionErr("");
    setActionNotice("");
  }, [machine]);

  const agentById = useMemo(() => new Map(agents.map((a) => [a.id, a])), [agents]);
  const taskById = useMemo(() => new Map(tasks.map((t) => [t.id, t])), [tasks]);

  const counts = useMemo(() => {
    let queued = 0, active = 0, blocked = 0, done = 0;
    for (const t of tasks) {
      if (t.state === "queued") queued++;
      else if (isTaskActive(t.state)) active++;
      else if (t.state === "blocked") blocked++;
      else done++;
    }
    return { all: tasks.length, queued, active, blocked, done };
  }, [tasks]);

  const filteredTasks = useMemo(() => {
    const list = tasks.filter((t) =>
      filter === "all" ? true
      : filter === "queued" ? t.state === "queued"
      : filter === "active" ? isTaskActive(t.state)
      : filter === "blocked" ? t.state === "blocked"
      : isTaskTerminal(t.state)
    );
    const bucket = (s: TaskItem["state"]) => (isTaskActive(s) ? 0 : s === "queued" ? 1 : s === "blocked" ? 2 : 3);
    return [...list].sort((a, b) => {
      const ba = bucket(a.state), bb = bucket(b.state);
      if (ba !== bb) return ba - bb;
      if (ba === 1) {
        const pd = priorityRank(a.priority) - priorityRank(b.priority);
        if (pd !== 0) return pd;
      }
      return (b.updated_at || b.created_at || 0) - (a.updated_at || a.created_at || 0);
    });
  }, [tasks, filter]);

  const runTaskAction = (
    id: string,
    action: "cancel" | "retry" | "requeue" | "delete" | "merge_worktree" | "discard_worktree",
    successMsg?: string
  ) =>
    runPending(id, async () => {
      setActionErr("");
      setActionNotice("");
      const r = await postTask(machine, { action, id });
      if (!r.ok) {
        setActionErr(r.error || `Could not ${action.replace("_", " ")} task.`);
        return;
      }
      if (action === "delete" && selectedId === id) setSelectedId(null);
      if (successMsg) setActionNotice(successMsg);
      await onReload();
    });

  const filterTabs: [QueueFilter, string, number][] = [
    ["all", "All", counts.all], ["queued", "Queued", counts.queued],
    ["active", "Active", counts.active], ["blocked", "Blocked", counts.blocked], ["done", "Done", counts.done],
  ];

  return (
    <div class="tq-wrap">
      <Banners err={actionErr} ok={actionNotice} />

      {tasks.length > 0 && (
        <div class="tq-bar">
          <div class="tq-filters" role="group" aria-label="Filter jobs by status">
            {filterTabs.map(([key, label, n]) => (
              <button type="button" key={key} class={"tq-filter-btn" + (filter === key ? " on" : "")}
                aria-pressed={filter === key ? "true" : "false"} onClick={() => setFilter(key)}>
                <span>{label}</span>
                <span class="tq-filter-n">{n}</span>
              </button>
            ))}
          </div>
        </div>
      )}

      {loading && tasks.length === 0 ? (
        <p class="tq-empty">Loading…</p>
      ) : tasks.length === 0 ? (
        <p class="tq-empty">No jobs. Ask Director.</p>
      ) : filteredTasks.length === 0 ? (
        <p class="tq-empty">No matching jobs.</p>
      ) : (
        <div class="sg tq-list">
          {filteredTasks.map((task) => {
            const open = selectedId === task.id;
            const busy = !!pending[task.id];
            const stateCls = taskStateClass(task.state);
            const assignedId = task.claimed_by || task.agent_id || "";
            const assignedAgent = assignedId ? agentById.get(assignedId) : null;
            const deps = task.depends_on || [];
            const depTitles = deps.map((d) => taskById.get(d)?.title || d).join(", ");
            const canCancel = !isTaskTerminal(task.state);
            const canRetry = task.state === "failed" || task.state === "cancelled";
            const canRequeue = task.state === "blocked";
            const canDelete = isTaskTerminal(task.state);
            const dur = formatSpan(task.started_at, task.finished_at);
            const worktreePending = !!task.worktree_branch && !task.worktree_merged && !task.worktree_discarded;
            const prio = task.priority || "normal";

            return (
              <div class={"tq-item" + (open ? " open" : "")} key={task.id}>
                <div class="tq-row">
                  <div class="tq-row-main">
                    <div class="tq-row-head">
                      <span class={`tq-prio-dot is-${prio}`} title={`Priority: ${priorityLabel(prio)}`} aria-label={`Priority ${priorityLabel(prio)}`} />
                      <button type="button" class="tq-row-title" aria-expanded={open ? "true" : "false"}
                        onClick={() => setSelectedId(open ? null : task.id)}>
                        {task.title}
                      </button>
                      <span class={"ag-badge " + stateCls}>{taskStateLabel(task)}</span>
                      <span class="ag-chip-meta">{assignedAgent ? assignedAgent.name : assignedId || "Any agent"}</span>
                      {deps.length > 0 && <span class="ag-chip-meta is-warn" title={`Depends on: ${depTitles}`}>Depends on {deps.length}</span>}
                      {task.worktree_branch && (
                        <span class={"ag-chip-meta is-mono" + (task.worktree_merged ? " is-ok" : "")} title={task.worktree_branch}>
                          {I.branch}<span>{task.worktree_branch}</span>
                        </span>
                      )}
                    </div>

                    <div class="tq-row-meta">
                      <MetaItems
                        sepCls="ag-sep-dot"
                        items={[
                          <span>{priorityLabel(prio)}</span>,
                          task.project && <span title={task.project}>{shortPathName(task.project, machineProjects)}</span>,
                          task.verify_mode && task.verify_mode !== "none" && <span>Verify: {VERIFY_LABELS[task.verify_mode]}</span>,
                          !!task.created_at && <span>{formatShortTime(task.created_at)}</span>,
                          dur && <span>{dur}</span>,
                        ]}
                      />
                    </div>
                  </div>

                  <div class="tq-row-acts">
                    {task.chat_id && (
                      <button type="button" class="pill sm" onClick={() => onOpenChat(qualifyId(machine, task.chat_id))}>
                        {I.chat}<span>Open chat</span>
                      </button>
                    )}
                    {canRetry && <button type="button" class="pill sm" disabled={busy} onClick={() => void runTaskAction(task.id, "retry", "Task re-queued for retry.")}>Retry</button>}
                    {canRequeue && <button type="button" class="pill sm" disabled={busy} onClick={() => void runTaskAction(task.id, "requeue", "Task returned to queue.")}>Requeue</button>}
                    {canCancel && <button type="button" class="pill sm" disabled={busy} onClick={() => void runTaskAction(task.id, "cancel", "Task cancelled.")}>Cancel</button>}
                    <button type="button" class={"pill sm" + (open ? " main" : " quiet")} aria-expanded={open ? "true" : "false"}
                      onClick={() => setSelectedId(open ? null : task.id)}>
                      {open ? "Hide" : "Details"}
                    </button>
                  </div>
                </div>

                {open && (
                  <div class="tq-drawer">
                    <DrawerSec label="Prompt" extra={task.project && <span class="ag-mono-in">{bare(task.project)}</span>}>
                      <p class="tq-drawer-text">{task.prompt}</p>
                    </DrawerSec>

                    {deps.length > 0 && (
                      <DrawerSec label="Dependencies">
                        <div class="ag-chips">
                          {deps.map((depId) => {
                            const dt = taskById.get(depId);
                            return <span class="ag-chip-meta" key={depId}>{dt ? `${dt.title} (${taskStateLabel(dt)})` : depId}</span>;
                          })}
                        </div>
                      </DrawerSec>
                    )}

                    {(task.result_summary || task.summary) && (
                      <DrawerSec label="Summary">
                        <p class="tq-drawer-text">{task.result_summary || task.summary}</p>
                      </DrawerSec>
                    )}

                    {task.error && (
                      <DrawerSec label="Error">
                        <p class="tq-drawer-err">{task.error}</p>
                      </DrawerSec>
                    )}

                    {(task.verify_cmd || task.last_verify_output) && (
                      <DrawerSec
                        label={
                          "Last verifier output" +
                          (typeof task.verify_attempts === "number" && task.max_verify_attempts > 0
                            ? ` (attempt ${task.verify_attempts}/${task.max_verify_attempts})`
                            : "")
                        }
                        extra={task.verify_cmd && <code class="ag-mono-in">{task.verify_cmd}</code>}
                      >
                        {task.last_verify_output
                          ? <pre class="tq-pre">{task.last_verify_output}</pre>
                          : <p class="ag-hint">No verifier output recorded yet.</p>}
                      </DrawerSec>
                    )}

                    {task.worktree_branch && (
                      <DrawerSec label="Worktree">
                        <div class="tq-wt-box">
                          <div class="tq-wt-head">
                            <div class="ag-card-title">
                              <span class="ag-chip-meta is-mono">{I.branch}<span>{task.worktree_branch}</span></span>
                              {task.worktree_merged && <span class="ag-badge ok">Merged</span>}
                              {task.worktree_discarded && <span class="ag-badge paused">Discarded</span>}
                            </div>
                            {worktreePending && (
                              <div class="tq-wt-acts">
                                <button type="button" class="pill sm main" disabled={busy}
                                  onClick={() => void runTaskAction(task.id, "merge_worktree", `Merged ${task.worktree_branch}.`)}>
                                  Merge to branch
                                </button>
                                <button type="button" class="pill sm ag-danger-btn" disabled={busy}
                                  onClick={() => void runTaskAction(task.id, "discard_worktree", `Discarded ${task.worktree_branch}.`)}>
                                  Discard worktree
                                </button>
                              </div>
                            )}
                          </div>
                          {task.diff_summary && <pre class="tq-pre">{task.diff_summary}</pre>}
                        </div>
                      </DrawerSec>
                    )}

                    <div class="tq-drawer-foot">
                      {task.chat_id && (
                        <button type="button" class="pill sm main" onClick={() => onOpenChat(qualifyId(machine, task.chat_id))}>
                          {I.chat}<span>Open chat</span>
                        </button>
                      )}
                      {canRetry && <button type="button" class="pill sm" disabled={busy} onClick={() => void runTaskAction(task.id, "retry", "Task re-queued for retry.")}>Retry task</button>}
                      {canCancel && <button type="button" class="pill sm" disabled={busy} onClick={() => void runTaskAction(task.id, "cancel", "Task cancelled.")}>Cancel task</button>}
                      <span class="grow"></span>
                      {canDelete && (
                        <button type="button" class="pill sm ag-danger-btn" disabled={busy}
                          onClick={() => void runTaskAction(task.id, "delete", "Task removed.")}>
                          Delete
                        </button>
                      )}
                    </div>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
