/* Which conversations have an unsent draft, for the sidebar: chat ids, and "new:<project>" for a project's new chat. */
import { cell } from "../store";

export const NEW = "new:";
export const draftMarks = cell<ReadonlySet<string>>(new Set());
export function markDrafts(keys: string[]) {
  const was = draftMarks.get();
  if (was.size !== keys.length || keys.some((k) => !was.has(k))) draftMarks.set(new Set(keys));
}
