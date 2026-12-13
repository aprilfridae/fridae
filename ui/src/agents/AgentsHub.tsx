/* Always-On Server Agents & Durable Task Queue sub-views.
   Shared identically by Desktop Fridae (controlling paired Linux servers via `machine`)
   and the Headless Linux Web UI (local host when `machine === ""`). */
import type { ComponentChildren } from "preact";
import { useEffect, useMemo, useState } from "preact/hooks";
import { aiName } from "../ai";
import { api } from "../api";
import { effortLevelsFor, wayName } from "../chat/compose";
import { at, bare } from "../remote/route";
import { useStore } from "../store";
import { Group } from "../ui/Group";
import { SlideTabs } from "../ui/SlideTabs";
import { Fold } from "../settings/Fold";
import { PROJECT_COLORS } from "../ui/projectIcon";
import { AgentBadge, Identity } from "./Identity";
import { PORTRAITS, agentAppearance, agentInstructions, clearAppearance, rememberAppearance, splitInstructions, type Appearance, type Personality } from "./profile";
import { AgentWorkRow } from "../routines/AgentWorkRow";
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
import { isDirectorName } from "./agents";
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
  editorRequest?: { mode: "create" | "edit"; agent?: ServerAgent | null; onDone?: (agentId?: string) => void } | null;
};

export type TaskQueueTabProps = {
  machine: string;
  agents: ServerAgent[];
  tasks: TaskItem[];
  allTasks?: TaskItem[];
  scopedAgentId?: string | null;
  scopedAgentName?: string | null;
  loading?: boolean;
  onReload: () => void | Promise<void>;
  onOpenChat: (chatId: string) => void;
};

type AgentDraft = Appearance & Personality & {
  id: string | null;
  name: string;
  role_summary: string;
  paused?: boolean;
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
  tone: "Friendly",
  portrait: PORTRAITS[0],
  color: PROJECT_COLORS[6],
  ai: "",
  account: "",
  model: "",
  effort: "",
  full_auto: true,
  projects: [],
  skills: [],
  worktree_mode: "per_task",
  concurrency: 2,
  daily_token_cap: 1_500_000,
  max_run_minutes: 30,
  max_consecutive_failures: 3,
  notepad: {},
  reflections: [],
});

