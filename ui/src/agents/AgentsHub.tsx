/* Always-On Server Agents & Durable Task Queue sub-views.
   Shared identically by Desktop Fridae (controlling paired Linux servers via `machine`)
   and the Headless Linux Web UI (local host when `machine === ""`). */
import type { JSX } from "preact";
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
  AGENT_PRESETS,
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
  type AgentPreset,
  type ServerAgent,
  type ServerAgentLimits,
  type TaskItem,
  type TaskPriority,
  type VerifyMode,
  type WorktreeMode,
} from "./agents";
import { findDirectorAgent } from "./servers";

export type AgentsTabProps = {
  machine: string;
  agents: ServerAgent[];
  tasks: TaskItem[];
  loading?: boolean;
  limits?: ServerAgentLimits;
  directorView?: boolean;
  onReload: () => void | Promise<void>;
  onOpenChat: (chatId: string) => void;
  onQuickQueueForAgent?: (agentId: string) => void;
};

export type TaskQueueTabProps = {
  machine: string;
  agents: ServerAgent[];
  tasks: TaskItem[];
  loading?: boolean;
  defaultAgentId?: string | null;
  onReload: () => void | Promise<void>;
  onOpenChat: (chatId: string) => void;
};

type AgentDraft = {
  id: string | null;
  name: string;
  role_summary: string;
  system_prompt: string;
  ai: string;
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

function draftFromPreset(p: AgentPreset, defaultProject: string): AgentDraft {
  return {
    ...EMPTY_AGENT_DRAFT(),
    name: p.name,
    role_summary: p.role_summary,
    system_prompt: p.system_prompt,
    worktree_mode: p.worktree_mode,
    concurrency: p.concurrency,
    full_auto: p.full_auto,
    daily_token_cap: p.daily_token_cap,
    max_run_minutes: p.max_run_minutes,
    max_consecutive_failures: p.max_consecutive_failures,
    projects: defaultProject ? [defaultProject] : [],
  };
}

const svg = (d: JSX.Element) => (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    {d}
  </svg>
);

const I = {
  plus: svg(<path d="M8 3v10M3 8h10" />),
  chat: svg(<path d="M2.5 4A1.5 1.5 0 0 1 4 2.5h8A1.5 1.5 0 0 1 13.5 4v5.5A1.5 1.5 0 0 1 12 11H7l-3 2.5V11a1.5 1.5 0 0 1-1.5-1.5z" />),
  agent: svg(<><rect x="2.5" y="3" width="11" height="8.5" rx="1.5" /><path d="M5.5 7.25h.01M10.5 7.25h.01M6 13.5h4M8 11.5v2" /></>),
  queue: svg(<><path d="M3 4.5h10M3 8h7M3 11.5h5" /><path d="M12 9.5v4M10 11.5h4" /></>),
  branch: svg(<><circle cx="4.5" cy="4" r="1.5" /><circle cx="4.5" cy="12" r="1.5" /><circle cx="11.5" cy="6.5" r="1.5" /><path d="M4.5 5.5v5M11.5 8c0 2-2.5 2-7 2" /></>),
  refresh: svg(<><path d="M13 8a5 5 0 1 1-1.3-3.4" /><path d="M13 2.5v2.8h-2.8" /></>),
  back: svg(<path d="M10 3.5 5.5 8 10 12.5" />),
};

const UTF8 = new TextEncoder();
const bytesOfNotepad = (np: Record<string, string>) =>
  Object.entries(np).reduce((acc, [k, v]) => acc + UTF8.encode(k).length + UTF8.encode(v).length, 0);

const TOKEN_CAP_PRESETS = [0, 250_000, 500_000, 1_000_000, 1_500_000, 3_000_000, 5_000_000, 10_000_000];
const RUN_MINUTE_PRESETS = [0, 10, 15, 20, 30, 45, 60, 120];
const CB_PRESETS = [0, 2, 3, 5, 10];

const VERIFY_LABELS: Record<VerifyMode, string> = {
  none: "None",
  command: "Command",
  critic: "Critic",
  command_then_critic: "Command + Critic",
};

const WORKTREE_LABELS: Record<WorktreeMode, string> = {
  per_task: "Worktree: per task",
  always: "Worktree: always",
  off: "No worktree",
};

function shortPathName(path: string, known: { path: string; name: string }[]): string {
  const clean = bare(path);
  const found = known.find((p) => p.path === clean);
  if (found) return found.name;
  const parts = clean.split(/[\\/]/).filter(Boolean);
  return parts.length ? parts[parts.length - 1] : clean;
}

/* ============================================================================
   AgentsTab — Always-On Server Agents Fleet & Inline Editor
   ============================================================================ */

export function AgentsTab({
  machine,
  agents,
  tasks,
  loading,
  limits,
  directorView,
  onReload,
  onOpenChat,
  onQuickQueueForAgent,
}: AgentsTabProps) {
  const projects = useStore((s) => s.projects);
  const ais = useStore((s) => s.ais);
  const curProj = useStore((s) => s.curProj);
  const webMode = useStore((s) => !!s.status?.web_mode);

  const effLimits = limits || DEFAULT_AGENT_LIMITS;
  const allowPathInput = webMode || !!machine;

  const machineProjects = useMemo(() => {
    return projects
      .filter((p) => (machine ? p.machine === machine : !p.machine))
      .map((p) => ({ path: bare(p.path), name: p.name }));
  }, [projects, machine]);

  const defaultProject = useMemo(() => {
    if (!curProj) return "";
    const clean = bare(curProj);
    return machineProjects.some((p) => p.path === clean) ? clean : "";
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
  const [pendingIds, setPendingIds] = useState<Record<string, boolean>>({});
  const [presetBusy, setPresetBusy] = useState("");

  /* Reset editor if user switches target machine */
  useEffect(() => {
    setEditing(false);
    setActionErr("");
    setFormErr("");
    setConfirmDelete(false);
  }, [machine]);

  /* Load available skills on target machine while editing */
  useEffect(() => {
    if (!editing) return;
    let alive = true;
    const firstProj = draft.projects[0] || "";
    const qs = firstProj ? `?path=${encodeURIComponent(firstProj)}` : "";
    api(at(machine, "/api/skill-list") + qs).then(
      (r: any) => {
        if (!alive || !r || !Array.isArray(r.skills)) return;
        const names = r.skills
          .map((x: any) => (typeof x === "string" ? x : x && (x.id || x.name)))
          .filter(Boolean);
        setAvailableSkills(names);
      },
      () => {}
    );
    return () => {
      alive = false;
    };
  }, [editing, machine, draft.projects.join("|")]);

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

  const openEdit = (agent: ServerAgent) => openEditor(draftFromAgent(agent));

  const runAgentAction = async (
    id: string,
    fn: () => Promise<{ ok?: boolean; error?: string } | null>
  ) => {
    setPendingIds((p) => ({ ...p, [id]: true }));
    setActionErr("");
    try {
      const r = await fn();
      if (r && r.ok === false) {
        setActionErr(r.error || "Action failed.");
      } else {
        await onReload();
      }
    } catch {
      setActionErr("Could not reach server.");
    } finally {
      setPendingIds((p) => {
        const next = { ...p };
        delete next[id];
        return next;
      });
    }
  };

  const handleOpenAgentChat = async (agent: ServerAgent) => {
    setPendingIds((p) => ({ ...p, [agent.id]: true }));
    setActionErr("");
    try {
      const r = await postServerAgent(machine, { action: "chat_open", id: agent.id });
      const rawChatId = r.ok ? r.chat_id || agent.standing_chat_id || agent.chat_id || agent.last_chat_id : null;
      if (rawChatId) {
        onOpenChat(qualifyId(machine, rawChatId));
      } else {
        setActionErr(r.error || "Could not open agent chat.");
      }
    } finally {
      setPendingIds((p) => {
        const next = { ...p };
        delete next[agent.id];
        return next;
      });
    }
  };

  const handleCreatePreset = async (preset: AgentPreset) => {
    setPresetBusy(preset.key);
    setActionErr("");
    try {
      const r = await postServerAgent(machine, {
        action: "create",
        name: preset.name,
        role_summary: preset.role_summary,
        system_prompt: preset.system_prompt,
        ai: null,
        model: null,
        effort: null,
        full_auto: preset.full_auto,
        projects: defaultProject ? [defaultProject] : [],
        skills: [],
        worktree_mode: preset.worktree_mode,
        concurrency: preset.concurrency,
        daily_token_cap: preset.daily_token_cap,
        max_run_minutes: preset.max_run_minutes,
        max_consecutive_failures: preset.max_consecutive_failures,
      });
      if (!r.ok) {
        setActionErr(r.error || "Could not create preset agent.");
      } else {
        await onReload();
      }
    } finally {
      setPresetBusy("");
    }
  };

  const toggleProject = (path: string) => {
    const clean = bare(path).trim();
    if (!clean) return;
    if (draft.projects.includes(clean)) {
      setDraft({ ...draft, projects: draft.projects.filter((p) => p !== clean) });
    } else {
      setDraft({ ...draft, projects: [...draft.projects, clean] });
    }
  };

  const addServerPath = () => {
    const clean = bare(pathInput).trim();
    if (!clean) return;
    if (!draft.projects.includes(clean)) {
      setDraft({ ...draft, projects: [...draft.projects, clean] });
    }
    setPathInput("");
  };

  const toggleSkill = (name: string) => {
    if (draft.skills.includes(name)) {
      setDraft({ ...draft, skills: draft.skills.filter((s) => s !== name) });
    } else {
      setDraft({ ...draft, skills: [...draft.skills, name] });
    }
  };

  const addSkillTag = (raw: string) => {
    const clean = raw.trim().replace(/^\/+/, "");
    if (!clean || draft.skills.includes(clean)) return;
    setDraft({ ...draft, skills: [...draft.skills, clean] });
  };

  const handleNotepadSet = async () => {
    const k = npKey.trim();
    if (!k) {
      setNpErr("Enter a key name.");
      return;
    }
    if (k.length > 80 || k.includes("\n") || k.includes("\r")) {
      setNpErr("Key must be 1 to 80 single-line characters.");
      return;
    }
    if (UTF8.encode(npVal).length > effLimits.max_notepad_value_bytes) {
      setNpErr(`Each value can hold at most ${Math.round(effLimits.max_notepad_value_bytes / 1024)} KB.`);
      return;
    }
    const next = { ...draft.notepad, [k]: npVal };
    if (Object.keys(next).length > effLimits.max_notepad_keys) {
      setNpErr(`Notepad allows at most ${effLimits.max_notepad_keys} keys.`);
      return;
    }
    if (bytesOfNotepad(next) > effLimits.max_notepad_total_bytes) {
      setNpErr(`Notepad exceeds the ${Math.round(effLimits.max_notepad_total_bytes / 1024)} KB limit.`);
      return;
    }

    setNpErr("");
    if (draft.id) {
      setNpBusy(true);
      try {
        const r = await postServerAgent(machine, { action: "notepad_set", id: draft.id, key: k, value: npVal });
        if (!r.ok) {
          setNpErr(r.error || "Could not update notepad.");
          return;
        }
        setDraft((d) => ({ ...d, notepad: r.agent?.notepad ? { ...r.agent.notepad } : { ...d.notepad, [k]: npVal } }));
        setNpKey("");
        setNpVal("");
        void onReload();
      } finally {
        setNpBusy(false);
      }
    } else {
      setDraft((d) => ({ ...d, notepad: next }));
      setNpKey("");
      setNpVal("");
    }
  };

  const handleNotepadDelete = async (k: string) => {
    setNpErr("");
    if (draft.id) {
      setNpBusy(true);
      try {
        const r = await postServerAgent(machine, { action: "notepad_delete", id: draft.id, key: k });
        if (!r.ok) {
          setNpErr(r.error || "Could not delete notepad key.");
          return;
        }
        setDraft((d) => {
          const next = { ...d.notepad };
          delete next[k];
          return { ...d, notepad: r.agent?.notepad ? { ...r.agent.notepad } : next };
        });
        void onReload();
      } finally {
        setNpBusy(false);
      }
    } else {
      setDraft((d) => {
        const next = { ...d.notepad };
        delete next[k];
        return { ...d, notepad: next };
      });
    }
  };

  const handleReflectionAdd = async () => {
    const text = refInput.trim();
    if (!text) return;
    if (draft.reflections.length >= effLimits.max_reflections) {
      setRefErr(`At most ${effLimits.max_reflections} reflections are allowed per agent.`);
      return;
    }
    setRefErr("");
    if (draft.id) {
      setRefBusy(true);
      try {
        const r = await postServerAgent(machine, { action: "reflection_add", id: draft.id, text });
        if (!r.ok) {
          setRefErr(r.error || "Could not add reflection.");
          return;
        }
        setDraft((d) => ({
          ...d,
          reflections: r.agent?.reflections ? [...r.agent.reflections] : [...d.reflections, text],
        }));
        setRefInput("");
        void onReload();
      } finally {
        setRefBusy(false);
      }
    } else {
      setDraft((d) => ({ ...d, reflections: [...d.reflections, text] }));
      setRefInput("");
    }
  };

  const handleReflectionRemove = async (index: number) => {
    setRefErr("");
    if (draft.id) {
      setRefBusy(true);
      try {
        const r = await postServerAgent(machine, { action: "reflection_remove", id: draft.id, index });
        if (!r.ok) {
          setRefErr(r.error || "Could not remove reflection.");
          return;
        }
        setDraft((d) => ({
          ...d,
          reflections: r.agent?.reflections
            ? [...r.agent.reflections]
            : d.reflections.filter((_, i) => i !== index),
        }));
        void onReload();
      } finally {
        setRefBusy(false);
      }
    } else {
      setDraft((d) => ({ ...d, reflections: d.reflections.filter((_, i) => i !== index) }));
    }
  };

  const handleSave = async (e: Event) => {
    e.preventDefault();
    if (!draft.name.trim()) {
      setFormErr("Give this agent a name.");
      return;
    }
    if (!draft.system_prompt.trim()) {
      setFormErr("Write standing instructions or a persona for this agent.");
      return;
    }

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
      if (!res.ok) {
        setFormErr(res.error || "Could not save agent.");
        return;
      }

      /* If creating a brand-new agent that already has draft notepad or reflections, persist them immediately */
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
      setEditing(false);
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
      if (!res.ok) {
        setFormErr(res.error || "Could not delete agent.");
        setConfirmDelete(false);
        return;
      }
      await onReload();
      setEditing(false);
    } finally {
      setSaving(false);
    }
  };

  /* ---- Editor View ---- */
  if (editing) {
    const skillOptions = [...new Set([...availableSkills, ...draft.skills])].sort((a, b) => a.localeCompare(b));
    const noteBytes = bytesOfNotepad(draft.notepad);
    const noteMaxKb = Math.max(1, Math.round(effLimits.max_notepad_total_bytes / 1024));

    return (
      <form class="ag-form" onSubmit={handleSave}>
        <div class="ag-head">
          <div class="st-title">
            <h1>{draft.id ? `Edit ${draft.name || "agent"}` : "New persistent agent"}</h1>
            <p>Configure standing instructions, bound repositories, execution guardrails, persistent notepad, and learned reflections.</p>
          </div>
          <div class="ag-head-acts">
            <button type="button" class="pill sm quiet" onClick={() => setEditing(false)}>
              {I.back}<span>Back to agents</span>
            </button>
          </div>
        </div>

        {formErr && <div class="ag-err-banner" role="alert">{formErr}</div>}

        <Group title="Identity & Standing Persona" bare>
          <div class="sg ag-fields">
            <div class="ag-field">
              <label for="ag-name">Name</label>
              <input
                id="ag-name"
                type="text"
                class="field"
                placeholder="QA & Test Watcher"
                value={draft.name}
                onInput={(e) => setDraft({ ...draft, name: (e.target as HTMLInputElement).value })}
              />
            </div>
            <div class="ag-field">
              <label for="ag-role">Role summary</label>
              <input
                id="ag-role"
                type="text"
                class="field"
                placeholder="One-line summary of what this agent owns"
                value={draft.role_summary}
                onInput={(e) => setDraft({ ...draft, role_summary: (e.target as HTMLInputElement).value })}
              />
            </div>
            <div class="ag-field">
              <label for="ag-sys">Standing persona &amp; instructions</label>
              <textarea
                id="ag-sys"
                class="field ag-textarea"
                rows={5}
                placeholder="Describe how this agent investigates tasks, verifies edits, uses its notepad, and reports results..."
                value={draft.system_prompt}
                onInput={(e) => setDraft({ ...draft, system_prompt: (e.target as HTMLTextAreaElement).value })}
              />
            </div>
          </div>
        </Group>

        <Group title="Bound Projects" bare>
          <div class="sg ag-fields">
            <p class="ag-hint">
              Select repositories this agent is scoped to work in, or leave empty to let it claim tasks for any project on this host.
            </p>
            {machineProjects.length > 0 && (
              <div class="ag-chips">
                {machineProjects.map((p) => {
                  const on = draft.projects.includes(p.path);
                  return (
                    <button
                      type="button"
                      key={p.path}
                      class={"ag-chip" + (on ? " on" : "")}
                      title={p.path}
                      aria-pressed={on ? "true" : "false"}
                      onClick={() => toggleProject(p.path)}
                    >
                      {p.name}
                    </button>
                  );
                })}
              </div>
            )}
            {draft.projects.filter((p) => !machineProjects.some((mp) => mp.path === p)).length > 0 && (
              <div class="ag-chips">
                {draft.projects
                  .filter((p) => !machineProjects.some((mp) => mp.path === p))
                  .map((p) => (
                    <button
                      type="button"
                      key={p}
                      class="ag-chip on"
                      title={p}
                      onClick={() => toggleProject(p)}
                    >
                      <span class="ag-mono-in">{p}</span>
                      <span class="ag-chip-x" aria-hidden="true">×</span>
                    </button>
                  ))}
              </div>
            )}
            {(allowPathInput || machineProjects.length === 0) && (
              <div class="ag-field">
                <label for="ag-path-in">{allowPathInput ? "Server folder path" : "Project folder path"}</label>
                <div class="ag-add-inline">
                  <input
                    id="ag-path-in"
                    type="text"
                    class="field ag-mono-in"
                    placeholder="/srv/projects/my-app"
                    value={pathInput}
                    onInput={(e) => setPathInput((e.target as HTMLInputElement).value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        e.preventDefault();
                        addServerPath();
                      }
                    }}
                  />
                  <button type="button" class="pill sm" onClick={addServerPath}>Add path</button>
                </div>
              </div>
            )}
          </div>
        </Group>

        <Group title="AI, Skills & Execution">
          <SettingsRow
            labelFor="ag-ai"
            title="AI & model pin"
            desc="Leave unset to follow the server's default AI, or pin a specific model and thinking effort."
            ctlCls="ag-ai-ctl"
            ctl={
              <>
                <select
                  id="ag-ai"
                  class="r-sel ag-select-sm"
                  value={draft.ai}
                  onChange={(e) => setDraft({ ...draft, ai: (e.target as HTMLSelectElement).value })}
                >
                  <option value="">Follow default AI</option>
                  {ais.map(([id, label]) => (
                    <option key={id} value={id}>{label}</option>
                  ))}
                </select>
                <input
                  type="text"
                  class="field ag-model-in"
                  placeholder="Model (optional)"
                  aria-label="Optional model override"
                  value={draft.model}
                  onInput={(e) => setDraft({ ...draft, model: (e.target as HTMLInputElement).value })}
                />
                <select
                  class="r-sel ag-select-xs"
                  aria-label="Reasoning effort"
                  value={draft.effort}
                  onChange={(e) => setDraft({ ...draft, effort: (e.target as HTMLSelectElement).value })}
                >
                  <option value="">Default effort</option>
                  <option value="low">Low</option>
                  <option value="medium">Medium</option>
                  <option value="high">High</option>
                  <option value="max">Max</option>
                </select>
              </>
            }
          />

          <SettingsRow
            labelFor="ag-full-auto"
            title="Full auto"
            desc="Allow this agent to execute tools and commands unattended while working queued tasks."
            ctl={<Switch id="ag-full-auto" on={draft.full_auto} onChange={(on) => setDraft({ ...draft, full_auto: on })} />}
          />

          <SettingsRow
            title="Worktree isolation"
            desc="Isolate task edits in git worktrees so the agent never mutates your primary checkout."
            ctl={
              <Segmented<WorktreeMode>
                label="Worktree mode"
                pressed
                value={draft.worktree_mode}
                onPick={(worktree_mode) => setDraft({ ...draft, worktree_mode })}
                options={[
                  { value: "per_task", label: "Per task" },
                  { value: "always", label: "Always" },
                  { value: "off", label: "Off" },
                ]}
              />
            }
          />

          <SettingsRow
            title="Concurrency"
            desc="Maximum simultaneous tasks this agent can claim at once."
            ctl={
              <Segmented<number>
                label="Concurrency limit"
                pressed
                value={draft.concurrency}
                onPick={(concurrency) => setDraft({ ...draft, concurrency })}
                options={[
                  { value: 1, label: "1" },
                  { value: 2, label: "2" },
                  { value: 3, label: "3" },
                  { value: 4, label: "4" },
                ]}
              />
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
                      <button
                        type="button"
                        key={name}
                        class={"ag-chip" + (on ? " on" : "")}
                        aria-pressed={on ? "true" : "false"}
                        onClick={() => toggleSkill(name)}
                      >
                        /{name}
                      </button>
                    );
                  })}
                </div>
              )}
              <div class="ag-add-inline">
                <input
                  type="text"
                  class="field"
                  aria-label="Attach skill by name"
                  placeholder="Attach skill by name (e.g. workflow)…"
                  value={skillInput}
                  onInput={(e) => setSkillInput((e.target as HTMLInputElement).value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") {
                      e.preventDefault();
                      addSkillTag(skillInput);
                      setSkillInput("");
                    }
                  }}
                />
                <button
                  type="button"
                  class="pill sm"
                  onClick={() => {
                    addSkillTag(skillInput);
                    setSkillInput("");
                  }}
                >
                  Attach
                </button>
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
                <select
                  id="ag-tokcap"
                  class="r-sel ag-select-sm"
                  value={TOKEN_CAP_PRESETS.includes(draft.daily_token_cap) ? String(draft.daily_token_cap) : "custom"}
                  onChange={(e) => {
                    const v = (e.target as HTMLSelectElement).value;
                    if (v !== "custom") setDraft({ ...draft, daily_token_cap: parseInt(v, 10) || 0 });
                  }}
                >
                  <option value="0">Unlimited</option>
                  <option value="250000">250k tokens / day</option>
                  <option value="500000">500k tokens / day</option>
                  <option value="1000000">1M tokens / day</option>
                  <option value="1500000">1.5M tokens / day</option>
                  <option value="3000000">3M tokens / day</option>
                  <option value="5000000">5M tokens / day</option>
                  <option value="10000000">10M tokens / day</option>
                  {!TOKEN_CAP_PRESETS.includes(draft.daily_token_cap) && (
                    <option value="custom">{fmtTokens(draft.daily_token_cap)} tokens / day</option>
                  )}
                </select>
                <input
                  type="number"
                  min={0}
                  step={50000}
                  class="field ag-num-in"
                  aria-label="Custom daily token cap"
                  value={draft.daily_token_cap}
                  onInput={(e) => setDraft({ ...draft, daily_token_cap: Math.max(0, parseInt((e.target as HTMLInputElement).value, 10) || 0) })}
                />
              </>
            }
          />

          <SettingsRow
            labelFor="ag-maxmin"
            title="Max run minutes"
            desc="Time ceiling per task execution before the agent checkpoints and stops."
            ctl={
              <select
                id="ag-maxmin"
                class="r-sel ag-select-sm"
                value={String(draft.max_run_minutes)}
                onChange={(e) => setDraft({ ...draft, max_run_minutes: parseInt((e.target as HTMLSelectElement).value, 10) || 0 })}
              >
                <option value="0">No hard ceiling</option>
                <option value="10">10 minutes</option>
                <option value="15">15 minutes</option>
                <option value="20">20 minutes</option>
                <option value="30">30 minutes</option>
                <option value="45">45 minutes</option>
                <option value="60">60 minutes</option>
                <option value="120">2 hours</option>
                {!RUN_MINUTE_PRESETS.includes(draft.max_run_minutes) && (
                  <option value={String(draft.max_run_minutes)}>{draft.max_run_minutes} minutes</option>
                )}
              </select>
            }
          />

          <SettingsRow
            labelFor="ag-cb"
            title="Circuit breaker threshold"
            desc="Automatically trip the circuit breaker and pause after repeated consecutive task failures."
            ctl={
              <select
                id="ag-cb"
                class="r-sel ag-select-sm"
                value={String(draft.max_consecutive_failures)}
                onChange={(e) => setDraft({ ...draft, max_consecutive_failures: parseInt((e.target as HTMLSelectElement).value, 10) || 0 })}
              >
                <option value="0">Off</option>
                <option value="2">Trip after 2 failures</option>
                <option value="3">Trip after 3 failures</option>
                <option value="5">Trip after 5 failures</option>
                <option value="10">Trip after 10 failures</option>
                {!CB_PRESETS.includes(draft.max_consecutive_failures) && (
                  <option value={String(draft.max_consecutive_failures)}>Trip after {draft.max_consecutive_failures} failures</option>
                )}
              </select>
            }
          />
        </Group>

        <Group
          title={`Persistent Notepad (${Object.keys(draft.notepad).length}/${effLimits.max_notepad_keys} keys · ${Math.ceil(noteBytes / 1024)}/${noteMaxKb} KB)`}
          bare
        >
          <div class="sg ag-fields">
            <p class="ag-hint">
              Durable key-value memory carried across tasks and restarts. Click any key to edit its value.
            </p>
            {Object.entries(draft.notepad).length > 0 && (
              <div class="ag-np-list">
                {Object.entries(draft.notepad).map(([k, v]) => (
                  <div class="ag-np-row" key={k}>
                    <button
                      type="button"
                      class="ag-np-key"
                      title={`Edit ${k}`}
                      onClick={() => {
                        setNpKey(k);
                        setNpVal(v);
                        setNpErr("");
                      }}
                    >
                      {k}
                    </button>
                    <span class="ag-np-val">{v}</span>
                    <button
                      type="button"
                      class="ag-link-btn danger"
                      disabled={npBusy}
                      aria-label={`Remove notepad entry ${k}`}
                      onClick={() => void handleNotepadDelete(k)}
                    >
                      Remove
                    </button>
                  </div>
                ))}
              </div>
            )}
            {npErr && <p class="ag-card-err">{npErr}</p>}
            <div class="ag-np-add">
              <input
                type="text"
                class="field ag-mono-in"
                aria-label="Notepad key"
                placeholder="Key (e.g. test_cmd)"
                value={npKey}
                onInput={(e) => setNpKey((e.target as HTMLInputElement).value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void handleNotepadSet();
                  }
                }}
              />
              <input
                type="text"
                class="field"
                aria-label="Notepad value"
                placeholder="Value"
                value={npVal}
                onInput={(e) => setNpVal((e.target as HTMLInputElement).value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void handleNotepadSet();
                  }
                }}
              />
              <button type="button" class="pill sm" disabled={npBusy} onClick={() => void handleNotepadSet()}>
                {draft.notepad[npKey.trim()] !== undefined && npKey.trim() ? "Update" : "Add"}
              </button>
            </div>
          </div>
        </Group>

        <Group title={`Dialectic Reflections (${draft.reflections.length}/${effLimits.max_reflections})`} bare>
          <div class="sg ag-fields">
            <p class="ag-hint">
              Learned working-style rules and post-mortem takeaways injected into this agent's standing context.
            </p>
            {draft.reflections.length > 0 && (
              <div class="ag-ref-list">
                {draft.reflections.map((text, idx) => (
                  <div class="ag-ref-row" key={`${idx}-${text.slice(0, 24)}`}>
                    <span class="ag-ref-num">{String(idx + 1).padStart(2, "0")}</span>
                    <span class="ag-ref-txt">{text}</span>
                    <button
                      type="button"
                      class="ag-link-btn danger"
                      disabled={refBusy}
                      aria-label={`Remove reflection ${idx + 1}`}
                      onClick={() => void handleReflectionRemove(idx)}
                    >
                      Remove
                    </button>
                  </div>
                ))}
              </div>
            )}
            {refErr && <p class="ag-card-err">{refErr}</p>}
            <div class="ag-add-inline">
              <input
                type="text"
                class="field"
                aria-label="New reflection rule"
                placeholder="Add a learned rule (e.g. Always run type checks before merging)…"
                value={refInput}
                onInput={(e) => setRefInput((e.target as HTMLInputElement).value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    void handleReflectionAdd();
                  }
                }}
              />
              <button type="button" class="pill sm" disabled={refBusy || !refInput.trim()} onClick={() => void handleReflectionAdd()}>
                Add rule
              </button>
            </div>
          </div>
        </Group>

        <div class="ag-form-foot">
          {draft.id && !confirmDelete && (
            <button type="button" class="pill ag-danger-btn" onClick={() => setConfirmDelete(true)}>
              Delete
            </button>
          )}
          {draft.id && confirmDelete && (
            <div class="ag-confirm-del">
              <span>Delete this agent?</span>
              <button type="button" class="pill ag-danger-btn" disabled={saving} onClick={() => void handleDelete()}>
                Confirm delete
              </button>
              <button type="button" class="pill sm" onClick={() => setConfirmDelete(false)}>
                Keep
              </button>
            </div>
          )}
          <span class="grow"></span>
          <button type="button" class="pill" onClick={() => setEditing(false)}>Cancel</button>
          <button type="submit" class="pill main" disabled={saving}>
            {saving ? "Saving…" : draft.id ? "Save changes" : "Create agent"}
          </button>
        </div>
      </form>
    );
  }

  /* ---- Fleet List View ---- */
  const workingCount = agents.filter((a) => deriveAgentStatus(a, tasks) === "working").length;
  const pausedCount = agents.filter((a) => deriveAgentStatus(a, tasks) === "paused").length;
  const circuitCount = agents.filter((a) => deriveAgentStatus(a, tasks) === "circuit_open").length;
  const totalActiveTasks = tasks.filter((t) => isTaskActive(t.state)).length;
  const totalCompleted = agents.reduce((acc, a) => acc + (a.tasks_done ?? a.completed_tasks ?? 0), 0);
  const totalFailed = agents.reduce((acc, a) => acc + (a.tasks_failed ?? a.failed_tasks ?? 0), 0);
  const directorAgent = findDirectorAgent(agents);
  const orderedAgents = useMemo(() => {
    if (!directorView || !directorAgent) return agents;
    return [directorAgent, ...agents.filter((a) => a.id !== directorAgent.id)];
  }, [agents, directorView, directorAgent]);

  return (
    <div class="ag-wrap">
      <div class="ag-head">
        <div class="st-title">
          {directorView ? (
            <>
              <h2>Autonomous Agents &amp; Bots</h2>
              <p>Director and specialist bots on this server. Ask Director in chat to spawn or update bots, or inspect notepads and reflections here.</p>
            </>
          ) : (
            <>
              <h1>Always-On Agents</h1>
              <p>Persistent workers that claim queued tasks, retain a notepad and learned reflections, and work in isolated git worktrees.</p>
            </>
          )}
        </div>
        <div class="ag-head-acts">
          <button type="button" class="pill sm quiet" disabled={loading} onClick={() => void onReload()}>
            {I.refresh}<span>{loading ? "Refreshing…" : "Refresh"}</span>
          </button>
          <button type="button" class={"pill sm " + (directorView ? "quiet" : "main")} onClick={openNew}>
            {I.plus}<span>{directorView ? "Spawn bot manually" : "New agent"}</span>
          </button>
        </div>
      </div>

      {!directorView && (
        <div class="ag-kpis">
          <div class="ag-kpi">
            <span class="ag-kpi-lbl">Server agents</span>
            <strong class="ag-kpi-val">{agents.length}</strong>
            <span class="ag-kpi-sub">{agents.length - pausedCount} active · {pausedCount} paused</span>
          </div>
          <div class="ag-kpi">
            <span class="ag-kpi-lbl">Working now</span>
            <strong class="ag-kpi-val">{workingCount}</strong>
            <span class="ag-kpi-sub">{totalActiveTasks} active task{totalActiveTasks === 1 ? "" : "s"} in flight</span>
          </div>
          <div class="ag-kpi">
            <span class="ag-kpi-lbl">Completed</span>
            <strong class="ag-kpi-val">{totalCompleted}</strong>
            <span class="ag-kpi-sub">{totalFailed} failed across fleet</span>
          </div>
          <div class="ag-kpi">
            <span class="ag-kpi-lbl">Attention</span>
            <strong class="ag-kpi-val">{circuitCount}</strong>
            <span class="ag-kpi-sub">{circuitCount ? "Circuit breaker tripped" : "All circuits healthy"}</span>
          </div>
        </div>
      )}

      {actionErr && <div class="ag-err-banner" role="alert">{actionErr}</div>}

      {loading && agents.length === 0 ? (
        <div class="ag-empty">
          <p>Loading server agents…</p>
        </div>
      ) : agents.length === 0 ? (
        directorView ? (
          <section class="ag-empty">
            <p>Director initializes automatically on your first message above — or spawn a specialist bot manually.</p>
            <div class="ag-empty-acts">
              <button type="button" class="pill sm quiet" onClick={openNew}>{I.plus}<span>Spawn bot manually</span></button>
            </div>
          </section>
        ) : (
        <>
          <section class="ag-empty">
            <div class="ag-empty-ico">{I.agent}</div>
            <h2>No persistent agents yet</h2>
            <p>
              Spin up an always-on worker from a one-click preset below or build a custom persona from scratch.
              Each agent maintains its own persistent chat, notepad, and reflections.
            </p>
            <div class="ag-empty-acts">
              <button type="button" class="pill main" onClick={openNew}>Create custom agent</button>
            </div>
          </section>

          <div class="ag-preset-grid">
            {AGENT_PRESETS.map((preset) => (
              <article class="ag-preset-card" key={preset.key}>
                <div class="ag-preset-head">
                  <h3>{preset.name}</h3>
                  <span class="ag-chip-meta">{preset.badge}</span>
                </div>
                <p>{preset.role_summary}</p>
                <div class="ag-preset-foot">
                  <button
                    type="button"
                    class="pill sm main"
                    disabled={!!presetBusy}
                    onClick={() => void handleCreatePreset(preset)}
                  >
                    {presetBusy === preset.key ? "Creating…" : "Create in 1 click"}
                  </button>
                  <button
                    type="button"
                    class="pill sm quiet"
                    disabled={!!presetBusy}
                    onClick={() => openEditor(draftFromPreset(preset, defaultProject))}
                  >
                    Customize
                  </button>
                </div>
              </article>
            ))}
          </div>
        </>
        )
      ) : (
        <div class="ag-list">
          {orderedAgents.map((agent) => {
            const st = deriveAgentStatus(agent, tasks);
            const cls = agentStatusClass(st);
            const busy = !!pendingIds[agent.id];
            const activeCount = activeTaskCountForAgent(agent, tasks);
            const completed = agent.tasks_done ?? agent.completed_tasks ?? 0;
            const failed = agent.tasks_failed ?? agent.failed_tasks ?? 0;
            const notesCount = Object.keys(agent.notepad || {}).length;
            const refsCount = (agent.reflections || []).length;
            const boundProjects = (agent.projects || []).map((p) => bare(p)).filter(Boolean);
            const isPaused = st === "paused";
            const isTripped = st === "circuit_open";
            const isDir = !!(directorView && directorAgent && agent.id === directorAgent.id);

            return (
              <article class={"ag-card" + (isPaused ? " is-paused" : "")} key={agent.id}>
                <div class="ag-card-top">
                  <div class="ag-card-title">
                    <span class={"ag-dot " + cls} aria-hidden="true"></span>
                    <h3>{agent.name}</h3>
                    {isDir && <span class="ag-chip-meta is-accent">Lead</span>}
                    <span class={"ag-badge " + cls}>{agentStatusLabel(st)}</span>
                    {activeCount > 0 && (
                      <span class="ag-chip-meta is-accent">
                        {activeCount} active {directorView ? (activeCount === 1 ? "job" : "jobs") : (activeCount === 1 ? "task" : "tasks")}
                      </span>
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
                      <button
                        type="button"
                        class="pill sm main"
                        disabled={busy}
                        onClick={() => void runAgentAction(agent.id, () => postServerAgent(machine, { action: "reset_circuit", id: agent.id }))}
                      >
                        Reset circuit
                      </button>
                    )}
                    {onQuickQueueForAgent && (
                      <button
                        type="button"
                        class="pill sm"
                        disabled={busy}
                        onClick={() => onQuickQueueForAgent(agent.id)}
                      >
                        {I.plus}<span>{directorView ? "Queue job" : "Queue task"}</span>
                      </button>
                    )}
                    <button
                      type="button"
                      class="pill sm"
                      disabled={busy}
                      onClick={() => void handleOpenAgentChat(agent)}
                    >
                      {I.chat}<span>Open chat</span>
                    </button>
                    <button
                      type="button"
                      class="pill sm"
                      disabled={busy}
                      onClick={() =>
                        void runAgentAction(agent.id, () =>
                          postServerAgent(machine, { action: isPaused ? "resume" : "pause", id: agent.id })
                        )
                      }
                    >
                      {isPaused ? "Resume" : "Pause"}
                    </button>
                    <button type="button" class="pill sm" onClick={() => openEdit(agent)}>Edit</button>
                  </div>
                </div>

                {agent.role_summary && <p class="ag-card-role">{agent.role_summary}</p>}

                <div class="ag-card-meta">
                  {boundProjects.length > 0 ? (
                    <span title={boundProjects.join(", ")}>
                      {boundProjects.map((p) => shortPathName(p, machineProjects)).join(", ")}
                    </span>
                  ) : (
                    <span>Any project</span>
                  )}
                  <span class="ag-sep-dot" aria-hidden="true">·</span>
                  <span>{completed} done</span>
                  {failed > 0 && (
                    <>
                      <span class="ag-sep-dot" aria-hidden="true">·</span>
                      <span>{failed} failed</span>
                    </>
                  )}
                  <span class="ag-sep-dot" aria-hidden="true">·</span>
                  <span>Concurrency {agent.concurrency || 1}</span>
                  {agent.daily_token_cap > 0 && (
                    <>
                      <span class="ag-sep-dot" aria-hidden="true">·</span>
                      <span>
                        {fmtTokens(agent.tokens_today || 0)}/{fmtTokens(agent.daily_token_cap)} tokens today
                      </span>
                    </>
                  )}
                  {notesCount > 0 && (
                    <>
                      <span class="ag-sep-dot" aria-hidden="true">·</span>
                      <span>{notesCount} note{notesCount === 1 ? "" : "s"}</span>
                    </>
                  )}
                  {refsCount > 0 && (
                    <>
                      <span class="ag-sep-dot" aria-hidden="true">·</span>
                      <span>{refsCount} reflection{refsCount === 1 ? "" : "s"}</span>
                    </>
                  )}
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
   TaskQueueTab — Durable Task Queue, Quick Enqueue & Detail Drawer
   ============================================================================ */

export function TaskQueueTab({
  machine,
  agents,
  tasks,
  loading,
  defaultAgentId,
  onReload,
  onOpenChat,
}: TaskQueueTabProps) {
  const projects = useStore((s) => s.projects);
  const curProj = useStore((s) => s.curProj);
  const webMode = useStore((s) => !!s.status?.web_mode);

  const allowPathInput = webMode || !!machine;

  const machineProjects = useMemo(() => {
    return projects
      .filter((p) => (machine ? p.machine === machine : !p.machine))
      .map((p) => ({ path: bare(p.path), name: p.name }));
  }, [projects, machine]);

  const defaultProject = useMemo(() => {
    if (!curProj) return "";
    const clean = bare(curProj);
    return machineProjects.some((p) => p.path === clean) ? clean : "";
  }, [curProj, machineProjects]);

  /* Quick-enqueue form state (collapsed by default unless opened from an agent's "Queue job" button) */
  const [showForm, setShowForm] = useState<boolean>(() => !!defaultAgentId);
  const [title, setTitle] = useState("");
  const [prompt, setPrompt] = useState("");
  const [agentId, setAgentId] = useState(defaultAgentId || "");
  const [project, setProject] = useState(defaultProject);
  const [customProject, setCustomProject] = useState("");
  const [priority, setPriority] = useState<TaskPriority>("normal");
  const [dependsOnId, setDependsOnId] = useState("");
  const [worktree, setWorktree] = useState(true);
  const [verifyMode, setVerifyMode] = useState<VerifyMode>("none");
  const [verifyCmd, setVerifyCmd] = useState("");
  const [maxVerifyAttempts, setMaxVerifyAttempts] = useState(3);
  const [enqueuing, setEnqueuing] = useState(false);
  const [formErr, setFormErr] = useState("");

  /* Queue list & drawer state */
  const [filter, setFilter] = useState<QueueFilter>("all");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [pendingIds, setPendingIds] = useState<Record<string, boolean>>({});
  const [actionErr, setActionErr] = useState("");
  const [actionNotice, setActionNotice] = useState("");

  /* Sync target agent and auto-expand when triggered from an agent's "Queue job" button */
  useEffect(() => {
    if (defaultAgentId) {
      setAgentId(defaultAgentId);
      setShowForm(true);
    } else if (defaultAgentId === null) {
      setAgentId("");
    }
  }, [defaultAgentId]);

  /* Reset selection & notices when switching machine */
  useEffect(() => {
    setSelectedId(null);
    setProject(defaultProject);
    setCustomProject("");
    setActionErr("");
    setActionNotice("");
    setFormErr("");
  }, [machine, defaultProject]);

  const agentById = useMemo(() => {
    const map = new Map<string, ServerAgent>();
    for (const a of agents) map.set(a.id, a);
    return map;
  }, [agents]);

  const taskById = useMemo(() => {
    const map = new Map<string, TaskItem>();
    for (const t of tasks) map.set(t.id, t);
    return map;
  }, [tasks]);

  const counts = useMemo(() => {
    let queued = 0;
    let active = 0;
    let blocked = 0;
    let done = 0;
    for (const t of tasks) {
      if (t.state === "queued") queued++;
      else if (isTaskActive(t.state)) active++;
      else if (t.state === "blocked") blocked++;
      else done++;
    }
    return { all: tasks.length, queued, active, blocked, done };
  }, [tasks]);

  const filteredTasks = useMemo(() => {
    const list = tasks.filter((t) => {
      if (filter === "all") return true;
      if (filter === "queued") return t.state === "queued";
      if (filter === "active") return isTaskActive(t.state);
      if (filter === "blocked") return t.state === "blocked";
      return isTaskTerminal(t.state);
    });

    const bucket = (s: TaskItem["state"]) =>
      isTaskActive(s) ? 0 : s === "queued" ? 1 : s === "blocked" ? 2 : 3;

    return [...list].sort((a, b) => {
      const ba = bucket(a.state);
      const bb = bucket(b.state);
      if (ba !== bb) return ba - bb;
      if (ba === 1) {
        const pa = priorityRank(a.priority);
        const pb = priorityRank(b.priority);
        if (pa !== pb) return pa - pb;
      }
      return (b.updated_at || b.created_at || 0) - (a.updated_at || a.created_at || 0);
    });
  }, [tasks, filter]);

  const depCandidates = useMemo(
    () => tasks.filter((t) => !isTaskTerminal(t.state)),
    [tasks]
  );

  const effProject = bare(
    (allowPathInput && machineProjects.length === 0
      ? customProject
      : project === "__custom__"
        ? customProject
        : project) || ""
  ).trim();

  const handleEnqueue = async (e: Event) => {
    e.preventDefault();
    if (!title.trim()) {
      setFormErr("Enter a short task title.");
      return;
    }
    if (!prompt.trim()) {
      setFormErr("Describe what the agent should do.");
      return;
    }
    const needsCmd = verifyMode === "command" || verifyMode === "command_then_critic";
    if (needsCmd && !verifyCmd.trim()) {
      setFormErr("Provide a verification command (e.g. cargo test) or change the verifier mode.");
      return;
    }

    const attempts = Math.min(10, Math.max(1, maxVerifyAttempts || 3));

    setEnqueuing(true);
    setFormErr("");
    setActionNotice("");
    try {
      const res = await postTask(machine, {
        action: "enqueue",
        title: title.trim(),
        prompt: prompt.trim(),
        project: effProject || undefined,
        agent_id: agentId || undefined,
        priority,
        depends_on: dependsOnId ? [dependsOnId] : undefined,
        worktree: effProject ? worktree : false,
        verify_cmd: needsCmd ? verifyCmd.trim() : undefined,
        verify_mode: verifyMode,
        max_verify_attempts: attempts,
      });
      if (!res.ok) {
        setFormErr(res.error || "Could not enqueue task.");
        return;
      }
      setTitle("");
      setPrompt("");
      setDependsOnId("");
      setVerifyCmd("");
      setShowForm(false);
      setActionNotice("Job queued.");
      await onReload();
    } finally {
      setEnqueuing(false);
    }
  };

  const runTaskAction = async (
    id: string,
    action: "cancel" | "retry" | "requeue" | "delete" | "merge_worktree" | "discard_worktree",
    successMsg?: string
  ) => {
    setPendingIds((p) => ({ ...p, [id]: true }));
    setActionErr("");
    setActionNotice("");
    try {
      const r = await postTask(machine, { action, id });
      if (!r.ok) {
        setActionErr(r.error || `Could not ${action.replace("_", " ")} task.`);
      } else {
        if (action === "delete" && selectedId === id) setSelectedId(null);
        if (successMsg) setActionNotice(successMsg);
        await onReload();
      }
    } finally {
      setPendingIds((p) => {
        const next = { ...p };
        delete next[id];
        return next;
      });
    }
  };

  const needsVerifyCmd = verifyMode === "command" || verifyMode === "command_then_critic";

  return (
    <div class="tq-wrap">
      <div class="tq-head">
        <div class="st-title">
          <h1>Jobs</h1>
          <p>Background jobs queued by Director and its bots. Click any job to inspect logs, verifier output, or worktree diffs.</p>
        </div>
        <div class="tq-head-acts">
          <button type="button" class="pill sm quiet" disabled={loading} onClick={() => void onReload()}>
            {I.refresh}<span>{loading ? "Refreshing…" : "Refresh"}</span>
          </button>
          <button
            type="button"
            class={"pill sm " + (showForm ? "" : "quiet")}
            aria-expanded={showForm ? "true" : "false"}
            onClick={() => {
              setFormErr("");
              setShowForm((v) => !v);
            }}
          >
            {I.plus}<span>{showForm ? "Hide form" : "Add job manually"}</span>
          </button>
        </div>
      </div>

      {/* Manual quick-enqueue form (collapsed by default) */}
      {showForm && (
      <form class="sg tq-form-card" onSubmit={handleEnqueue}>
        <div class="tq-form-head">
          <h3>Add job manually</h3>
          <Segmented<TaskPriority>
            label="Task priority"
            pressed
            value={priority}
            onPick={setPriority}
            options={[
              { value: "urgent", label: "Urgent" },
              { value: "high", label: "High" },
              { value: "normal", label: "Normal" },
              { value: "low", label: "Low" },
            ]}
          />
        </div>

        {formErr && <div class="ag-err-banner" role="alert">{formErr}</div>}

        <div class="ag-field">
          <label for="tq-title">Title</label>
          <input
            id="tq-title"
            type="text"
            class="field"
            placeholder="Fix flaky websocket reconnect test"
            value={title}
            onInput={(e) => setTitle((e.target as HTMLInputElement).value)}
          />
        </div>

        <div class="ag-field">
          <label for="tq-prompt">Task prompt</label>
          <textarea
            id="tq-prompt"
            class="field tq-prompt-in"
            rows={3}
            placeholder="Describe the goal, constraints, and acceptance criteria..."
            value={prompt}
            onInput={(e) => setPrompt((e.target as HTMLTextAreaElement).value)}
          />
        </div>

        <div class="tq-form-grid">
          <div class="ag-field">
            <label for="tq-agent">Target agent</label>
            <select
              id="tq-agent"
              class="r-sel"
              value={agentId}
              onChange={(e) => setAgentId((e.target as HTMLSelectElement).value)}
            >
              <option value="">Any matching agent</option>
              {agents.map((a) => (
                <option key={a.id} value={a.id}>
                  {a.name}{a.paused ? " (paused)" : a.circuit_open ? " (circuit open)" : ""}
                </option>
              ))}
            </select>
          </div>

          <div class="ag-field">
            <label for="tq-proj">{allowPathInput && machineProjects.length === 0 ? "Server project path" : "Project"}</label>
            {allowPathInput && machineProjects.length === 0 ? (
              <input
                id="tq-proj"
                type="text"
                class="field ag-mono-in"
                placeholder="/srv/projects/my-repo (optional)"
                value={customProject}
                onInput={(e) => setCustomProject((e.target as HTMLInputElement).value)}
              />
            ) : (
              <select
                id="tq-proj"
                class="r-sel"
                value={project}
                onChange={(e) => setProject((e.target as HTMLSelectElement).value)}
              >
                <option value="">Agent default / workspace</option>
                {machineProjects.map((p) => (
                  <option key={p.path} value={p.path}>{p.name}</option>
                ))}
                {allowPathInput && <option value="__custom__">Custom server path…</option>}
              </select>
            )}
          </div>

          <div class="ag-field">
            <label for="tq-vmode">Verifier mode</label>
            <select
              id="tq-vmode"
              class="r-sel"
              value={verifyMode}
              onChange={(e) => setVerifyMode((e.target as HTMLSelectElement).value as VerifyMode)}
            >
              <option value="none">None</option>
              <option value="command">Command</option>
              <option value="critic">Critic</option>
              <option value="command_then_critic">Command + Critic</option>
            </select>
          </div>

          {depCandidates.length > 0 && (
            <div class="ag-field">
              <label for="tq-dep">Depends on (optional)</label>
              <select
                id="tq-dep"
                class="r-sel"
                value={dependsOnId}
                onChange={(e) => setDependsOnId((e.target as HTMLSelectElement).value)}
              >
                <option value="">No dependency</option>
                {depCandidates.map((t) => (
                  <option key={t.id} value={t.id}>{t.title}</option>
                ))}
              </select>
            </div>
          )}
        </div>

        {allowPathInput && machineProjects.length > 0 && project === "__custom__" && (
          <div class="ag-field">
            <label for="tq-custom-proj">Server project path</label>
            <input
              id="tq-custom-proj"
              type="text"
              class="field ag-mono-in"
              placeholder="/srv/projects/my-repo"
              value={customProject}
              onInput={(e) => setCustomProject((e.target as HTMLInputElement).value)}
            />
          </div>
        )}

        {verifyMode !== "none" && (
          <div class="tq-verify-row">
            {needsVerifyCmd && (
              <div class="ag-field tq-verify-cmd">
                <label for="tq-vcmd">Verification command</label>
                <input
                  id="tq-vcmd"
                  type="text"
                  class="field ag-mono-in"
                  placeholder="cargo test"
                  value={verifyCmd}
                  onInput={(e) => setVerifyCmd((e.target as HTMLInputElement).value)}
                />
              </div>
            )}
            <div class="ag-field tq-verify-max">
              <label for="tq-vmax">Max attempts</label>
              <input
                id="tq-vmax"
                type="number"
                min={1}
                max={10}
                class="field"
                value={maxVerifyAttempts}
                onInput={(e) => {
                  const n = parseInt((e.target as HTMLInputElement).value, 10);
                  setMaxVerifyAttempts(Number.isFinite(n) ? Math.min(10, Math.max(1, n)) : 3);
                }}
              />
            </div>
          </div>
        )}

        <div class="tq-form-foot">
          <div class="tq-inline-ctl">
            <label
              class="tq-switch-lbl"
              for="tq-wt"
              style={!effProject ? { opacity: 0.55, cursor: "not-allowed" } : undefined}
            >
              <Switch id="tq-wt" on={!!effProject && worktree} disabled={!effProject} onChange={setWorktree} />
              <span>Isolate in git worktree</span>
            </label>
            {!effProject && <span class="ag-hint">Select a project to enable worktree isolation.</span>}
          </div>
          <div class="ag-head-acts">
            <button type="button" class="pill sm quiet" onClick={() => setShowForm(false)}>Cancel</button>
            <button type="submit" class="pill sm main" disabled={enqueuing}>
              {I.queue}<span>{enqueuing ? "Queueing…" : "Queue job"}</span>
            </button>
          </div>
        </div>
      </form>
      )}

      {actionErr && <div class="ag-err-banner" role="alert">{actionErr}</div>}
      {actionNotice && <div class="ag-ok-banner" role="status">{actionNotice}</div>}

      {/* Status filter pills */}
      <div class="tq-bar">
        <div class="tq-filters" role="group" aria-label="Filter tasks by status">
          {(
            [
              ["all", "All", counts.all],
              ["queued", "Queued", counts.queued],
              ["active", "Active", counts.active],
              ["blocked", "Blocked", counts.blocked],
              ["done", "Done", counts.done],
            ] as [QueueFilter, string, number][]
          ).map(([key, label, n]) => (
            <button
              type="button"
              key={key}
              class={"tq-filter-btn" + (filter === key ? " on" : "")}
              aria-pressed={filter === key ? "true" : "false"}
              onClick={() => setFilter(key)}
            >
              <span>{label}</span>
              <span class="tq-filter-n">{n}</span>
            </button>
          ))}
        </div>
      </div>

      {/* Task list + inline detail drawer */}
      <div class="sg tq-list">
        {loading && tasks.length === 0 ? (
          <div class="tq-empty">Loading task queue…</div>
        ) : filteredTasks.length === 0 ? (
          <div class="tq-empty">
            {tasks.length === 0
              ? "No jobs queued yet. Tell Director in chat what to work on in the background — or add a job manually."
              : "No jobs match this filter."}
          </div>
        ) : (
          filteredTasks.map((task) => {
            const open = selectedId === task.id;
            const busy = !!pendingIds[task.id];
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
            const worktreePending =
              !!task.worktree_branch && !task.worktree_merged && !task.worktree_discarded;

            return (
              <div class={"tq-item" + (open ? " open" : "")} key={task.id}>
                <div class="tq-row">
                  <div class="tq-row-main">
                    <div class="tq-row-head">
                      <span
                        class={`tq-prio-dot is-${task.priority || "normal"}`}
                        title={`Priority: ${priorityLabel(task.priority || "normal")}`}
                        aria-label={`Priority ${priorityLabel(task.priority || "normal")}`}
                      ></span>
                      <button
                        type="button"
                        class="tq-row-title"
                        aria-expanded={open ? "true" : "false"}
                        onClick={() => setSelectedId(open ? null : task.id)}
                      >
                        {task.title}
                      </button>
                      <span class={"ag-badge " + stateCls}>{taskStateLabel(task)}</span>
                      <span class="ag-chip-meta">
                        {assignedAgent ? assignedAgent.name : assignedId ? assignedId : "Any agent"}
                      </span>
                      {deps.length > 0 && (
                        <span class="ag-chip-meta is-warn" title={`Depends on: ${depTitles}`}>
                          Depends on {deps.length}
                        </span>
                      )}
                      {task.worktree_branch && (
                        <span
                          class={
                            "ag-chip-meta is-mono" +
                            (task.worktree_merged ? " is-ok" : "")
                          }
                          title={task.worktree_branch}
                        >
                          {I.branch}
                          <span>{task.worktree_branch}</span>
                        </span>
                      )}
                    </div>

                    <div class="tq-row-meta">
                      <span>{priorityLabel(task.priority || "normal")}</span>
                      {task.project && (
                        <>
                          <span class="ag-sep-dot" aria-hidden="true">·</span>
                          <span title={task.project}>{shortPathName(task.project, machineProjects)}</span>
                        </>
                      )}
                      {task.verify_mode && task.verify_mode !== "none" && (
                        <>
                          <span class="ag-sep-dot" aria-hidden="true">·</span>
                          <span>Verify: {VERIFY_LABELS[task.verify_mode]}</span>
                        </>
                      )}
                      {!!task.created_at && (
                        <>
                          <span class="ag-sep-dot" aria-hidden="true">·</span>
                          <span>{formatShortTime(task.created_at)}</span>
                        </>
                      )}
                      {dur && (
                        <>
                          <span class="ag-sep-dot" aria-hidden="true">·</span>
                          <span>{dur}</span>
                        </>
                      )}
                    </div>
                  </div>

                  <div class="tq-row-acts">
                    {task.chat_id && (
                      <button
                        type="button"
                        class="pill sm"
                        onClick={() => onOpenChat(qualifyId(machine, task.chat_id))}
                      >
                        {I.chat}<span>Open chat</span>
                      </button>
                    )}
                    {canRetry && (
                      <button
                        type="button"
                        class="pill sm"
                        disabled={busy}
                        onClick={() => void runTaskAction(task.id, "retry", "Task re-queued for retry.")}
                      >
                        Retry
                      </button>
                    )}
                    {canRequeue && (
                      <button
                        type="button"
                        class="pill sm"
                        disabled={busy}
                        onClick={() => void runTaskAction(task.id, "requeue", "Task returned to queue.")}
                      >
                        Requeue
                      </button>
                    )}
                    {canCancel && (
                      <button
                        type="button"
                        class="pill sm"
                        disabled={busy}
                        onClick={() => void runTaskAction(task.id, "cancel", "Task cancelled.")}
                      >
                        Cancel
                      </button>
                    )}
                    <button
                      type="button"
                      class={"pill sm" + (open ? " main" : " quiet")}
                      aria-expanded={open ? "true" : "false"}
                      onClick={() => setSelectedId(open ? null : task.id)}
                    >
                      {open ? "Hide" : "Details"}
                    </button>
                  </div>
                </div>

                {open && (
                  <div class="tq-drawer">
                    <div class="tq-drawer-sec">
                      <div class="tq-drawer-lbl">
                        <span>Prompt</span>
                        {task.project && <span class="ag-mono-in">{bare(task.project)}</span>}
                      </div>
                      <p class="tq-drawer-text">{task.prompt}</p>
                    </div>

                    {deps.length > 0 && (
                      <div class="tq-drawer-sec">
                        <div class="tq-drawer-lbl"><span>Dependencies</span></div>
                        <div class="ag-chips">
                          {deps.map((depId) => {
                            const dt = taskById.get(depId);
                            return (
                              <span class="ag-chip-meta" key={depId}>
                                {dt ? `${dt.title} (${taskStateLabel(dt)})` : depId}
                              </span>
                            );
                          })}
                        </div>
                      </div>
                    )}

                    {(task.result_summary || task.summary) && (
                      <div class="tq-drawer-sec">
                        <div class="tq-drawer-lbl"><span>Summary</span></div>
                        <p class="tq-drawer-text">{task.result_summary || task.summary}</p>
                      </div>
                    )}

                    {task.error && (
                      <div class="tq-drawer-sec">
                        <div class="tq-drawer-lbl"><span>Error</span></div>
                        <p class="tq-drawer-err">{task.error}</p>
                      </div>
                    )}

                    {(task.verify_cmd || task.last_verify_output) && (
                      <div class="tq-drawer-sec">
                        <div class="tq-drawer-lbl">
                          <span>
                            Last verifier output
                            {typeof task.verify_attempts === "number" && task.max_verify_attempts > 0
                              ? ` (attempt ${task.verify_attempts}/${task.max_verify_attempts})`
                              : ""}
                          </span>
                          {task.verify_cmd && <code class="ag-mono-in">{task.verify_cmd}</code>}
                        </div>
                        {task.last_verify_output ? (
                          <pre class="tq-pre">{task.last_verify_output}</pre>
                        ) : (
                          <p class="ag-hint">No verifier output recorded yet.</p>
                        )}
                      </div>
                    )}

                    {task.worktree_branch && (
                      <div class="tq-drawer-sec">
                        <div class="tq-drawer-lbl"><span>Worktree</span></div>
                        <div class="tq-wt-box">
                          <div class="tq-wt-head">
                            <div class="ag-card-title">
                              <span class="ag-chip-meta is-mono">{I.branch}<span>{task.worktree_branch}</span></span>
                              {task.worktree_merged && <span class="ag-badge ok">Merged</span>}
                              {task.worktree_discarded && <span class="ag-badge paused">Discarded</span>}
                            </div>
                            {worktreePending && (
                              <div class="tq-wt-acts">
                                <button
                                  type="button"
                                  class="pill sm main"
                                  disabled={busy}
                                  onClick={() => void runTaskAction(task.id, "merge_worktree", `Merged ${task.worktree_branch}.`)}
                                >
                                  Merge to branch
                                </button>
                                <button
                                  type="button"
                                  class="pill sm ag-danger-btn"
                                  disabled={busy}
                                  onClick={() => void runTaskAction(task.id, "discard_worktree", `Discarded ${task.worktree_branch}.`)}
                                >
                                  Discard worktree
                                </button>
                              </div>
                            )}
                          </div>
                          {task.diff_summary && <pre class="tq-pre">{task.diff_summary}</pre>}
                        </div>
                      </div>
                    )}

                    <div class="tq-drawer-foot">
                      {task.chat_id && (
                        <button
                          type="button"
                          class="pill sm main"
                          onClick={() => onOpenChat(qualifyId(machine, task.chat_id))}
                        >
                          {I.chat}<span>Open chat</span>
                        </button>
                      )}
                      {canRetry && (
                        <button
                          type="button"
                          class="pill sm"
                          disabled={busy}
                          onClick={() => void runTaskAction(task.id, "retry", "Task re-queued for retry.")}
                        >
                          Retry task
                        </button>
                      )}
                      {canCancel && (
                        <button
                          type="button"
                          class="pill sm"
                          disabled={busy}
                          onClick={() => void runTaskAction(task.id, "cancel", "Task cancelled.")}
                        >
                          Cancel task
                        </button>
                      )}
                      <span class="grow"></span>
                      {canDelete && (
                        <button
                          type="button"
                          class="pill sm ag-danger-btn"
                          disabled={busy}
                          onClick={() => void runTaskAction(task.id, "delete", "Task removed.")}
                        >
                          Delete
                        </button>
                      )}
                    </div>
                  </div>
                )}
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}
