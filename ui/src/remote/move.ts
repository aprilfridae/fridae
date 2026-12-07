/* Switching the computer a started chat runs on, from the machine chip's menu. Nothing else about the chat changes:
   the same chat (its id, its messages, its place in the list) carries on on the other computer, its project's files
   copied there first, so either computer has them all; every window sees the one chat. The page drives it with the app
   on each side (POST /api/chat-move, agents.rs; POST /api/project-copy, project_copy.rs):
   - it is held first ("hold", with an id of this move's own, renewed while the files copy), working or not: nothing
     starts on the computer it leaves, and what the user sends meanwhile goes with it; while it works it switches when
     the reply is over;
   - the project's files are copied to that computer's project of the same name (made there if it has none):
     "copy", run by this window's own app, which asks both computers;
   - "out" on the computer it is on gives the chat as it goes, "in" on the other opens it there with its copy of the
     project, and "away" closes it where it was (kept there, out of the lists).
   Nothing is put away until the other computer has it: a failure leaves the chat where it was. */
import { api } from "../api";
import { host } from "../host";
import { H } from "../chat/host";
import { poke } from "../chat/chatStore";
import { sayChip } from "./notice";
import { at, bare, machineOf, nameOf, withM } from "./route";

/* "wait": for the reply to be over; "copy": the project's files are going; "go": the chat is going */
export type Stage = "wait" | "copy" | "go";
/* `copied`: while the files copy, how many bytes have gone of how many */
type Pending = { to: string; stage: Stage; move: string; copied?: [number, number]; held?: boolean; going?: boolean };
/* chat id (as the page has it) -> where it goes */
const pending: Record<string, Pending> = {};

export const movingTo = (id: string): string | null => (id in pending ? pending[id].to : null);
export const stageOf = (id: string): Stage | null => (id in pending ? pending[id].stage : null);
export const copiedOf = (id: string): [number, number] | null => (id in pending && pending[id].stage === "copy" && pending[id].copied) || null;

const call = (m: string, body: any) => api(at(m, "/api/chat-move"), body).catch(() => null);
const cut = (id: string) => { delete pending[id]; poke(); };

/* The chip's choice in a started chat: run it on `to` ("" is this computer). Picking the computer it is on takes back
   a switch that waits for the reply. */
export async function moveChat(id: string, to: string) {
  const from = machineOf(id), p = H.agents && H.agents.get(id);
  if (!p) return;
  if (to === from) { if (id in pending && pending[id].stage === "wait") await release(id); poke(); return; }
  if (id in pending && pending[id].stage !== "wait") return;   /* already on its way */
  const want: Pending = { to, stage: "wait", move: newMove() };
  pending[id] = want;
  poke();
  /* the computer it goes to is asked first: nothing is held or copied if the chat couldn't carry on there */
  let ok = await call(to, { action: "check", ai: p.ai || "" });
  if (pending[id] !== want) return;
  /* (an older Fridae there has no check: it is moved as before) */
  if (ok && !ok.ok && ok.error === "Unknown action.") ok = { ok: true, room: true, installed: true };
  const why = !ok || !ok.ok ? "Couldn't reach " + nameOf(to) + "."
    : !ok.room ? nameOf(to) + " has as many chats open as it can. Close one there first."
    : !ok.installed ? "No AI is installed on " + nameOf(to) + ". Install one there in Settings, Connections, first."
    : ok.signed_out ? (ok.name || "Its AI") + " isn't signed in on " + nameOf(to) + ". Sign in there in Settings, Connections, first."
    : "";
  if (why) { cut(id); sayChip(why + " The chat stays where it is."); return; }
  const r = await call(from, { action: "hold", agent: bare(id), on: true, move: want.move });
  if (pending[id] !== want) return;
  if (!r || !r.ok) { cut(id); sayChip((r && r.error) || "Couldn't reach " + nameOf(from) + ". The chat stays where it is."); return; }
  want.held = true;   /* only now may the end of a reply set it off */
  if (!p.busy) await go(id);
}

const newMove = () => Array.from(crypto.getRandomValues(new Uint8Array(8)), (b) => b.toString(16).padStart(2, "0")).join("");

/* a switch is taken back (or failed): what the user sent meanwhile goes on where the chat is */
async function release(id: string) {
  const want = pending[id];
  delete pending[id];
  await call(machineOf(id), { action: "hold", agent: bare(id), on: false, move: want ? want.move : "" });
}