function draftFromAgent(machine: string, a: ServerAgent): AgentDraft {
  return {
    id: a.id,
    name: a.name || "",
    role_summary: a.role_summary || "",
    ...splitInstructions(a.system_prompt || ""),
    ...agentAppearance(machine, a),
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
const VERIFY_LABELS: Record<VerifyMode, string> = {
  none: "None", command: "Command", critic: "Critic", command_then_critic: "Command + Critic",
};
const WORKTREE_LABELS: Record<WorktreeMode, string> = {
  per_task: "Worktree: per task", always: "Worktree: always", off: "No worktree",
};

function DrawerSec(p: { label: ComponentChildren; extra?: ComponentChildren; children: ComponentChildren }) {
  return <div class="tq-drawer-sec"><div class="tq-drawer-lbl"><span>{p.label}</span>{p.extra}</div>{p.children}</div>;
}

const valOf = (e: Event) => (e.target as HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement).value;

function PresetRow(p: {
  id: string; title: string; desc: string; value: number; options: [number, string][]; customLabel: string; onPick: (v: number) => void;
}) {
  const has = p.options.some(([v]) => v === p.value);
  return (
    <SettingsRow labelFor={p.id} title={p.title} desc={p.desc} ctl={
      <select id={p.id} class="r-sel ag-select-sm" value={String(p.value)} onChange={(e) => p.onPick(parseInt(valOf(e), 10) || 0)}>
        {p.options.map(([v, label]) => <option key={v} value={String(v)}>{label}</option>)}
        {!has && <option value={String(p.value)}>{p.customLabel}</option>}
      </select>
    } />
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

  const effLimits: ServerAgentLimits = {
    max_notepad_keys: limits?.max_notepad_keys ?? DEFAULT_AGENT_LIMITS.max_notepad_keys,
    max_notepad_value_bytes: limits?.max_notepad_value_bytes ?? DEFAULT_AGENT_LIMITS.max_notepad_value_bytes,
    max_notepad_total_bytes: limits?.max_notepad_total_bytes ?? DEFAULT_AGENT_LIMITS.max_notepad_total_bytes,
    max_reflections: limits?.max_reflections ?? DEFAULT_AGENT_LIMITS.max_reflections,
  };
  const allowPathInput = webMode || !!machine;

  const defaultProject = useMemo(() => {
    const clean = curProj ? bare(curProj) : "";
    return clean && machineProjects.some((p) => p.path === clean) ? clean : "";
  }, [curProj, machineProjects]);

  const [editing, setEditing] = useState(false);
  const [section, setSection] = useState<"Profile" | "Work">("Profile");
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
    setSection("Profile");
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
    const used = agents.map(agent => agentAppearance(machine, agent));
    base.portrait = PORTRAITS.find(p => !used.some(a => a.portrait === p)) ?? PORTRAITS[used.length % PORTRAITS.length];
    const palette = [6, 3, 5, 8, 9, 4, 2, 7].map(i => PROJECT_COLORS[i]);
    base.color = palette.find(c => !used.some(a => a.color === c)) ?? palette[used.length % palette.length];
    if (defaultProject) base.projects = [defaultProject];
    openEditor(base);
  };

  const reqMode = editorRequest?.mode ?? null;
  const reqAgentId = editorRequest?.agent?.id ?? null;
  useEffect(() => {
    if (reqMode === "edit" && editorRequest?.agent) openEditor(draftFromAgent(machine, editorRequest.agent));
    else if (reqMode === "create") openNew();
  }, [machine, reqMode, reqAgentId]);

  const closeEditor = (agentId?: string) => {
    setEditing(false);
    editorRequest?.onDone?.(agentId);
  };

  /* Load available skills on target machine while editing */
  useEffect(() => {
    if (!editing || section !== "Work") return;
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
  }, [editing, section, machine, draft.projects.join("|")]);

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

  const conflict = isDirectorName(draft.name) || agents.some(a => a.id !== draft.id && a.name.trim().toLowerCase() === draft.name.trim().toLowerCase());
  const handleSave = async (e: Event) => {
    e.preventDefault();
    if (!draft.name.trim()) return setFormErr("Give this agent a name.");
    if (saving || conflict) return;
    const prompt = agentInstructions(draft);
    if ([...prompt].length > 8000) {
      setSection("Profile");
      return setFormErr("Shorten the instructions to fit 8,000 characters including the selected tone.");
    }

    setSaving(true);
    setFormErr("");
    try {
      const payload: Record<string, unknown> = {
        action: draft.id ? "update" : "create",
        ...(draft.id ? { id: draft.id } : {}),
        name: draft.name.trim(),
        role_summary: draft.role_summary.trim(),
        system_prompt: prompt,
        portrait: draft.portrait,
        color: draft.color,
        ...(draft.paused === undefined ? {} : { paused: draft.paused }),
        // The create endpoint validates all initial memory in the same transaction.
        ...(!draft.id ? { notepad: draft.notepad, reflections: draft.reflections } : {}),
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

      if (res.agent?.id) rememberAppearance(machine, res.agent, draft);
      else if (draft.id) rememberAppearance(machine, { id: draft.id }, draft);
      await onReload();
      closeEditor(res.agent?.id ?? draft.id ?? undefined);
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
      clearAppearance(machine, draft.id);
      await onReload();
      closeEditor();
    } finally {
      setSaving(false);
    }
  };

  const fixedName = !!draft.id && agents.some(a => a.id === draft.id && isDirectorName(a.name));
  const current = agents.find(a => a.id === draft.id);
  if (editorRequest && !editing) return null;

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
    const editEfforts: [string, string][] = [["", "Default effort"], ...effortLevelsFor(editEffectiveAi, draft.model || editDefaultModel.id || "", rawAi)];
    const hasCustomEffort = !!draft.effort && !editEfforts.some(([v]) => v === draft.effort);
    const signIn = rawAi.sign_in || {};
    const readyAccts = (((rawAi.accounts || {})[editEffectiveAi] || {}).accounts || []).filter((a: any) => a.ready);
    const showAcct = readyAccts.length > 0 || (draft.account !== "" && draft.account !== "__own__");
    const hasTokenPreset = TOKEN_CAP_OPTIONS.some(([v]) => v === draft.daily_token_cap);

    return (
      <form class="ag-form ag-profile" onSubmit={handleSave}>
        <div class="ag-profile-head">
          <SlideTabs<"Profile" | "Work"> label="Agent settings" value={section}
            items={[{ id: "Profile", label: "Profile" }, { id: "Work", label: "Work" }]}
            onChange={value => { setSection(value); setConfirmDelete(false); }} />
          <div class="ag-profile-actions">
            <button type="button" class="pill" disabled={saving} onClick={() => closeEditor()}>Cancel</button>
            <button type="submit" class="pill main" disabled={saving || !draft.name.trim() || conflict || npBusy || refBusy}>
              {saving ? "Saving…" : draft.id ? "Save" : "Create agent"}
            </button>
          </div>
        </div>
        <Banners err={formErr} />
        {section === "Profile" ? (
          <Identity draft={draft} patch={patchDraft} conflict={conflict} fixedName={fixedName} />
        ) : <>
          <Group title="Defaults">
            <SettingsRow labelFor="ag-ai" title="AI" ctl={
              <select id="ag-ai" class="r-sel ag-select-sm" value={draft.ai}
                onChange={(e) => patchDraft({ ai: valOf(e), account: "", model: "", effort: "" })}>
                <option value="">Default ({aiName(aiCatalog?.defaultAi || "claude")})</option>
                {editAis.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
              </select>
            } />
            <SettingsRow labelFor="ag-model" title="Model" ctl={
              <select id="ag-model" class="r-sel ag-model-sel" aria-label="Model"
                value={draft.model} onChange={(e) => patchDraft({ model: valOf(e), effort: "" })}>
                <option value="">{editDefaultModel.label ? `Default (${editDefaultModel.label})` : "Default model"}</option>
                {editModels.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
                {hasCustomModel && <option value={draft.model}>{draft.model}</option>}
              </select>
            } />
            <SettingsRow labelFor="ag-effort" title="Reasoning effort" ctl={
              <select id="ag-effort" class="r-sel ag-select-xs" aria-label="Reasoning effort"
                value={draft.effort} onChange={(e) => patchDraft({ effort: valOf(e) })}>
                {editEfforts.map(([v, label]) => <option key={v} value={v}>{label}</option>)}
                {hasCustomEffort && <option value={draft.effort}>{wayName(draft.effort)}</option>}
              </select>
            } />
            {showAcct && (
              <SettingsRow labelFor="ag-account" title="Account" ctl={
                <select id="ag-account" class="r-sel ag-select-sm" aria-label="Account"
                  value={draft.account} onChange={(e) => patchDraft({ account: valOf(e) })}>
                  <option value="">Auto (best available)</option>
                  <option value="__own__">
                    {"Account 1" + (signIn[editEffectiveAi]?.who ? ` · ${signIn[editEffectiveAi].who}` : "")}
                  </option>
                  {readyAccts.map((a: any) => (
                    <option key={a.name} value={a.name}>
                      {`Account ${a.n}` + (signIn[a.id]?.who ? ` · ${signIn[a.id].who}` : "") + (a.used ? " · Out of usage" : "")}
                    </option>
                  ))}
                </select>
              } />
            )}
            <SettingsRow title="Parallel tasks" ctl={
              <Segmented<number> label="Parallel tasks" value={draft.concurrency}
                onPick={concurrency => patchDraft({ concurrency })}
                options={[1, 2, 3, 4].map(n => ({ value: n, label: String(n) }))} />
            } />
            {draft.id && <SettingsRow title="Accept new jobs" desc="Current tasks can finish while paused." ctl={
              <Switch label="Accept new jobs" on={!(draft.paused ?? current?.paused)} onChange={on => patchDraft({ paused: !on })} />
            } />}
          </Group>
          <Group title="Access">
            <Fold title="Projects" hint={draft.projects.length === 0 ? "All projects" : draft.projects.length === 1
              ? shortPathName(draft.projects[0], machineProjects) : draft.projects.length + " selected"}>
              <p class="ag-hint">Choose the projects this agent can work on. Leave all unchecked to allow any project on this server.</p>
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
                      value={pathInput} onInput={(e) => setPathInput(valOf(e))} onKeyDown={onEnter(addServerPath)} />
                    <button type="button" class="pill sm" onClick={addServerPath}>Add path</button>
                  </div>
                </FormField>
              )}
            </Fold>
            <Fold title="Skills" hint={draft.skills.length + " assigned"}>
              <p class="ag-hint">Assigned skills load with each job this agent takes.</p>
              <div class="ag-add-inline">
                <input type="text" class="field" aria-label="Attach skill by name" placeholder="Skill name"
                  value={skillInput} onInput={e => setSkillInput(valOf(e))} onKeyDown={onEnter(addSkillTag)} />
                <button type="button" class="pill sm" disabled={!skillInput.trim()} onClick={addSkillTag}>Attach</button>
              </div>
              <div class="ag-skill-list">
                {skillOptions.map(name => (
                  <SettingsRow key={name} title={name} ctl={
                    <Switch label={name} on={draft.skills.includes(name)} onChange={() => toggleItem("skills", name)} />
                  } />
                ))}
              </div>
            </Fold>
            <Fold title="Limits" hint={draft.max_run_minutes ? draft.max_run_minutes + " min per task" : "No time limit"}>
              <SettingsRow labelFor="ag-tokcap" title="Daily token cap" desc="Stop taking new jobs at the limit. Set 0 for unlimited." ctl={
                <>
                  <select id="ag-tokcap" class="r-sel ag-select-sm" value={hasTokenPreset ? String(draft.daily_token_cap) : "custom"}
                    onChange={(e) => { const v = valOf(e); if (v !== "custom") patchDraft({ daily_token_cap: parseInt(v, 10) || 0 }); }}>
                    {TOKEN_CAP_OPTIONS.map(([v, label]) => <option key={v} value={String(v)}>{label}</option>)}
                    {!hasTokenPreset && <option value="custom">{fmtTokens(draft.daily_token_cap)} tokens / day</option>}
                  </select>
                  <input type="number" min={0} step={1} class="field ag-num-in" aria-label="Custom daily token cap" value={draft.daily_token_cap}
                    onInput={(e) => patchDraft({ daily_token_cap: Math.max(0, parseInt(valOf(e), 10) || 0) })} />
                </>
              } />
              <PresetRow id="ag-maxmin" title="Time per task"
                desc="Stop a task after this much time."
                value={draft.max_run_minutes} options={RUN_MINUTE_OPTIONS}
                customLabel={`${draft.max_run_minutes} minutes`}
                onPick={(max_run_minutes) => patchDraft({ max_run_minutes })} />
              <PresetRow id="ag-cb" title="Pause after failures"
                desc="Pause after consecutive failed jobs."
                value={draft.max_consecutive_failures} options={CB_OPTIONS}
                customLabel={`Trip after ${draft.max_consecutive_failures} failures`}
                onPick={(max_consecutive_failures) => patchDraft({ max_consecutive_failures })} />
            </Fold>
            <Fold title="Workspace" hint={WORKTREE_LABELS[draft.worktree_mode]}>
              <SettingsRow title="Worktree isolation"
                desc="Give jobs a separate copy of the Git workspace."
                ctl={
                  <Segmented<WorktreeMode> label="Worktree mode" pressed value={draft.worktree_mode}
                    onPick={(worktree_mode) => patchDraft({ worktree_mode })}
                    options={[{ value: "per_task", label: "Per task" }, { value: "always", label: "Always" }, { value: "off", label: "Off" }]} />
                } />
            </Fold>
          </Group>
          <Group title="Memory">
            <Fold title="Notepad" hint={`${Object.keys(draft.notepad).length}/${effLimits.max_notepad_keys} keys · ${Math.ceil(noteBytes / 1024)}/${noteMaxKb} KB`}>
              <p class="ag-hint">Choose a key to edit its value.{draft.id && " Changes here save immediately."}</p>
              {Object.entries(draft.notepad).length > 0 && (
                <div class="ag-np-list">
                  {Object.entries(draft.notepad).map(([k, v]) => (
                    <div class="ag-np-row" key={k}>
                      <button type="button" class="ag-np-key" title={`Edit ${k}`} onClick={() => { setNpKey(k); setNpVal(v); setNpErr(""); }}>{k}</button>
                      <span class="ag-np-val">{v}</span>
                      <button type="button" class="ag-link-btn danger" disabled={npBusy} aria-label={`Remove notepad entry ${k}`} onClick={() => void handleNotepadDelete(k)}>Remove</button>
                    </div>
                  ))}
                </div>
              )}
              {npErr && <p class="ag-card-err">{npErr}</p>}
              <div class="ag-np-add">
                <input type="text" class="field ag-mono-in" aria-label="Notepad key" placeholder="Key (e.g. test_cmd)"
                  value={npKey} onInput={(e) => setNpKey(valOf(e))} onKeyDown={onEnter(() => void handleNotepadSet())} />
                <input type="text" class="field" aria-label="Notepad value" placeholder="Value"
                  value={npVal} onInput={(e) => setNpVal(valOf(e))} onKeyDown={onEnter(() => void handleNotepadSet())} />
                <button type="button" class="pill sm" disabled={npBusy} onClick={() => void handleNotepadSet()}>
                  {draft.notepad[npKey.trim()] !== undefined && npKey.trim() ? "Update" : "Add"}
                </button>
              </div>
            </Fold>
            <Fold title="Reflections" hint={`${draft.reflections.length}/${effLimits.max_reflections}`}>
              <p class="ag-hint">Lessons the agent carries between tasks.{draft.id && " Changes here save immediately."}</p>
              {draft.reflections.length > 0 && (
                <div class="ag-ref-list">
                  {draft.reflections.map((text, idx) => (
                    <div class="ag-ref-row" key={`${idx}-${text.slice(0, 24)}`}>
                      <span class="ag-ref-num">{String(idx + 1).padStart(2, "0")}</span>
                      <span class="ag-ref-txt">{text}</span>
                      <button type="button" class="ag-link-btn danger" disabled={refBusy} aria-label={`Remove reflection ${idx + 1}`} onClick={() => void handleReflectionRemove(idx)}>Remove</button>
                    </div>
                  ))}
                </div>
              )}
              {refErr && <p class="ag-card-err">{refErr}</p>}
              <div class="ag-add-inline">
                <input type="text" class="field" aria-label="New reflection rule"
                  placeholder="Add a learned rule (e.g. Always run type checks before merging)…"
                  value={refInput} onInput={(e) => setRefInput(valOf(e))} onKeyDown={onEnter(() => void handleReflectionAdd())} />
                <button type="button" class="pill sm" disabled={refBusy || !refInput.trim()} onClick={() => void handleReflectionAdd()}>Add rule</button>
              </div>
            </Fold>
          </Group>
          {draft.id && !fixedName && (
            <div class="ag-form-foot">
              {draft.id && !confirmDelete && <button type="button" class="pill ag-danger-btn" onClick={() => setConfirmDelete(true)}>Delete agent</button>}
              {draft.id && confirmDelete && (
                <div class="ag-confirm-del">
                  <span>Delete {draft.name} and its plans?</span>
                  <button type="button" class="pill ag-danger-btn" disabled={saving} onClick={() => void handleDelete()}>Confirm delete</button>
                  <button type="button" class="pill sm" onClick={() => setConfirmDelete(false)}>Keep</button>
                </div>
              )}
            </div>
          )}
        </>}
      </form>
    );
  }

  /* ---- Fleet List View ---- */
  return (
    <div class="ag-wrap">
      <div class="ag-head">
        <div class="st-title">
          <h2>Agents</h2>
          <p>Start a chat, assign jobs or adjust how each agent works.</p>
        </div>
        <div class="ag-head-acts">
          <button type="button" class="pill sm quiet" disabled={loading} onClick={() => void onReload()}>
            {I.refresh}<span>{loading ? "Refreshing…" : "Refresh"}</span>
          </button>
          <button type="button" class="pill sm quiet" onClick={openNew}>
            {I.plus}<span>New agent</span>
          </button>
        </div>
      </div>

      <Banners err={actionErr} />

      {loading && agents.length === 0 ? (
        <div class="ag-empty"><p>Loading server agents…</p></div>
      ) : agents.length === 0 ? (
        <section class="ag-empty">
          <p>Create an agent to start chatting and running jobs.</p>
          <div class="ag-empty-acts">
            <button type="button" class="pill sm quiet" onClick={openNew}>{I.plus}<span>New agent</span></button>
          </div>
        </section>
      ) : (
        <div class="ag-list">
          {agents.map((agent) => {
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

            return (
              <article class={"ag-card" + (isPaused ? " is-paused" : "")} key={agent.id}>
                <div class="ag-card-top">
                  <div class="ag-card-title">
                    <AgentBadge machine={machine} agent={agent} />
                    <h3>{agent.name}</h3>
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
                    <button type="button" class="pill sm" onClick={() => openEditor(draftFromAgent(machine, agent))}>Edit</button>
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

/* The live task queue and its terminal history share one disclosure row.
   Keep job actions inside the details, away from the scroll gesture. */
type JobAction = "cancel" | "retry" | "requeue" | "delete" | "merge_worktree" | "discard_worktree";

const JOB_SECTIONS: [Exclude<QueueFilter, "all">, string][] = [
  ["active", "In progress"], ["queued", "Up next"], ["blocked", "Blocked"], ["done", "Recent"],
];

function jobHint(task: TaskItem, all: Map<string, TaskItem>): string {
  if (task.state === "queued") {
    const waiting = (task.depends_on || []).filter(id => all.get(id)?.state !== "done").length;
    if (waiting) return "After " + waiting + (waiting === 1 ? " job" : " jobs");
  }
  const state = taskStateLabel(task);
  if (isTaskTerminal(task.state)) return [state, formatShortTime(task.finished_at)].filter(Boolean).join(" · ");
  if (task.priority && task.priority !== "normal") return state + " · " + priorityLabel(task.priority) + " priority";
  return state;
}

export function TaskQueueTab({
  machine, tasks, allTasks, scopedAgentName, loading, onReload, onOpenChat,
}: TaskQueueTabProps) {
  const machineProjects = useMachineProjects(machine);
  const { pending, run: runPending } = usePending();
  const [filter, setFilter] = useState<QueueFilter>("all");
  const [selectedId, setSelectedId] = useState("");
  const [confirm, setConfirm] = useState<JobAction | null>(null);
  const [actionErr, setActionErr] = useState("");
  const [showAll, setShowAll] = useState(false);

  const taskById = useMemo(() => new Map((allTasks || tasks).map(t => [t.id, t])), [allTasks, tasks]);
  const sections = useMemo(() => {
    const groups = { active: [], queued: [], blocked: [], done: [] } as Record<Exclude<QueueFilter, "all">, TaskItem[]>;
    for (const t of tasks) {
      const key = isTaskActive(t.state) ? "active" : isTaskTerminal(t.state) ? "done" : t.state === "blocked" ? "blocked" : "queued";
      groups[key].push(t);
    }
    // Match the server dispatcher: higher priorities first, then FIFO.
    groups.queued.sort((a, b) => priorityRank(a.priority || "normal") - priorityRank(b.priority || "normal")
      || (a.created_at || 0) - (b.created_at || 0));
    groups.done.sort((a, b) => (b.finished_at || b.updated_at || 0) - (a.finished_at || a.updated_at || 0));
    return groups;
  }, [tasks]);

  const runAction = (id: string, action: JobAction) =>
    runPending(id, async () => {
      setActionErr("");
      setConfirm(null);
      const r = await postTask(machine, { action, id });
      if (!r.ok) {
        setActionErr(r.error || "Could not update the job.");
        return;
      }
      if (action === "delete") setSelectedId("");
      await onReload();
    });

  const drawJob = (task: TaskItem) => {
    const open = selectedId === task.id;
    const busy = !!pending[task.id];
    const terminal = isTaskTerminal(task.state);
    const deps = task.depends_on || [];
    const duration = formatSpan(task.started_at, task.finished_at);
    const worktreePending = !!task.worktree_branch && !task.worktree_merged && !task.worktree_discarded;
    const state = taskStateClass(task.state);
    const actionButton = (action: JobAction, label: string, danger = false) =>
      <button type="button" class={"pill sm" + (danger ? " danger" : "")} disabled={busy}
        onClick={() => danger ? setConfirm(action) : runAction(task.id, action)}>{label}</button>;

    return (
      <AgentWorkRow key={task.id} title={task.title} hint={jobHint(task, taskById)}
        icon={<span class={"aw-state " + state}>{task.state === "done" ? I.checkSm : task.state === "cancelled" ? "–" : state === "warn" || state === "is-err" ? "!" : null}</span>}
        open={open} toggle={() => { setSelectedId(open ? "" : task.id); setConfirm(null); }}>
        {open && <>
          <p>{task.prompt}</p>
          <div class="aw-meta">
            <MetaItems items={[
              <span>{priorityLabel(task.priority || "normal")} priority</span>,
              task.project && <span title={bare(task.project)}>{shortPathName(task.project, machineProjects)}</span>,
              task.verify_mode && task.verify_mode !== "none" && <span>{VERIFY_LABELS[task.verify_mode]} verification</span>,
              !!task.created_at && <span>{formatShortTime(task.created_at)}</span>,
              duration && <span>{duration}</span>,
            ]} />
          </div>
          {deps.length > 0 && <DrawerSec label="Dependencies">
            {deps.map(id => {
              const dep = taskById.get(id);
              return <p key={id}>{dep ? dep.title + " · " + taskStateLabel(dep) : id}</p>;
            })}
          </DrawerSec>}
          {(task.result_summary || task.summary) && <DrawerSec label="Summary"><p>{task.result_summary || task.summary}</p></DrawerSec>}
          {task.error && <p class="tq-drawer-err">{task.error}</p>}
          {(task.verify_cmd || task.last_verify_output) && <DrawerSec label={"Last verifier output"
            + (typeof task.verify_attempts === "number" && task.max_verify_attempts > 0
              ? " (attempt " + task.verify_attempts + "/" + task.max_verify_attempts + ")" : "")}>
            {task.verify_cmd && <code>{task.verify_cmd}</code>}
            {task.last_verify_output ? <pre class="tq-pre">{task.last_verify_output}</pre> : <p>No verifier output recorded yet.</p>}
          </DrawerSec>}
          {task.worktree_branch && <DrawerSec label="Worktree">
            <div class="aw-actions">
              {I.branch}<code>{task.worktree_branch}</code>
              {task.worktree_merged && <span>Merged</span>}
              {task.worktree_discarded && <span>Discarded</span>}
              {worktreePending && <>
                {actionButton("merge_worktree", "Merge to branch")}
                {actionButton("discard_worktree", "Discard worktree", true)}
              </>}
            </div>
            {task.diff_summary && <pre class="tq-pre">{task.diff_summary}</pre>}
          </DrawerSec>}
          <div class="aw-actions">
            {task.chat_id && <button type="button" class="pill sm" onClick={() => onOpenChat(qualifyId(machine, task.chat_id))}>{I.chat}Open chat</button>}
            {(task.state === "failed" || task.state === "cancelled") && actionButton("retry", "Retry")}
            {task.state === "blocked" && actionButton("requeue", "Requeue")}
            {!terminal && actionButton("cancel", "Cancel job")}
            {terminal && actionButton("delete", "Delete", true)}
          </div>
          {confirm && <div class="aw-actions">
            <span>{confirm === "discard_worktree" ? "Discard the worktree and its changes?" : "Delete this job from history?"}</span>
            <button type="button" class="pill sm danger" disabled={busy} onClick={() => runAction(task.id, confirm)}>Confirm</button>
            <button type="button" class="pill sm" onClick={() => setConfirm(null)}>Keep</button>
          </div>}
        </>}
      </AgentWorkRow>
    );
  };

  return <>
    <Banners err={actionErr} />
    {(tasks.length > 6 || filter !== "all") &&
      <select class="r-sel aw-filter" value={filter} aria-label="Filter jobs by status" onChange={e => setFilter(e.currentTarget.value as QueueFilter)}>
        <option value="all">All jobs · {tasks.length}</option>
        {JOB_SECTIONS.map(([key, label]) => <option key={key} value={key}>{label} · {sections[key].length}</option>)}
      </select>}
    {tasks.length === 0
      ? <p class="aw-empty">{loading ? "Loading…" : "No jobs for " + scopedAgentName + " yet."}</p>
      : JOB_SECTIONS.map(([key, title]) => {
          if (filter !== "all" && key !== filter) return null;
          const jobs = sections[key];
          if (!jobs.length) return filter === key ? <p key={key} class="aw-empty">No matching jobs.</p> : null;
          const compact = key === "done" && jobs.length > 2 && filter === "all";
          return (
            <Group key={key} title={title} act={compact ? (
              <button type="button" class="aw-history-btn" aria-expanded={showAll}
                onClick={() => setShowAll(!showAll)}>{showAll ? "Show less" : "Show all " + jobs.length}</button>
            ) : undefined}>
              {(compact && !showAll ? jobs.slice(0, 2) : jobs).map(drawJob)}
            </Group>
          );
        })}
  </>;
}
