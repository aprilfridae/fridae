/* Deleting a project on every computer it is on. This computer's app does it for all of them, and asks again later for one
   that is away (app-rs/src/project_delete.rs). */
import { api } from "../api";
import { bare, machineOf } from "../remote/route";
import { store, type Project } from "../store";
import { noSlash } from "../util";

/** Where a project is, as its sidebar row has it: the copy that was picked, and those of the same name on other computers. */
export function copiesOf(path: string, projects: Project[]): string[] {
  const key = (x: Project) => (x.name || "").trim().toLowerCase();
  const pr = projects.find((x) => x.path === path) || projects.find((x) => noSlash(x.path) === noSlash(path));
  if (!pr) return [path];
  return [pr.path, ...projects.filter((x) => key(pr) && key(x) === key(pr) && machineOf(x.path) !== machineOf(pr.path)).map((x) => x.path)];
}

export async function deleteCopies(name: string, paths: string[]): Promise<{ ok: boolean; said: string }> {
  let r: any;
  try { r = await api("/api/project-delete", { name, copies: paths.map((p) => ({ machine: machineOf(p), path: bare(p) })) }); }
  catch { return { ok: false, said: "The app did not answer." }; }
  if (r?.ok) return { ok: true, said: r.said || `${name} is deleted.` };
  if (r?.error !== "not found") return { ok: false, said: r?.error || "That did not work." };
  /* this page can be newer than the app it is on (it is sent on ahead): that app deletes one copy at a time */
  for (const path of paths) {
    const ask = (trash: boolean) => api("/api/project", { action: "delete", path, trash }).catch(() => null);
    let one = await ask(true);
    if (/no longer there|no way to move/.test(one?.error || "")) one = await ask(false);
    if (!one?.ok && !/not one of your projects/.test(one?.error || "")) return { ok: false, said: one?.error || "The app did not answer." };
  }
  return { ok: true, said: `${name} is deleted.` };
}

/** What the user is about to lose, in a sentence. `where`: the computers, when it is on more than this one. */
export const goes = (where: string[]) =>
  `This deletes its folder with every file in it, its chats and its Bot or lead${where.length ? ", on " + (where.length > 1 ? where.slice(0, -1).join(", ") + " and " : "") + where[where.length - 1] : ""}.`;

export const projectNamed = (path: string) => store.get().projects.find((x) => x.path === path)?.name || bare(path).split(/[\\/]/).filter(Boolean).pop() || "Project";
