/* Where a project's Bot or lead is made: a project on the Linux server gets a Bot there, any other a lead where it is. */
import { findProjectOnMachine } from "../remote/remote";
import { machineOf, withM } from "../remote/route";
import { askManager, managerOf, type Manager } from "./model";
import { kindOf, servers, type Kind } from "./servers";

/** The project one is made for: the server's copy when there is one, else the project itself. */
export function placeFor(project: string): string {
  const all = servers();
  if (all.some((s) => s.m === machineOf(project))) return project;
  // (one that is on goes first)
  for (const s of all) { const p = findProjectOnMachine(project, s.m)?.path; if (p) return p; }
  return project;
}
/** The Bot or lead a project has, here or on the server. */
export const leadFor = (project: string): Manager | null => managerOf(project) || managerOf(placeFor(project));
/** Which of the two the project has, or would get. */
export const kindFor = (project: string): Kind => kindOf(leadFor(project)?.project || placeFor(project));

export type Made = { ok: boolean; error?: string; chat: string };
/** Makes a project's first one (`on`), or another one (`add`). */
export async function makeBot(project: string, body: Record<string, unknown>): Promise<Made> {
  const no = (error: string): Made => ({ ok: false, error, chat: "" });
  const key = placeFor(project), m = machineOf(key), s = servers().find((x) => x.m === m);
  if (s && !s.online) return no(`${s.name} can't be reached right now, and this project is on it. Try again when it's back.`);
  const r = await askManager(key, body);
  if (!r?.ok) return no(r?.error || `The ${kindOf(key)} could not be made.`);
  return { ok: true, chat: r.manager?.chat ? withM(m, r.manager.chat) : managerOf(key)?.chat || "" };
}
