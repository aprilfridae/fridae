/* What the webhook form sends, and how a webhook's deliveries read. A webhook starts a task, or a routine by its own rules
   (app-rs/src/webhook_routines.rs). */
import type { TaskPriority, WebhookDelivery } from "./integrationsCatalog";

export type WebhookForm = {
  name: string; priority: TaskPriority; project: string; prompt: string;
  /** the routine it starts; "" for a task */ routine: string;
  /** one on each line */ filters: string;
  /** seconds, as the list has them */ merge: string; mergeBy: string;
  /** the payload's field that names a delivery; "" for the sender's header */ sameBy: string;
  /** minutes, as the list has them */ age: string;
};

export const NEW_WEBHOOK: WebhookForm = {
  name: "", priority: "normal", project: "", prompt: "Handle incoming webhook event:\n\n{{payload}}",
  routine: "", filters: "", merge: "0", mergeBy: "", sameBy: "", age: "1440",
};
export const MERGE: [string, string][] = [["0", "No, one run for each"], ["10", "Within 10 seconds"], ["60", "Within 1 minute"], ["300", "Within 5 minutes"], ["3600", "Within 1 hour"]];
export const AGE: [string, string][] = [["15", "15 minutes"], ["60", "1 hour"], ["1440", "1 day"], ["10080", "7 days"], ["0", "Never"]];

export function inboundPayload(f: WebhookForm): Record<string, unknown> {
  const both = { action: "create_inbound", name: f.name.trim(), prompt_template: f.prompt.trim() || "{{payload}}" };
  if (!f.routine) return { ...both, agent_id: null, priority: f.priority, project: f.project || null };
  const merge = Number(f.merge) || 0;
  return {
    ...both, routine_id: f.routine,
    filters: f.filters.split(/\r?\n/).map((l) => l.trim()).filter(Boolean),
    replay_key: f.sameBy.trim() || null,
    coalesce_seconds: merge, coalesce_key: (merge && f.mergeBy.trim()) || null,
    max_age_minutes: Number(f.age) || 0,
  };
}

const CAME: Record<string, string> = {
  queued: "Waits for the routine", merged: "Merged into one run", started: "Started the routine", duplicate: "Came before, not run again",
  filtered: "Left out", paused: "Refused, the routine is paused", full: "Refused, too many wait", expired: "Dropped, it waited too long",
  failed: "Could not start",
};
const DOT: Record<string, string> = { started: "ok", queued: "working", merged: "working", failed: "is-err", paused: "warn", full: "warn", expired: "warn" };
/** What came of a delivery, and its dot. */
export function came(d: WebhookDelivery): [string, string] {
  const words = CAME[d.status] || d.status;
  if (d.status === "filtered" && d.note) return d.event === "ping" ? [d.note, "ok"] : [`${words}, it needs ${d.note}`, ""];
  return [d.status === "failed" && d.note ? `${words}: ${d.note}` : words, DOT[d.status] || ""];
}

/** What people start routines with from GitHub: the filters, and what to tick there. (Each is tried against GitHub's own
    examples in webhook_routines.rs.) */
export const GITHUB = [
  { id: "pr", name: "Pull request opened or updated", tick: "Pull requests", filters: "event = pull_request\naction = opened | reopened | synchronize | ready_for_review" },
  { id: "issue", name: "Issue opened", tick: "Issues", filters: "event = issues\naction = opened" },
  { id: "comment", name: "Comment on an issue or pull request", tick: "Issue comments", filters: "event = issue_comment\naction = created" },
  { id: "checks", name: "Checks that failed", tick: "Check suites", filters: "event = check_suite\ncheck_suite.conclusion = failure | timed_out" },
  { id: "push", name: "Push to main", tick: "Pushes", filters: "event = push\nref = refs/heads/main\ndeleted = false" },
];
export const forGithub = (id: string) => ({ filters: GITHUB.find((g) => g.id === id)?.filters || "" });
/** The choice that these filters are; "" once they are the user's own. */
export const githubOf = (filters: string) => GITHUB.find((g) => g.filters === filters.trim())?.id || "";
