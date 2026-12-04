/* Always-On Server Agents & Durable Task Queue client types and machine-aware API helpers.
   Every call routes through `at(machine, path)` so Desktop Fridae controls paired Linux servers
   seamlessly and Headless Linux Web UI hits its local host when `machine === ""`. */
import { api } from "../api";
import { at, SEP, withM } from "../remote/route";

export type TaskPriority = "urgent" | "high" | "normal" | "low";

export type TaskState =
  | "queued"
  | "claimed"
  | "running"
  | "verifying"
  | "blocked"
  | "done"
  | "failed"
  | "cancelled";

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

export type ServerAgent = {
  id: string;
  name: string;
  role_summary: string;
  system_prompt: string;
  ai?: string | null;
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
  chat_id?: string | null;
  last_chat_id?: string | null;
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

export type SyncKnowledgeReply = {
  ok: boolean;
  pushed?: number;
  pulled?: number;
  synced?: number;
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
      "You are the user's permanent always-on Project Director and Lead living on this Linux server. Whenever the user drops random tidbits, ideas, server info, preferences, or architecture notes, immediately organize and save them into Fridae's persistent Knowledge Vault (rbx_vault action 'note') and your Notepad. Keep track of every project, spin up parallel swarms via rbx_team whenever useful, and coordinate chats across projects cleanly.",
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
    return {
      ok: true,
      capable: r.capable !== false,
      agents: Array.isArray(r.agents) ? r.agents : [],
      limits: r.limits,
    };
  } catch {
    return { ok: false, agents: [], error: "Could not reach server." };
  }
}

export async function postServerAgent(
  machine: string,
  body: Record<string, unknown>
): Promise<ServerAgentActionReply> {
  try {
    const r = await api(at(machine, "/api/server-agents"), body);
    if (!r) return { ok: false, error: "Could not reach server." };
    return r as ServerAgentActionReply;
  } catch {
    return { ok: false, error: "Could not reach server." };
  }
}

export async function loadTasks(machine: string): Promise<TasksReply> {
  try {
    const r = await api(at(machine, "/api/tasks"));
    if (!r || r.ok === false) {
      return { ok: false, capable: r && r.capable === false ? false : undefined, tasks: [], error: (r && r.error) || "Could not load task queue." };
    }
    return {
      ok: true,
      capable: r.capable !== false,
      tasks: Array.isArray(r.tasks) ? r.tasks : [],
    };
  } catch {
    return { ok: false, tasks: [], error: "Could not reach server." };
  }
}

export async function postTask(
  machine: string,
  body: Record<string, unknown>
): Promise<TaskActionReply> {
  try {
    const r = await api(at(machine, "/api/tasks"), body);
    if (!r) return { ok: false, error: "Could not reach server." };
    return r as TaskActionReply;
  } catch {
    return { ok: false, error: "Could not reach server." };
  }
}

export async function syncMachineKnowledge(machine: string): Promise<SyncKnowledgeReply> {
  if (!machine) return { ok: false, error: "Select a paired server to sync with." };
  try {
    const [remoteExp, localExp] = await Promise.all([
      api(at(machine, "/api/learning/sync/export")),
      api("/api/learning/sync/export"),
    ]);
    if (!remoteExp || remoteExp.ok === false) return { ok: false, error: (remoteExp && remoteExp.error) || "Could not read server knowledge." };
    if (!localExp || localExp.ok === false) return { ok: false, error: (localExp && localExp.error) || "Could not read local knowledge." };
    const [pulledRes, pushedRes] = await Promise.all([
      api("/api/learning/sync/import", remoteExp),
      api(at(machine, "/api/learning/sync/import"), localExp),
    ]);
    if (!pulledRes || pulledRes.ok === false) {
      return { ok: false, error: (pulledRes && pulledRes.error) || "Could not import server knowledge locally." };
    }
    if (!pushedRes || pushedRes.ok === false) {
      return { ok: false, error: (pushedRes && pushedRes.error) || "Could not push local knowledge to server." };
    }
    const pulled = (pulledRes.merged_rules || 0) + (pulledRes.merged_notes || 0) + (pulledRes.about_you_updated ? 1 : 0);
    const pushed = (pushedRes.merged_rules || 0) + (pushedRes.merged_notes || 0) + (pushedRes.about_you_updated ? 1 : 0);
    return { ok: true, pulled, pushed, synced: pulled + pushed };
  } catch {
    return { ok: false, error: "Could not sync knowledge." };
  }
}

export async function triggerSynthesis(machine: string): Promise<SynthesizeReply> {
  try {
    const r = await api(at(machine, "/api/learning/synthesize"), {});
    if (!r) return { ok: false, error: "Could not reach server." };
    return r as SynthesizeReply;
  } catch {
    return { ok: false, error: "Could not run synthesis." };
  }
}

/* Status & presentation helpers */

export function isTaskActive(state: TaskState): boolean {
  return state === "claimed" || state === "running" || state === "verifying";
}

export function isTaskTerminal(state: TaskState): boolean {
  return state === "done" || state === "failed" || state === "cancelled";
}

export function activeTaskCountForAgent(agent: ServerAgent, tasks: TaskItem[]): number {
  const fromList = tasks.filter(
    (t) => isTaskActive(t.state) && (t.claimed_by === agent.id || (!t.claimed_by && t.agent_id === agent.id))
  ).length;
  const fromField = Math.max(agent.active_tasks || 0, agent.active_task_ids?.length || 0);
  return Math.max(fromList, fromField);
}

export function deriveAgentStatus(agent: ServerAgent, tasks: TaskItem[]): ServerAgentStatus {
  if (agent.circuit_open || agent.status === "circuit_open") return "circuit_open";
  if (agent.paused || agent.enabled === false || agent.status === "paused") return "paused";
  if (agent.status === "working" || agent.status === "running" || activeTaskCountForAgent(agent, tasks) > 0) {
    return "working";
  }
  return "idle";
}

export function agentStatusLabel(s: ServerAgentStatus): string {
  switch (s) {
    case "working": return "Working";
    case "paused": return "Paused";
    case "circuit_open": return "Circuit open";
    default: return "Idle";
  }
}

export function agentStatusClass(s: ServerAgentStatus): string {
  switch (s) {
    case "working": return "working";
    case "paused": return "paused";
    case "circuit_open": return "is-err";
    default: return "idle";
  }
}

export function taskStateLabel(t: TaskItem): string {
  switch (t.state) {
    case "queued": return "Queued";
    case "claimed": return "Claimed";
    case "running": return "Running";
    case "verifying": {
      const attempt = t.verify_attempts || 1;
      const max = t.max_verify_attempts || 1;
      return max > 1 ? `Verifying ${attempt}/${max}` : "Verifying";
    }
    case "blocked": return "Blocked";
    case "done": return "Done";
    case "failed": return "Failed";
    case "cancelled": return "Cancelled";
  }
}

export function taskStateClass(state: TaskState): string {
  switch (state) {
    case "running":
    case "claimed":
    case "verifying":
      return "working";
    case "done":
      return "ok";
    case "blocked":
      return "warn";
    case "failed":
      return "is-err";
    case "cancelled":
      return "paused";
    default:
      return "idle";
  }
}

export function priorityRank(p: TaskPriority): number {
  switch (p) {
    case "urgent": return 0;
    case "high": return 1;
    case "normal": return 2;
    case "low": return 3;
  }
}

export function priorityLabel(p: TaskPriority): string {
  switch (p) {
    case "urgent": return "Urgent";
    case "high": return "High";
    case "normal": return "Normal";
    case "low": return "Low";
  }
}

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
