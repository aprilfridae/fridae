import { api } from "../api";
import { host } from "../host";
import { store } from "../store";
import { machineOf, withM } from "../remote/route";
import { nameKey } from "./model";

export function dropTarget(chatId: string, k: string): string | null {
  const s = store.get(), c = s.chats.find((x) => x.id === chatId);
  if (!c || c.helper || c.parent) return null;
  const m = machineOf(chatId);
  let to: string | null = null;
  if (k === "none" || k.startsWith("none:")) {
    if ((k === "none" ? "" : k.slice(5)) === m) to = withM(m, "");
  } else if (k.startsWith("p:")) {
    const row = s.projects.find((x) => x.path === k.slice(2));
    const mine = row && s.projects.find((x) => nameKey(x) === nameKey(row) && machineOf(x.path) === m);
    if (mine) to = mine.path;
  }
  return to === null || to === (c.project || withM(m, "")) ? null : to;
}

export function moveTargets(chatId: string): { to: string; name: string }[] {
  const s = store.get(), m = machineOf(chatId), out: { to: string; name: string }[] = [];
  for (const x of s.projects) {
    if (machineOf(x.path) === m && dropTarget(chatId, "p:" + x.path) === x.path) out.push({ to: x.path, name: x.name });
  }
  if (dropTarget(chatId, m ? "none:" + m : "none") !== null) out.push({ to: withM(m, ""), name: "No project" });
  return out;
}

const busy = new Set<string>();
export async function moveChat(id: string, to: string) {
  if (busy.has(id)) return;
  busy.add(id);
  try {
    const project = to === withM(machineOf(id), "") ? "" : to;
    let r: any;
    try { r = await api("/api/chat-project", { id, project }); } catch { r = null; }
    if (!r?.ok) { host.sayTop(r?.error || "Could not move the chat."); return; }
    if (r.moved) host.chatMoved(id, r.project);
  } finally {
    busy.delete(id);
  }
}
