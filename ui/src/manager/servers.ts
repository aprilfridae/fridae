/* The user's Linux servers, as the page knows them, and what works for a project there: a Bot, which has a computer of its own.
   Everywhere else that is a lead, which has none (app-rs/src/manager/mod.rs, `kind`). */
import { machineOf } from "../remote/route";
import { store, type State } from "../store";

export type Server = { m: string; name: string; online: boolean };
/** This page's computer first when it is one, then the linked ones, those that are on first. A Mac or a Windows PC is none. */
export function servers(s: Pick<State, "status" | "machines" | "here"> = store.get()): Server[] {
  const own = s.status?.web_mode ? [{ m: "", name: s.here || "This server", online: true }] : [];
  return [...own, ...s.machines.filter((x) => x.server === true && x.paired !== false).map((x) => ({ m: x.id, name: x.name, online: !!x.online })).sort((a, b) => +b.online - +a.online)];
}
/** Whether a computer is one; "" is this page's own. */
export const isServer = (m: string) => (m ? store.get().machines.some((x) => x.id === m && x.server === true) : !!store.get().status?.web_mode);

export type Kind = "Bot" | "lead";
/** What works for the project at a path. */
export const kindOf = (path: string): Kind => (isServer(machineOf(path)) ? "Bot" : "lead");
/** The same at the start of a line, and for more than one. */
export const heading = (k: Kind, n = 1) => (k === "Bot" ? "Bot" : "Lead") + (n === 1 ? "" : "s");
/** All of them, as the user's. */
export const yours = () => (servers().length ? "Your Bots" : "Your leads");
