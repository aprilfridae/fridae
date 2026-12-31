/* How each installed AI's sign-in stands, for the server's overview. */
import type { Ai } from "../store";
import { signInView } from "../ai";

export type Account = { id: string; title: string; why: string; ok: boolean; needs: boolean; waiting: boolean };
export function accounts(a: any, ais: readonly Ai[]): Account[] {
  if (!a?.installed) return [];
  return ais.filter(([id]) => a.installed[id]).map(([id, name]) => {
    const v = signInView("", id, a), s = a.sign_in?.[id] || {}, waiting = !!v.waiting;
    // (OpenCode has free models: signed out, it still answers)
    const out = id !== "opencode" && !!s.offered && (s.state === "out" || !!s.expired);
    return {
      id, ok: v.ok, waiting, needs: waiting || out,
      title: waiting ? `${name} is waiting for its sign-in` : s.expired ? `${name}'s sign-in has run out` : `${name} is signed out`,
      why: waiting ? "Finish it on the AIs page." : `Chats and Bots on ${name} can't work until it is signed in.`,
    };
  });
}
