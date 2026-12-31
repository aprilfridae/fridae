/* The Bots' screens as small pictures, for the wall (Wall.tsx): which of their computers are on, and about how each looks. One
   picture is asked for after the other, so a wall of them costs a server little and holds none of the page's lines. */
import { useEffect } from "preact/hooks";
import { api } from "../api";
import { managers } from "../manager/model";
import { at, machineOf, withM } from "../remote/route";
import { cell } from "../store";
import { master } from "./page";

export type Seen = { on: boolean; working: boolean; jpeg: string };
/** By chat, only the Bots that have a computer. */
export const seen = cell<Record<string, Seen>>({});
/** How many of the master's server run, and how many may at once. */
export const room = cell({ on: 0, most: 0 });

let lookers = 0, timer = 0, going = false, again = false;
const chatsNow = () => new Set([master.get().chat, ...Object.values(managers.get()).map((m) => m.chat)].filter(Boolean));

async function stand() {
  const chats = chatsNow(), next: Record<string, Seen> = {}, was = seen.get();
  for (const m of new Set([...chats].map(machineOf))) {
    const r = await api(at(m, "/api/computer/all")).catch(() => null);
    if (m === master.get().m && r?.most && (r.on !== room.get().on || r.most !== room.get().most)) room.set({ on: r.on, most: r.most });
    for (const x of Array.isArray(r?.all) ? r.all : []) {
      const chat = withM(m, String(x.chat || ""));
      if (chats.has(chat)) next[chat] = { on: !!x.on, working: x.by === "bot", jpeg: x.on ? was[chat]?.jpeg || "" : "" };
    }
  }
  if (JSON.stringify(next) !== JSON.stringify(was)) seen.set(next);
}
async function round() {
  clearTimeout(timer);
  if (going) { again = true; return; }
  going = true;
  do {
    again = false;
    if (document.hidden) break;
    await stand();
    for (const [chat, x] of Object.entries(seen.get())) {
      if (!lookers || document.hidden) break;
      if (!x.on) continue;
      const r = await api("/api/computer/still?chat=" + encodeURIComponent(chat)).catch(() => null), now = seen.get();
      if (now[chat] && r?.ok && r.jpeg && r.jpeg !== now[chat].jpeg) seen.set({ ...now, [chat]: { ...now[chat], jpeg: r.jpeg } });
    }
  } while (again && lookers);
  going = false;
  if (lookers) timer = window.setTimeout(() => void round(), Object.values(seen.get()).some((x) => x.working) ? 2500 : 15000);
}
let soon = 0;
/** A Bot did something on its computer (`computer` event). */
export function computersChanged() { if (!lookers) return; clearTimeout(soon); soon = window.setTimeout(() => void round(), 300); }

/** Keeps the pictures coming for as long as somebody shows them. `key`: which Bots there are. */
export function useScreens(key: string): Record<string, Seen> {
  useEffect(() => {
    lookers++; void round();
    const back = () => { if (!document.hidden) void round(); };
    document.addEventListener("visibilitychange", back);
    return () => { lookers--; if (!lookers) clearTimeout(timer); document.removeEventListener("visibilitychange", back); };
  }, [key]);
  return seen.use();
}
