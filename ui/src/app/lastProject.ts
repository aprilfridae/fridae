/* The two projects the user was in last, for the key that goes back and forth between them. "" is chats with no project;
   pages that belong to no project (Overview, a new project's page) do not count as leaving one. */
import { store } from "../store";

const KEY = "fridae_last_projects";
type Two = { cur: string | null; prev: string | null };

export function visit(two: Two, proj: string | null): Two {
  return proj === null || proj === two.cur ? two : { cur: proj, prev: two.cur };
}
/** Where the key goes: back into the project left for a page of no project, else to the other one, if it still exists. */
export function otherProject(two: Two, now: string | null, exists: (key: string) => boolean): string | null {
  const to = now === null ? two.cur : two.prev;
  return to !== null && to !== now && exists(to) ? to : null;
}

let two: Two = { cur: null, prev: null };
try {
  const v = JSON.parse(localStorage.getItem(KEY) || "null");
  if (v && typeof v === "object") two = { cur: typeof v.cur === "string" ? v.cur : null, prev: typeof v.prev === "string" ? v.prev : null };
} catch {}
store.subscribe(() => {
  const next = visit(two, store.get().nav.proj);
  if (next === two) return;
  two = next;
  try { localStorage.setItem(KEY, JSON.stringify(two)); } catch {}
});
export const lastProject = (exists: (key: string) => boolean) => otherProject(two, store.get().nav.proj, exists);
