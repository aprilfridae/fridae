/* What the server says of itself, its log and its routines (app-rs/src/console.rs). */
import { api } from "../api";
import { cell } from "../store";
import { quiet } from "../util";

export type Work = { kind: "chat" | "script"; name: string };
export type Server = {
  name: string; version: string; started_at: number; now: number; cursor: number; errors: number; paired: number; working: Work[];
  disk: { free_bytes: number; total_bytes: number; used_bytes: number };
  restart: { can: boolean; waiting: boolean };
  web: { listens: "network" | "here" | "one"; port: number; urls: string[]; hosts: string[]; signed_in: number } | null;
};
export const server = cell<Server | null>(null);
/** "": it answers. "restarting": it was asked to start again. "gone": it does not answer. */
export const line = cell<"" | "restarting" | "gone">("");

let asked = 0, misses = 0, newest = 0;
let leaving = false;
/** Load the page again. Once: another reload would only break off the one on its way, and the page would never come. */
export function loadAgain() { if (!leaving) { leaving = true; location.reload(); } }
export const isLeaving = () => leaving;
/** The number of the server's newest event when it was last asked: listening from there misses nothing that is not shown. */
export const newestEvent = () => newest;
/** Asks the server how it is; false when it did not answer. */
export async function loadServer(): Promise<boolean> {
  if (leaving) return true;
  const mine = ++asked;
  let r: any = null;
  try { r = await api("/api/console"); } catch {}
  if (mine !== asked) return !!r?.ok;
  if (!r?.ok) {
    // (one missed answer is nothing to speak of)
    if (++misses > 1 && line.get() === "") line.set("gone");
    return false;
  }
  misses = 0; newest = r.cursor || 0;
  const was = server.get();
  // it started again: another version of this page may have come with it, and it knows nothing this page was told
  if (was && was.started_at !== r.started_at) { loadAgain(); return true; }
  if (line.get() === "gone") line.set("");
  if (JSON.stringify({ ...was, now: 0, cursor: 0 }) !== JSON.stringify({ ...r, now: 0, cursor: 0 })) server.set(r);
  return true;
}

export async function restart(when: "idle" | "now" | "cancel"): Promise<string> {
  const r = await quiet("/api/console/restart", { when });
  if (!r?.ok) return r?.error || "Could not reach the server.";
  if (r.restarting) line.set("restarting");
  await loadServer();
  return "";
}

export type LogLine = { at: number | null; level: "" | "warn" | "error"; text: string };
export type Log = { from: "journal" | "errors"; lines: LogLine[]; errors: LogLine[] };
export const log = cell<Log | null>(null);
export async function loadLog() { const r = await quiet("/api/console/logs"); if (r?.ok) log.set(r); }

export type Routine = {
  id: string; name: string; enabled: boolean; schedule: string; project: string | null; last: number | null; next: number | null;
  status: string | null; error: string | null; gave_up: boolean; running: boolean; availability: string | null;
};
export const routines = cell<Routine[] | null>(null);
export async function loadRoutines() { const r = await quiet("/api/routines"); if (r?.ok) routines.set(r.routines); }
export async function tellRoutine(id: string, action: "toggle" | "run_now" | "stop", enabled?: boolean): Promise<string> {
  const r = await quiet("/api/routines", { action, id, enabled });
  if (r?.ok) routines.set(r.routines);
  return r?.ok ? "" : r?.error || "Could not reach the server.";
}
