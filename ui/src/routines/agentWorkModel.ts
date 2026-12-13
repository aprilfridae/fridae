import type { TaskItem } from "../agents/agents";
import type { Routine, Schedule } from "./routines";

// Only the server's fallback agent gets older records without an explicit owner.
export function tasksForAgent(tasks: TaskItem[], agentId: string, includeUnassigned = false): TaskItem[] {
  return tasks.filter((task) => {
    const owner = task.claimed_by?.trim() || task.agent_id?.trim();
    return !!agentId && (owner ? owner === agentId : includeUnassigned);
  });
}

export function plansForAgent(plans: Routine[], agentId: string, includeUnassigned = false): Routine[] {
  return plans.filter((plan) => {
    const owner = plan.agent_id?.trim();
    return !!agentId && (owner ? owner === agentId : includeUnassigned);
  });
}

const pad = (n: number) => String(n).padStart(2, "0");
const localInput = (ts: number) => {
  const d = new Date(ts * 1000);
  const stamp = d.getFullYear() + "-" + pad(d.getMonth() + 1) + "-" + pad(d.getDate());
  return stamp + "T" + pad(d.getHours()) + ":" + pad(d.getMinutes()) + (d.getSeconds() ? ":" + pad(d.getSeconds()) : "");
};

// Calendar schedules use the server's wall clock. One-off runs are absolute
// timestamps, which the date/time field presents in the viewer's local time.
export function scheduleDraft(s?: Schedule) {
  const calendar = s?.kind === "daily" || s?.kind === "weekly" ? s : null;
  return {
    kind: s?.kind ?? "daily" as Schedule["kind"],
    time: calendar ? pad(calendar.hour) + ":" + pad(calendar.minute) : "09:00",
    days: calendar?.days || [],
    minutes: s?.kind === "interval" ? String(s.every_minutes) : "60",
    expr: s?.kind === "cron" ? s.expr : "",
    once: s?.kind === "once" ? localInput(s.at) : "",
  };
}

export type ScheduleDraft = ReturnType<typeof scheduleDraft>;

export function toSchedule(d: ScheduleDraft, now = Date.now() / 1000): Schedule | null {
  const { kind, days } = d;
  switch (kind) {
    case "manual": return { kind };
    case "interval": {
      const n = Number(d.minutes);
      return Number.isInteger(n) && n >= 1 && n <= 43200 ? { kind, every_minutes: n } : null;
    }
    case "cron": return d.expr.trim() ? { kind, expr: d.expr.trim() } : null;
    case "once": {
      const at = Date.parse(d.once) / 1000;
      return Number.isFinite(at) && at > now ? { kind, at } : null;
    }
    case "daily":
    case "weekly": {
      if (!/^([01]\d|2[0-3]):[0-5]\d$/.test(d.time) || (kind === "weekly" && !days.length)) return null;
      const [hour, minute] = d.time.split(":").map(Number);
      return { kind, hour, minute, days };
    }
  }
}
