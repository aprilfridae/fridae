/* Where Bots are made. With a Linux server linked that is the server and nowhere else (app-rs/src/bot_home.rs holds the same rule,
   for whoever asks it some other way). Without one a Bot is made where its project is. */
import { host } from "../host";
import { findProjectOnMachine } from "../remote/remote";
import { bare, machineOf, nameOf, withM } from "../remote/route";
import { store, type State } from "../store";
import { newId, quiet } from "../util";
import { askManager, managerOf, type Manager } from "./model";

export type Server = { m: string; name: string; online: boolean };
/** The Linux servers that this page's computer knows, itself first when it is one. A Mac or a Windows PC is none. */
export function servers(s: Pick<State, "status" | "machines" | "here"> = store.get()): Server[] {
  const own = s.status?.web_mode ? [{ m: "", name: s.here || "This server", online: true }] : [];
  return [...own, ...s.machines.filter((x) => x.server === true && x.paired !== false).map((x) => ({ m: x.id, name: x.name, online: !!x.online })).sort((a, b) => +b.online - +a.online)];
}
export const away = (s: Pick<Server, "name">) => `${s.name} can't be reached right now. Bots live on that server and not on this computer, so try again when it's back.`;

/** Where a project's Bot is made: `key` is the project there, `copy` says its files have to go there first, `error` that it can't be now. */
export type Place = { key: string; on: Server | null; copy?: boolean; error?: string };
export function placeFor(project: string): Place {
  const all = servers(), at = all.find((s) => s.m === machineOf(project));
  if (!all.length) return { key: project, on: null };
  if (at) return at.online ? { key: project, on: at } : { key: project, on: at, error: away(at) };
  const has = all.map((s) => ({ s, path: findProjectOnMachine(project, s.m)?.path as string | undefined })).filter((x) => x.path);
  const best = has.find((x) => x.s.online) || has[0];
  if (best) return best.s.online ? { key: best.path!, on: best.s } : { key: best.path!, on: best.s, error: away(best.s) };
  return all[0].online ? { key: project, on: all[0], copy: true } : { key: project, on: all[0], error: away(all[0]) };
}

/** The lead a project has, on this computer or on the server. */
export const leadFor = (project: string): Manager | null => managerOf(project) || managerOf(placeFor(project).key);

export type Made = { ok: boolean; error?: string; chat: string; key: string };
/** Makes a Bot for a project: its lead (`on`), or another one (`add`). `says`: what is going on, for the button. */
export async function makeBot(project: string, body: Record<string, unknown>, says: (what: string) => void = () => {}): Promise<Made> {
  const no = (error: string): Made => ({ ok: false, error, chat: "", key: project });
  let p = placeFor(project), key = p.key;
  if (p.error) return no(p.error);
  if (p.copy) {
    const from = machineOf(project), name = store.get().projects.find((x) => x.path === project)?.name || "the project";
    says(`Copying ${name} to ${p.on!.name}…`);
    const c = await quiet("/api/project-copy", { action: "copy", from, path: bare(project), to: p.on!.m, job: newId() });
    if (!c?.ok || !c.path) return no(c?.error || `${name} couldn't be copied from ${nameOf(from)} to ${p.on!.name}, where its Bot has to live.`);
    key = withM(p.on!.m, c.path);
    await Promise.resolve(host.loadProjects()).catch(() => {});
  }
  says("Adding…");
  const r = await askManager(key, body), at = r?.machine ? String(r.machine) : machineOf(key);
  if (!r?.ok) return no(r?.error || "The Bot could not be made.");
  return { ok: true, chat: r.manager?.chat ? withM(at, r.manager.chat) : managerOf(key)?.chat || "", key };
}
