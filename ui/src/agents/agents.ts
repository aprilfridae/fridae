/* Always-On Server Agents & Durable Task Queue client types and machine-aware API helpers.
   Every call routes through `at(machine, path)` so Desktop Fridae controls paired Linux servers
   seamlessly and Headless Linux Web UI hits its local host when `machine === ""`. */
import { api } from "../api";
import { at, SEP, withM } from "../remote/route";
import { postApiJson } from "./shared";

export type TaskPriority = "urgent" | "high" | "normal" | "low";
export type TaskState = "queued" | "claimed" | "running" | "verifying" | "blocked" | "done" | "failed" | "cancelled";
export type VerifyMode = "none" | "command" | "critic" | "command_then_critic";
export type WorktreeMode = "per_task" | "always" | "off";
export type ServerAgentStatus = "working" | "idle" | "paused" | "circuit_open";

export type ServerAgentLimits = {
  max_notepad_keys: number;
  max_notepad_value_bytes: number;
  max_notepad_total_bytes: number;
  max_reflections: number;
};

export const DEFAULT_AGENT_LIMITS: ServerAgentLimits = {
  max_notepad_keys: 32,
  max_notepad_value_bytes: 4 * 1024,
  max_notepad_total_bytes: 16 * 1024,
  max_reflections: 16,
};

export type AgentChatSummary = {
  id: string;
  name: string;
  busy?: boolean;
  standing?: boolean;
  open?: boolean;
  updated?: number;
};

export type ServerAgent = {
  id: string;
  portrait?: string | null;
  color?: string | null;
  name: string;
  role_summary: string;
  system_prompt: string;
  ai?: string | null;
  account?: string | null;
  model?: string | null;
  effort?: string | null;
  full_auto: boolean;
  projects: string[];
  skills: string[];
  worktree_mode: WorktreeMode;
  concurrency: number;
  daily_token_cap: number;
  max_run_minutes: number;
  max_consecutive_failures: number;
  paused?: boolean;
  enabled?: boolean;
  status?: string | null;
  circuit_open?: boolean;
  consecutive_failures?: number;
  tokens_today?: number;
  active_tasks?: number;
  active_task_ids?: string[];
  completed_tasks?: number;
  failed_tasks?: number;
  tasks_done?: number;
  tasks_failed?: number;
  standing_chat_id?: string | null;
  chat_ids?: string[];
  chat_id?: string | null;
  last_chat_id?: string | null;
  chats?: AgentChatSummary[];
  last_active_at?: number | null;
  last_error?: string | null;
  notepad: Record<string, string>;
  notepad_bytes?: number;
  reflections: string[];
  created_at?: number;
  updated_at?: number;
};

export type TaskItem = {
  id: string;
  title: string;
  prompt: string;
  project?: string | null;
  agent_id?: string | null;
  claimed_by?: string | null;
  priority: TaskPriority;
  state: TaskState;
  depends_on?: string[];
  worktree?: boolean;
  worktree_branch?: string | null;
  worktree_path?: string | null;
  worktree_merged?: boolean;
  worktree_discarded?: boolean;
  diff_summary?: string | null;
  verify_cmd?: string | null;
  verify_mode: VerifyMode;
  max_verify_attempts: number;
  verify_attempts?: number;
  last_verify_output?: string | null;
  last_verify_ok?: boolean | null;
  chat_id?: string | null;
  result_summary?: string | null;
  summary?: string | null;
  error?: string | null;
  created_at?: number;
  updated_at?: number;
  started_at?: number | null;
  finished_at?: number | null;
};

export type ServerAgentsReply = {
  ok: boolean;
  capable?: boolean;
  agents: ServerAgent[];
  limits?: ServerAgentLimits;
  error?: string;
};

export type ServerAgentActionReply = {
  ok: boolean;
  agent?: ServerAgent;
  agents?: ServerAgent[];
  limits?: ServerAgentLimits;
  chat_id?: string;
  error?: string;
};

export type TasksReply = {
  ok: boolean;
  capable?: boolean;
  tasks: TaskItem[];
  error?: string;
};

export type TaskActionReply = {
  ok: boolean;
  task?: TaskItem;
  tasks?: TaskItem[];
  merged?: boolean;
  discarded?: boolean;
  output?: string;
  error?: string;
};

export type SynthesizeReply = {
  ok: boolean;
  summary?: string;
  reflections?: number;
  patterns?: { target: string; text: string; confidence?: string }[];
  error?: string;
};

