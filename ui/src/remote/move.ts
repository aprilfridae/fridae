/* Moving a started chat between paired computers via /api/chat-move and /api/project-copy. */
import { api } from "../api";
import { host } from "../host";
import { H } from "../chat/host";
import { poke } from "../chat/chatStore";
import { sayChip } from "./notice";
import { at, bare, machineOf, nameOf, withM } from "./route";

export type Stage = "wait" | "copy" | "go";
type Pending = { to: string; stage: Stage; move: string; source?: string; copied?: [number, number]; held?: boolean; going?: boolean };
const pending: Record<string, Pending> = {};

export const movingTo = (id: string): string | null => (id in pending ? pending[id].to : null);
export const stageOf = (id: string): Stage | null => (id in pending ? pending[id].stage : null);
export const copiedOf = (id: string): [number, number] | null => (pending[id]?.stage === "copy" && pending[id].copied) || null;

const call = (m: string, body: any) => api(at(m, "/api/chat-move"), body).catch(() => null);
const cut = (id: string) => { delete pending[id]; poke(); };
const newMove = () => Array.from(crypto.getRandomValues(new Uint8Array(8)), (b) => b.toString(16).padStart(2, "0")).join("");

async function release(id: string) {
  const want = pending[id];
  delete pending[id];
  await call(machineOf(id), { action: "hold", agent: bare(id), on: false, move: want ? want.move : "" });
}
const abortMove = async (id: string, msg: string) => { await release(id); poke(); sayChip(msg); };

export async function moveChat(id: string, to: string) {
  const from = machineOf(id), p = H.agents?.get(id);
  if (!p) return;
  if (to === from) { if (pending[id]?.stage === "wait") await release(id); poke(); return; }
  if (id in pending && pending[id].stage !== "wait") return;
  const want: Pending = { to, stage: "wait", move: newMove() };
  pending[id] = want;
  poke();
  let ok = await call(to, { action: "check", ai: p.ai || "" });
  if (pending[id] !== want) return;
  if (ok && !ok.ok && ok.error === "Unknown action.") ok = { ok: true, room: true, installed: true };
  const why = !ok?.ok ? `Couldn't reach ${nameOf(to)}.`
    : !ok.room ? `${nameOf(to)} has as many chats open as it can. Close one there first.`
    : !ok.installed ? `No AI is installed on ${nameOf(to)}. Install one there in Settings, Connections, first.`
    : ok.signed_out ? `${ok.name || "Its AI"} isn't signed in on ${nameOf(to)}. Sign in there in Settings, Connections, first.`
    : "";
  if (why) { cut(id); sayChip(why + " The chat stays where it is."); return; }
  const r = await call(from, { action: "hold", agent: bare(id), on: true, workspace: true, move: want.move });
  if (pending[id] !== want) return;
  if (!r?.ok) { cut(id); sayChip(r?.error || `Couldn't reach ${nameOf(from)}. The chat stays where it is.`); return; }
  want.source = r.source;
  want.held = true;
  if (!p.busy) await go(id);
}

export function replyOver(id: string) {
  if (pending[id]?.stage === "wait" && pending[id].held && !pending[id].going) setTimeout(() => go(id), 400);
}

async function go(id: string, tries = 0) {
  const want = pending[id];
  if (!want || want.going) return;
  want.going = true;
  const from = machineOf(id), to = want.to, p = H.agents?.get(id);
  const front = H.current === id;
  const proj = typeof p?.project?.path === "string" ? p.project.path : "";
  let there: string | null = null, replaced = 0;

  if (want.source || proj) {
    want.stage = "copy"; poke();
    const hold = () => call(from, { action: "hold", agent: bare(id), on: true, workspace: true, move: want.move });
    // A long reply can outlast the source lease before we even start listing files.
    if (want.source) {
      const fresh = await hold();
      if (pending[id] !== want) return;
      if (!fresh?.ok || fresh.source !== want.source) return abortMove(id, fresh?.error || "The chat’s workspace changed. Try the move again.");
    }
    const renew = setInterval(hold, 60000);
    const job = newMove();
    const ask = setInterval(async () => {
      const r = await api("/api/project-copy", { action: "progress", job }).catch(() => null);
      if (pending[id] === want && want.stage === "copy" && r?.ok) { want.copied = [r.done, r.total]; poke(); }
    }, 1000);
    const c = await api("/api/project-copy", { action: "copy", from, path: want.source || bare(proj), to, job }).catch(() => null);
    clearInterval(renew); clearInterval(ask);
    if (pending[id] !== want) return;
    if (!c?.ok) return abortMove(id, `${c?.error || `Couldn't copy the project's files to ${nameOf(to)}.`} The chat stays on ${nameOf(from)}.`);
    there = c.path; replaced = c.replaced || 0;
  }

  want.stage = "go"; poke();
  const out = await call(from, { action: "out", agent: bare(id), move: want.move });
  if (pending[id] !== want) return;
  if (!out?.ok) {
    if (out && /still working/.test(out.error || "") && tries < 30) { want.stage = "wait"; want.going = false; setTimeout(() => go(id, tries + 1), 1000); return; }
    return abortMove(id, out?.error || `Couldn't reach ${nameOf(from)}. The chat stays where it is.`);
  }
  if (replaced) out.chat.replaced = replaced;
  const body = { action: "in", chat: out.chat, project: there, move: want.move };
  let inn = await call(to, body);
  if (!inn) inn = await call(to, body);
  if (!inn?.ok) return abortMove(id, inn?.error || `Couldn't reach ${nameOf(to)}. The chat stays where it is.`);

  const away = await call(from, { action: "away", agent: bare(id), move: want.move });
  delete pending[id];
  if (!away?.ok) sayChip(`The chat runs on ${nameOf(to)} now, but ${nameOf(from)} couldn't put its old copy away. You can delete that one.`);
  await Promise.resolve(host.reloadSaved()).catch(() => {});
  if (there && H.loadProjects) await Promise.resolve(H.loadProjects()).catch(() => {});
  const next = machineOf(inn.agent) === to ? inn.agent : withM(to, inn.agent);
  for (let i = 0; i < 100 && !H.agents?.has(next); i++) await new Promise((r) => setTimeout(r, 150));
  if (front && H.agents?.has(next)) H.select(next);
  if (H.loadHistory) H.loadHistory();
  poke();
}
