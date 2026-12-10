/* Routines client state & API calls (GET/POST /api/routines, optionally routed to a paired server via /m/<machine>). */
import { api } from "../api";
import { formatShortTime, formatSpan } from "../agents/agents";
import { postApiJson } from "../agents/shared";
import { at, bare, withM } from "../remote/route";
import { store } from "../store";

export type Schedule =
  | { kind: "interval"; every_minutes: number }
  | { kind: "daily"; hour: number; minute: number; days: number[] }
  | { kind: "weekly"; hour: number; minute: number; days: number[] }
  | { kind: "cron"; expr: string }
  | { kind: "once"; at: number }
  | { kind: "manual" };

export type PipelineStage = {
  name: string;
  prompt: string;
  verify_cmd?: string | null;
  max_retries?: number;
  fresh_context?: boolean;
  model?: string | null;
  effort?: string | null;
  on_fail?: "stop" | "continue";
};

export type StageResult = {
  name: string;
  status: string;
  attempts: number;
  duration_secs: number;
  summary?: string | null;
  error?: string | null;
};

export type RunRecord = {
  id: string;
  started_at: number;
  finished_at?: number | null;
  status: string;
  chat_id?: string | null;
  trigger: string;
  summary?: string | null;
  error?: string | null;
  worktree_branch?: string | null;
  stage_index?: number | null;
  stages_total?: number | null;
  stage_name?: string | null;
  stage_results?: StageResult[];
};

export type PreCheckMode = "on_change" | "on_nonzero";

export type Routine = {
  id: string;
  name: string;
  enabled: boolean;
  project?: string | null;
  schedule: Schedule;
  schedule_label?: string;
  effective_interval_minutes?: number | null;
  prompt: string;
  skills: string[];
  ai?: string | null;
  model?: string | null;
  effort?: string | null;
  full_auto: boolean;
  notify: boolean;
  grace_minutes: number;
  pre_check?: string | null;
  pre_check_mode?: PreCheckMode;
  last_digest?: string | null;
  watch_backoff?: boolean;
  backoff_step?: number;
  worktree?: boolean;
  worktree_branch?: string | null;
  context_from?: string[];
  max_consecutive_failures?: number;
  consecutive_failures?: number;
  circuit_open?: boolean;
  max_run_minutes?: number;
  repeat?: number | null;
  repeat_completed?: number;
  catch_up?: boolean | null;
  no_agent?: boolean;
  monitor_url?: string | null;
  deliver?: string | null;
  stages?: PipelineStage[];
  notepad: Record<string, string>;
  notepad_bytes?: number;
  created_at: number;
  updated_at: number;
  next_run_at?: number | null;
  last_run_at?: number | null;
  last_status?: string | null;
  last_error?: string | null;
  last_chat_id?: string | null;
  running_chat_id?: string | null;
  runs: RunRecord[];
};

export type Blueprint = {
  id: string;
  title: string;
  tagline: string;
  icon: string;
  schedule: Schedule;
  schedule_label: string;
  full_auto: boolean;
  grace_minutes: number;
  pre_check?: string | null;
  pre_check_mode?: PreCheckMode;
  watch_backoff?: boolean;
  worktree?: boolean;
  max_consecutive_failures?: number;
  max_run_minutes?: number;
  prompt: string;
};

export type RoutinesSnapshot = {
  ok: boolean;
  error?: string;
  routines: Routine[];
  blueprints: Blueprint[];
  limits?: {
    max_notepad_keys: number;
    max_notepad_value_bytes: number;
    max_notepad_total_bytes: number;
    max_runs: number;
  };
};

export type PreCheckTestResult = {
  ok: boolean;
  exit_code?: number;
  digest?: string;
  output?: string;
  timed_out?: boolean;
  duration_ms?: number;
  error?: string;
};

let loadTimer = 0;
let activeMachine = "";

export const setRoutinesMachine = (m: string) => { activeMachine = m || ""; };
export const getRoutinesMachine = (): string => activeMachine;