/* the chat's reply is over (its "done"): a switch that waited for it goes now */
export function replyOver(id: string) {
  /* (not before the other computer was asked and the chat held, and not twice) */
  if (id in pending && pending[id].stage === "wait" && pending[id].held && !pending[id].going) setTimeout(() => go(id), 400);
}

async function go(id: string, tries = 0) {
  const want = pending[id];
  if (!want || want.going) return;   /* one go at a time for a switch */
  want.going = true;
  const from = machineOf(id), to = want.to, p = H.agents && H.agents.get(id);
  /* (asked now: once it is put away here, the page has already moved on from it) */
  const front = H.current === id;
  const proj = p && p.project && typeof p.project.path === "string" && p.project.path ? p.project.path : "";
  /* the project's files first, so the chat finds them there */
  let there: string | null = null, replaced = 0;
  if (proj) {
    want.stage = "copy"; poke();
    /* the hold lasts five minutes unless renewed: renewed each minute while a big project copies */
    const renew = setInterval(() => call(from, { action: "hold", agent: bare(id), on: true, move: want.move }), 60000);
    /* how far the copy has got, asked of this window's own app (which runs it) each second */
    const job = newMove();
    const ask = setInterval(async () => {
      const r = await api("/api/project-copy", { action: "progress", job }).catch(() => null);
      if (pending[id] === want && want.stage === "copy" && r && r.ok) { want.copied = [r.done, r.total]; poke(); }
    }, 1000);
    const c = await api("/api/project-copy", { action: "copy", from, path: bare(proj), to, job }).catch(() => null);
    clearInterval(renew); clearInterval(ask);
    if (pending[id] !== want) return;   /* taken back meanwhile */
    if (!c || !c.ok) {
      await release(id); poke();
      sayChip(((c && c.error) || "Couldn't copy the project's files to " + nameOf(to) + ".") + " The chat stays on " + nameOf(from) + ".");
      return;
    }
    there = c.path; replaced = c.replaced || 0;
  }
  want.stage = "go"; poke();
  const out = await call(from, { action: "out", agent: bare(id), move: want.move });
  if (pending[id] !== want) return;
  if (!out || !out.ok) {
    /* the turn is ending as this is asked: once more in a moment */
    if (out && /still working/.test(out.error || "") && tries < 30) { want.stage = "wait"; want.going = false; setTimeout(() => go(id, tries + 1), 1000); return; }
    await release(id); poke();
    sayChip((out && out.error) || "Couldn't reach " + nameOf(from) + ". The chat stays where it is.");
    return;
  }
  /* (so its AI is told that some of that computer's own files were replaced, and kept) */
  if (replaced) out.chat.replaced = replaced;
  /* (asked again once if the answer is lost on the way: the same move gives the chat it made, never a second) */
  let inn = await call(to, { action: "in", chat: out.chat, project: there, move: want.move });
  if (!inn) inn = await call(to, { action: "in", chat: out.chat, project: there, move: want.move });
  if (!inn || !inn.ok) {
    await release(id); poke();
    sayChip((inn && inn.error) || "Couldn't reach " + nameOf(to) + ". The chat stays where it is.");
    return;
  }
  /* the other computer has it: it is put away here (a failure leaves two copies, never none) */
  const away = await call(from, { action: "away", agent: bare(id), move: want.move });
  delete pending[id];
  if (!away || !away.ok) sayChip("The chat runs on " + nameOf(to) + " now, but " + nameOf(from) + " couldn't put its old copy away. You can delete that one.");
  await Promise.resolve(host.reloadSaved()).catch(() => {});
  /* a project made there for the copy is in the list at once, so the chat stays under its project */
  if (there && H.loadProjects) await Promise.resolve(H.loadProjects()).catch(() => {});
  /* (api() already gives ids of another computer's answer in the page's names) */
  const next = machineOf(inn.agent) === to ? inn.agent : withM(to, inn.agent);
  /* its events come in with the other computer's next poll: shown in front as soon as it is there */
  for (let i = 0; i < 100 && !(H.agents && H.agents.has(next)); i++) await new Promise((r) => setTimeout(r, 150));
  if (front && H.agents && H.agents.has(next)) H.select(next);
  if (H.loadHistory) H.loadHistory();
  poke();
}
