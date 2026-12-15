/* Server agent types shared by the Integrations and Connections screens. */

export type TaskPriority = "urgent" | "high" | "normal" | "low";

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
  worktree_mode: "per_task" | "always" | "off";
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

const PRIORITY_META: Record<TaskPriority, [number, string]> = {
  urgent: [0, "Urgent"],
  high: [1, "High"],
  normal: [2, "Normal"],
  low: [3, "Low"],
};

export const priorityLabel = (p: TaskPriority): string => PRIORITY_META[p][1];