export type AgentPreset = {
  key: string;
  name: string;
  role_summary: string;
  system_prompt: string;
  worktree_mode: WorktreeMode;
  concurrency: number;
  full_auto: boolean;
  daily_token_cap: number;
  max_run_minutes: number;
  max_consecutive_failures: number;
  badge: string;
};

export const AGENT_PRESETS: AgentPreset[] = [
  {
    key: "project-director",
    name: "Project Director (Lead)",
    role_summary: "Your permanent cross-project lead: remembers every tidbit you share, organizes project memory, and orchestrates swarms or tasks across all projects.",
    system_prompt:
      "You are the user's permanent always-on Project Director and Lead living on this Linux server. Whenever the user drops random tidbits, ideas, server info, preferences, or architecture notes, immediately organize and save them into fridae's persistent Knowledge Vault (rbx_vault action 'note') and your Notepad. Keep track of every project, spin up parallel swarms via rbx_team whenever useful, and coordinate chats across projects cleanly.",
    worktree_mode: "per_task",
    concurrency: 2,
    full_auto: true,
    daily_token_cap: 3_000_000,
    max_run_minutes: 45,
    max_consecutive_failures: 3,
    badge: "Cross-project lead",
  },
  {
    key: "qa-watcher",
    name: "QA & Test Watcher",
    role_summary: "Reproduces regressions, runs targeted test suites, and proposes verified fixes in isolated worktrees.",
    system_prompt:
      "You are a persistent QA & Test Watcher agent. When you pick up a task, first reproduce the issue or run the requested test command before changing code. Keep edits minimal and well-scoped, verify every fix with concrete command output, and record flaky tests or recurring failure signatures in your notepad.",
    worktree_mode: "per_task",
    concurrency: 1,
    full_auto: true,
    daily_token_cap: 1_500_000,
    max_run_minutes: 25,
    max_consecutive_failures: 3,
    badge: "Per-task worktree",
  },
  {
    key: "code-gardener",
    name: "PR & Code Gardener",
    role_summary: "Reviews diffs, resolves lint or type drift, and keeps branches clean without disturbing active work.",
    system_prompt:
      "You are a persistent PR & Code Gardener agent. Focus on clarity, static checks, type safety, and small surgical refactors. Never touch unrelated files, always verify builds/linters pass after changes, and leave concise review notes summarizing risk and verification evidence.",
    worktree_mode: "per_task",
    concurrency: 1,
    full_auto: true,
    daily_token_cap: 1_000_000,
    max_run_minutes: 20,
    max_consecutive_failures: 3,
    badge: "Low-risk maintenance",
  },
  {
    key: "nightly-builder",
    name: "Nightly Builder",
    role_summary: "Works through queued feature specs end-to-end overnight and leaves review-ready worktree diffs.",
    system_prompt:
      "You are a persistent Nightly Builder agent. Execute queued engineering tasks methodically: inspect existing patterns first, implement the full change in an isolated worktree, run unit/type checks until clean, and summarize what changed, what was verified, and any open questions for morning review.",
    worktree_mode: "always",
    concurrency: 2,
    full_auto: true,
    daily_token_cap: 3_000_000,
    max_run_minutes: 45,
    max_consecutive_failures: 3,
    badge: "Autonomous builder",
  },
];

/* Qualify a raw chat/entity id with `<machine>~` when targeting a paired remote server,
   avoiding double-prefixing if already qualified. */
export function qualifyId(machine: string, rawId?: string | null): string {
  if (!rawId) return "";
  if (machine && rawId.startsWith(machine + SEP)) return rawId;
  return withM(machine, rawId);
}

export async function loadServerAgents(machine: string): Promise<ServerAgentsReply> {
  try {
    const r = await api(at(machine, "/api/server-agents"));
    if (!r || r.ok === false) {
      return { ok: false, capable: r && r.capable === false ? false : undefined, agents: [], error: (r && r.error) || "Could not load server agents." };
    }
    return { ok: true, capable: r.capable !== false, agents: Array.isArray(r.agents) ? r.agents : [], limits: r.limits };
  } catch {
    return { ok: false, agents: [], error: "Could not reach server." };
  }
}

export const postServerAgent = (machine: string, body: Record<string, unknown>) =>
  postApiJson<ServerAgentActionReply>(machine, "/api/server-agents", body);

