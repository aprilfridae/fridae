/* What the user can do with a job from the Jobs menu, and when. The server decides in the end (app-rs/src/manager). */
import { cell } from "../store";
import { host } from "../host";
import { askManager, type Job, type Manager } from "./model";

export const keyOfJob = (m: Manager, j: Job) => m.key + ":" + j.id;
/** What the Bot does itself has no chat to send on or to stop, and a computer that sleeps hears neither. */
const reached = (m: Manager, j: Job) => !!m.acts && !j.own && !!j.chat && !j.far?.asleep;
export const canRetry = (m: Manager, j: Job) => (j.state === "failed" || j.state === "stopped") && reached(m, j);
export const canStop = (m: Manager, j: Job) => j.state === "working" && reached(m, j);
/** One that another job waits for stays. */
export const canDismiss = (m: Manager, j: Job) => ["failed", "stopped", "done"].includes(j.state) && !m.jobs.some((x) => x.state === "waiting" && x.after.includes(j.id));

/** How long what was done can be taken back. */
export const UNDO_MS = 6000;
/** Dismissed a moment ago. The server hears of it when Undo is over, as it can't put a job back. */
export const dismissed = cell<Record<string, ReturnType<typeof setTimeout>>>({});
const forget = (k: string) => { const { [k]: _, ...rest } = dismissed.get(); dismissed.set(rest); };
export function dismiss(m: Manager, j: Job, after = UNDO_MS) {
  const k = keyOfJob(m, j);
  clearTimeout(dismissed.get()[k]);
  dismissed.set({ ...dismissed.get(), [k]: setTimeout(async () => {
    const r = await askManager(m.key, { action: "job", id: j.id, state: "drop" });
    forget(k);
    if (!r.ok) host.say(r.error || "That job could not be dismissed.");
  }, after) });
}
export function keep(m: Manager, j: Job) { const k = keyOfJob(m, j); clearTimeout(dismissed.get()[k]); forget(k); }

/** The question to have in front over the message box: "Answer" in the menu leads to it. */
export const frontCard = cell("");
