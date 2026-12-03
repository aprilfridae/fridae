/* Moving a chat to another project of its own computer: by dragging its row onto a project's row (or No project), or
   from its menu (Move to). The chat's computer moves it (agents.rs move_chat_project): one already started carries on
   in the new folder with the chat so far, as a switch of AI does. A chat never moves to another computer's project
   this way (Move to another computer does that). */
import { api } from "../api";
import { host } from "../host";
import { store } from "../store";
import { machineOf, withM } from "../remote/route";
import { nameKey } from "./model";

/* where a chat would go when dropped on the sidebar row with this data-k: a project's path on the chat's own computer
   (as the store names it), or its No project; null where it can't go (another computer's, or where it already is) */
export function dropTarget(chatId: string, k: string): string | null {
  const s = store.get(), c = s.chats.find((x) => x.id === chatId);
  if (!c || c.helper || c.parent) return null;
  const m = machineOf(chatId);
  let to: string | null = null;
  if (k === "none" || k.startsWith("none:")) { if ((k === "none" ? "" : k.slice(5)) === m) to = withM(m, ""); }
  else if (k.startsWith("p:")) {
    /* a project on several computers is one row: its copy on the chat's computer */
    const row = s.projects.find((x) => x.path === k.slice(2));
    const mine = row && s.projects.find((x) => nameKey(x) === nameKey(row) && machineOf(x.path) === m);
    if (mine) to = mine.path;
  }
  return to === null || to === (c.project || withM(m, "")) ? null : to;
}

/* the places its menu offers: the projects of its computer, in the list's order, then No project */
export function moveTargets(chatId: string): { to: string; name: string }[] {
  const s = store.get(), m = machineOf(chatId), out: { to: string; name: string }[] = [];
  for (const x of s.projects) if (machineOf(x.path) === m && dropTarget(chatId, "p:" + x.path) === x.path) out.push({ to: x.path, name: x.name });
  if (dropTarget(chatId, m ? "none:" + m : "none") !== null) out.push({ to: withM(m, ""), name: "No project" });
  return out;
}

export const placeName = (to: string) => (to === withM(machineOf(to), "") ? "No project" : (store.get().projects.find((x) => x.path === to) || { name: "the project" }).name);

const busy = new Set<string>();
export async function moveChat(id: string, to: string) {
  if (busy.has(id)) return;
  busy.add(id);
  try {
    /* (No project is sent as ""; a project's path goes as it is, to the chat's computer: remote/route.ts) */
    const project = to === withM(machineOf(id), "") ? "" : to;
    let r; try { r = await api("/api/chat-project", { id, project }); } catch (e) { r = null; }
    if (!r || !r.ok) { host.say((r && r.error) || "Could not move the chat."); return; }
    if (r.moved) host.chatMoved(id, r.project);
  } finally { busy.delete(id); }
}