function qualifyRoutine(machine: string, r: Routine): Routine {
  if (!machine) return r;
  return {
    ...r,
    project: r.project ? withM(machine, r.project) : r.project,
    last_chat_id: r.last_chat_id ? withM(machine, r.last_chat_id) : r.last_chat_id,
    running_chat_id: r.running_chat_id ? withM(machine, r.running_chat_id) : r.running_chat_id,
    runs: (r.runs || []).map((run) => ({ ...run, chat_id: run.chat_id ? withM(machine, run.chat_id) : run.chat_id })),
  };
}

function applySnap(r: any, machine = activeMachine): RoutinesSnapshot | null {
  if (!r || !r.ok || !Array.isArray(r.routines)) return null;
  const snap: RoutinesSnapshot = {
    ok: true,
    routines: r.routines.map((it: Routine) => qualifyRoutine(machine, it)),
    blueprints: Array.isArray(r.blueprints) ? r.blueprints : [],
    limits: r.limits,
  };
  if (machine === activeMachine) store.set({ routines: snap });
  return snap;
}

export async function loadRoutines(machine = activeMachine): Promise<RoutinesSnapshot | null> {
  try {
    return applySnap(await api(at(machine, "/api/routines")), machine);
  } catch {
    return null;
  }
}

export function loadRoutinesSoon() {
  clearTimeout(loadTimer);
  loadTimer = setTimeout(() => { void loadRoutines(activeMachine); }, 80) as unknown as number;
}

async function postRoutine(body: Record<string, unknown>, machine = activeMachine): Promise<RoutinesSnapshot & { error?: string }> {
  const clean = machine && typeof body.project === "string" ? { ...body, project: bare(body.project) } : body;
  const r = await api(at(machine, "/api/routines"), clean);
  if (r && r.ok) applySnap(r, machine);
  return r;
}

export const createRoutine = (data: Record<string, unknown>, machine = activeMachine) => postRoutine({ action: "create", ...data }, machine);
export const updateRoutine = (id: string, data: Record<string, unknown>, machine = activeMachine) => postRoutine({ action: "update", id, ...data }, machine);
export const deleteRoutine = (id: string, machine = activeMachine) => postRoutine({ action: "delete", id }, machine);
export const toggleRoutine = (id: string, enabled: boolean, machine = activeMachine) => postRoutine({ action: "toggle", id, enabled }, machine);
export const runRoutineNow = (id: string, machine = activeMachine) => postRoutine({ action: "run_now", id }, machine);
export const stopRoutine = (id: string, machine = activeMachine) => postRoutine({ action: "stop", id }, machine);
export const setNotepadKey = (id: string, key: string, value: string, machine = activeMachine) => postRoutine({ action: "notepad_set", id, key, value }, machine);
export const delNotepadKey = (id: string, key: string, machine = activeMachine) => postRoutine({ action: "notepad_del", id, key }, machine);
export const clearRoutineRuns = (id?: string, machine = activeMachine) => postRoutine({ action: "clear_runs", id: id || "" }, machine);
export const resetRoutineCircuit = (id: string, machine = activeMachine) => postRoutine({ action: "reset_circuit", id }, machine);

export const testPreCheck = (pre_check: string, project?: string | null, machine = activeMachine) =>
  postApiJson<PreCheckTestResult>(
    machine,
    "/api/routines",
    { action: "test_pre_check", pre_check, project: project ? bare(project) : null },
    "Could not run pre-check."
  );

export const previewSchedule = (schedule: Schedule, machine = activeMachine) =>
  postApiJson<{ ok: boolean; label?: string; next_run_at?: number | null; error?: string }>(
    machine,
    "/api/routines",
    { action: "preview_schedule", schedule },
    "Could not check schedule."
  );

export function formatRelativeFuture(ts?: number | null, nowSecs = Date.now() / 1000): string {
  if (!ts || ts <= 0) return "";
  const diff = Math.round(ts - nowSecs);
  if (diff <= 0) return "due now";
  if (diff < 60) return "in <1m";
  const mins = Math.round(diff / 60);
  if (mins < 60) return `in ${mins}m`;
  const hrs = Math.round(mins / 60);
  return hrs < 48 ? `in ${hrs}h` : `in ${Math.round(hrs / 24)}d`;
}

export const formatClockStamp = (ts?: number | null): string => formatShortTime(ts);
export const formatDuration = (start: number, end?: number | null): string => formatSpan(start, end);