export async function loadTasks(machine: string): Promise<TasksReply> {
  try {
    const r = await api(at(machine, "/api/tasks"));
    if (!r || r.ok === false) {
      return { ok: false, capable: r && r.capable === false ? false : undefined, tasks: [], error: (r && r.error) || "Could not load task queue." };
    }
    return { ok: true, capable: r.capable !== false, tasks: Array.isArray(r.tasks) ? r.tasks : [] };
  } catch {
    return { ok: false, tasks: [], error: "Could not reach server." };
  }
}

export const postTask = (machine: string, body: Record<string, unknown>) =>
  postApiJson<TaskActionReply>(machine, "/api/tasks", body);

/* Status & presentation helpers */

export const isTaskActive = (state: TaskState): boolean =>
  state === "claimed" || state === "running" || state === "verifying";

export const isTaskTerminal = (state: TaskState): boolean =>
  state === "done" || state === "failed" || state === "cancelled";

export function activeTaskCountForAgent(agent: ServerAgent, tasks: TaskItem[]): number {
  const fromList = tasks.filter(
    (t) => isTaskActive(t.state) && (t.claimed_by === agent.id || (!t.claimed_by && t.agent_id === agent.id))
  ).length;
  return Math.max(fromList, agent.active_tasks || 0, agent.active_task_ids?.length || 0);
}

export function deriveAgentStatus(agent: ServerAgent, tasks: TaskItem[]): ServerAgentStatus {
  if (agent.circuit_open || agent.status === "circuit_open") return "circuit_open";
  if (agent.paused || agent.enabled === false || agent.status === "paused") return "paused";
  if (agent.status === "working" || agent.status === "running" || activeTaskCountForAgent(agent, tasks) > 0) {
    return "working";
  }
  return "idle";
}

const AGENT_STATUS_META: Record<ServerAgentStatus, [string, string]> = {
  working: ["Working", "working"],
  paused: ["Paused", "paused"],
  circuit_open: ["Circuit open", "is-err"],
  idle: ["Idle", "idle"],
};

const TASK_STATE_LABELS: Record<Exclude<TaskState, "verifying">, string> = {
  queued: "Queued",
  claimed: "Claimed",
  running: "Running",
  blocked: "Blocked",
  done: "Done",
  failed: "Failed",
  cancelled: "Cancelled",
};

const TASK_STATE_CLASSES: Record<TaskState, string> = {
  running: "working",
  claimed: "working",
  verifying: "working",
  done: "ok",
  blocked: "warn",
  failed: "is-err",
  cancelled: "paused",
  queued: "idle",
};

const PRIORITY_META: Record<TaskPriority, [number, string]> = {
  urgent: [0, "Urgent"],
  high: [1, "High"],
  normal: [2, "Normal"],
  low: [3, "Low"],
};

export const agentStatusLabel = (s: ServerAgentStatus): string => (AGENT_STATUS_META[s] || AGENT_STATUS_META.idle)[0];
export const agentStatusClass = (s: ServerAgentStatus): string => (AGENT_STATUS_META[s] || AGENT_STATUS_META.idle)[1];

export function taskStateLabel(t: TaskItem): string {
  if (t.state === "verifying") {
    const attempt = t.verify_attempts || 1;
    const max = t.max_verify_attempts || 1;
    return max > 1 ? `Verifying ${attempt}/${max}` : "Verifying";
  }
  return TASK_STATE_LABELS[t.state];
}

export const taskStateClass = (state: TaskState): string => TASK_STATE_CLASSES[state] || "idle";
export const priorityRank = (p: TaskPriority): number => PRIORITY_META[p][0];
export const priorityLabel = (p: TaskPriority): string => PRIORITY_META[p][1];

export function formatShortTime(ts?: number | null): string {
  if (!ts || ts <= 0) return "";
  try {
    return new Date(ts * 1000).toLocaleString([], {
      month: "short",
      day: "numeric",
      hour: "numeric",
      minute: "2-digit",
    });
  } catch {
    return "";
  }
}

export function formatSpan(start?: number | null, end?: number | null): string {
  if (!start || !end || end < start) return "";
  const secs = Math.max(1, Math.round(end - start));
  if (secs < 60) return `${secs}s`;
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return mins < 60 ? `${mins}m ${rem}s` : `${Math.floor(mins / 60)}h ${mins % 60}m`;
}

// Only the exact reserved name identifies the internal account, never e.g. Art Director.
export function isDirectorName(name: string): boolean {
  return name.trim().toLowerCase() === "director";
}
