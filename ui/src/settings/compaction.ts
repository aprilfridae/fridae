/* Compaction is one setting for all your computers. A chat compacts on the computer it runs on, so a change made here is
   saved on every paired computer too, and Settings names the ones that still have their own. */
import { api } from "../api";
import { at } from "../remote/route";
import type { Machine } from "../store";
import { post } from "../util";

export type Compaction = { idle: string; after: number | null };
export type Saved = { error: string; saved: Record<string, Compaction>; missed: string[] };
const ANSWER_WAIT = 8000;

/* what a computer's status says about it; null from a version without the setting */
export const compactionOf = (s: any): Compaction | null =>
  s && ("compact_idle" in s || "compact_after" in s)
    ? { idle: s.compact_idle || "on_return", after: typeof s.compact_after === "number" ? s.compact_after : null } : null;

/* A setting saved on another computer: its answer, or null. One that stops answering counts as missed, so it never holds
   the page up. */
export function tell(id: string, path: string, change: object): Promise<any> {
  return new Promise((done) => {
    const late = setTimeout(() => done(null), ANSWER_WAIT);
    api(at(id, path), change).then((r) => (r?.ok ? r : null), () => null).then((r) => { clearTimeout(late); done(r); });
  });
}

/* Resolves to what that computer now uses. */
export const saveOn = (id: string, change: Partial<Compaction>): Promise<Compaction | null> => tell(id, "/api/compact-settings", change).then(compactionOf);

export async function saveCompaction(change: Partial<Compaction>, machines: Machine[]): Promise<Saved> {
  const r = await post("/api/compact-settings", change), out: Saved = { error: "", saved: {}, missed: [] };
  if (!r?.ok) return { ...out, error: r?.error || "Could not save this setting." };
  await Promise.all(machines.map(async (m) => { const now = m.online && await saveOn(m.id, change); if (now) out.saved[m.id] = now; }));
  out.missed = machines.filter((m) => !out.saved[m.id]).map((m) => m.id);
  return out;
}

/* `seen`: what each paired computer answered; one that is offline or has not answered is in neither list */
export function elsewhere(mine: Compaction, seen: Record<string, Compaction | null>, machines: Machine[]) {
  const told = machines.filter((m) => m.online && seen[m.id]);
  const follows = (m: Machine) => seen[m.id]!.after === mine.after && seen[m.id]!.idle === mine.idle;
  return { same: told.filter(follows), other: told.filter((m) => !follows(m)) };
}
