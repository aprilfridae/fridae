/* The sign-in a Bot waits for the user to do on its computer: its own, or one of its jobs'. */
import type { Part } from "../chat/chatStore";
import { managerByChat, managers } from "../manager/model";

export type SignInAsk = { chat: string; card: string; title: string; text: string };
/** The open sign-in card of a chat, or of a job of the Bot whose chat it is. */
export function signInAsk(p: any): SignInAsk | null {
  if (!p) return null;
  const own = (Object.values(p.asks || {}) as Part[]).find((a) => a.k === "appcard" && a.private?.site && !a.said && !a.shut);
  if (own) return { chat: p.id, card: own.card, title: own.title, text: own.text };
  const job = managerByChat(managers.get(), p.id)?.asks?.find((a: any) => a.private?.site && !a.far);
  return job ? { chat: job.chat, card: job.card, title: job.name || "", text: job.text || "" } : null;
}
