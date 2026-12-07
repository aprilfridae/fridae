/* The computers this one is paired with: their list, one long-poll of events each, their projects and saved chats
   beside this computer's, and their status for the message box. This computer's own polling, projects and history
   stay as they were in ui/index.html; what comes from another computer is added to them there (withProjects,
   withHistory, host.remoteEvents). */
import { api, streamSse } from "../api";
import { host } from "../host";
import { H } from "../chat/host";
import { poke } from "../chat/chatStore";
import { C } from "../chat/compose";
import { store, type Machine } from "../store";
import { at, eventFrom, machineOf, markOnline, withM } from "./route";

const cursor: Record<string, number> = {};          /* machine -> the id of the last event read from it */
const boots: Record<string, string> = {};            /* machine -> the run of its app those ids belong to (its replies' `boot`) */
const following = new Set<string>();                 /* the machines a long-poll runs for */
const projs: Record<string, any[]> = {};             /* machine -> its projects as last read: still shown, dimmed, while it is offline */
const hist: Record<string, { chats: any[]; deleted: any[] }> = {};
const stat: Record<string, { at: number; s: any }> = {};   /* machine -> its GET /api/status, for the AI chip */
const known = (m: string) => store.get().machines.some((x) => x.id === m);

/* GET /api/remote/machines (every 20 s): a machine is online as its own long-poll last found it, once one runs */
const muxDown: Record<string, boolean> = {};
let muxUnsupported = false;
let muxStarted = false;

export async function loadMachines() {
  let r: any = null;
  try { r = await api("/api/remote/machines"); } catch (e) { return; }
  if (!r || !Array.isArray(r.machines)) return;
  const here = r.this && typeof r.this.name === "string" ? r.this.name : "";
  if (here && here !== store.get().here) store.set({ here });
  const was = store.get().machines;
  const list: Machine[] = r.machines.map((x: any) => {
    const old = was.find((w) => w.id === x.id), ours = !!old && (following.has(x.id) || (muxStarted && !muxUnsupported));
    /* the client says when a machine no longer knows this computer; a changed identity is only known from a call */
    return { ...x, online: ours ? old!.online : !!x.online, trouble: x.paired === false ? "unpaired" : ours ? old!.trouble || "" : "" };
  });
  if (JSON.stringify(list) !== JSON.stringify(was)) store.set({ machines: list });
  if (muxUnsupported) {
    for (const x of list) if (!following.has(x.id)) follow(x.id);
  }
}

export function onMuxBatch(msg: any) {
  const m = typeof msg?.machine === "string" ? msg.machine : "";
  if (!m || !known(m)) return;
  if (!msg.online) {
    markOnline(m, false);
    muxDown[m] = true;
    return;
  }
  const boot = typeof msg.boot === "string" ? msg.boot : "";
  const prevBoot = boots[m] || "";
  const bootChanged = !!prevBoot && !!boot && boot !== prevBoot;
  if (boot) boots[m] = boot;
  markOnline(m, true, "");
  const wasDown = !(m in muxDown) || !!muxDown[m];
  muxDown[m] = false;
  const evs = Array.isArray(msg.events) ? msg.events : [];
  const hasCursor = m in cursor;
  const prevCursor = hasCursor ? cursor[m] : 0;
  let maxId = 0;
  for (const e of evs) {
    if (typeof e?.id === "number" && e.id > maxId) maxId = e.id;
  }
  let reloadNeeded = false;
  if (bootChanged) {
    cursor[m] = typeof msg.cursor === "number" ? Math.max(maxId, msg.cursor) : maxId;
    if (!msg.first && evs.length) {
      const list: any[] = [];
      for (const e of evs) {
        const x = eventFrom(m, e, true);
        if (x) list.push(x);
      }
      if (list.length) host.remoteEvents(list);
    }
  } else {
    if (typeof msg.cursor === "number" && msg.cursor > (cursor[m] || 0)) {
      cursor[m] = msg.cursor;
    }
    if (evs.length) {
      const isRestoredSnapshot = evs.some((e: any) => e && e.kind === "agent_new" && e.restored);
      if (!hasCursor) {
        cursor[m] = Math.max(cursor[m] || 0, maxId);
        const list: any[] = [];
        for (const e of evs) {
          const x = eventFrom(m, e, !msg.first);
          if (x) list.push(x);
        }
        if (list.length) host.remoteEvents(list);
      } else if (isRestoredSnapshot) {
        cursor[m] = Math.max(prevCursor, cursor[m] || 0, maxId);
        reloadNeeded = true;
        const list: any[] = [];
        for (const e of evs) {
          if (e?.agent && H.agents?.get(withM(m, e.agent))?.started) continue;
          const x = eventFrom(m, e, false);
          if (x) list.push(x);
        }
        if (list.length) host.remoteEvents(list);
      } else {
        cursor[m] = Math.max(prevCursor, cursor[m] || 0, maxId);
        const list: any[] = [];
        for (const e of evs) {
          if (typeof e?.id === "number" && e.id <= prevCursor) continue;
          const x = eventFrom(m, e, true);
          if (x) list.push(x);
        }
        if (list.length) host.remoteEvents(list);
      }
    } else if (!hasCursor && msg.first) {
      cursor[m] = typeof msg.cursor === "number" ? msg.cursor : 0;
    }
  }
  if (msg.resync || bootChanged || wasDown || reloadNeeded) {
    host.loadProjects();
    host.reloadSaved();
  }
}

async function followMux() {
  if (muxStarted) return;
  muxStarted = true;
  for (;;) {
    try {
      const parts: string[] = [];
      for (const [m, id] of Object.entries(cursor)) {
        if (id > 0 && boots[m]) parts.push(`${m}:${boots[m]}:${id}`);
      }
      const qs = parts.length ? "?cursors=" + encodeURIComponent(parts.join(",")) : "";
      const st = await streamSse("/api/remote/events/stream" + qs, onMuxBatch);
      if (st === "unsupported") {
        muxUnsupported = true;
        for (const x of store.get().machines) if (!following.has(x.id)) follow(x.id);
        return;
      }
      await new Promise((ok) => setTimeout(ok, 500));
    } catch {
      await new Promise((ok) => setTimeout(ok, 1000));
    }
  }
}

/* One long-poll per machine. Its first batch is the chats it has open (history to the page); what follows is new.
   While it cannot be reached (or needs pairing again) it is asked again after 2 s, then 4, 8... up to 30 s.
   When it answers again it is caught up first (resync). Each run of its app has its own `boot`, and numbers its events
   from 1 again: a reply with another boot than the one the cursor belongs to means it was started again, and the
   cursor starts over from there (resync). */
async function follow(m: string) {
  following.add(m);
  /* behind: "away" after a failed call, "restart" when a reply came from another run of its app */
  let wait = 2000, down = true, behind = "";
  const failed = async () => { markOnline(m, false); down = true; if (m in cursor && !behind) behind = "away"; await nap(m, wait); wait = Math.min(wait * 2, 30000); };
  while (known(m)) {
    if (behind) {
      if (await resync(m, behind === "restart")) { behind = ""; down = false; wait = 2000; } else if (known(m)) await failed();
      continue;
    }
    let r: any = null;
    try { r = await api(at(m, "/api/events?after=" + (cursor[m] || 0))); } catch (e) {}
    if (!known(m)) break;
    if (!r || !Array.isArray(r.events)) { await failed(); continue; }
    const first = !(m in cursor), list: any[] = [], boot = typeof r.boot === "string" ? r.boot : "";
    if (!first && boot !== (boots[m] || "")) { behind = "restart"; continue; }
    boots[m] = boot;
    let after = cursor[m] || 0;
    for (const e of r.events) { if (typeof e.id === "number" && e.id > after) after = e.id; const x = eventFrom(m, e, !first); if (x) list.push(x); }
    cursor[m] = after; wait = 2000;
    if (list.length) host.remoteEvents(list);
    if (down) { down = false; host.loadProjects(); host.reloadSaved(); }
  }
  following.delete(m);
}
/* Catch up with a machine after it was away, and read its projects and saved chats again. When its app was started
   again (another boot; or, from an app that sends none, a newest id under the cursor) its newest id becomes the cursor:
   what it put back on starting is in the saved chats just read, and is not shown again. Otherwise the cursor stays,
   and the next poll brings what happened while it was away (a machine that was only unreachable loses nothing). */
async function resync(m: string, restarted: boolean) {
  let r: any = null;
  try { r = await api(at(m, "/api/events?after=0&wait=0")); } catch (e) {}
  if (!r || !Array.isArray(r.events)) return false;
  const newest = r.events.reduce((n: number, e: any) => (typeof e.id === "number" && e.id > n ? e.id : n), 0);
  const boot = typeof r.boot === "string" ? r.boot : "";
  if (restarted || boot !== (boots[m] || "") || newest < (cursor[m] || 0)) cursor[m] = newest;
  boots[m] = boot;
  host.loadProjects(); host.reloadSaved();
  return true;
}
/* a wait between tries that pairing again cuts short */
const wakers: Record<string, () => void> = {};
function nap(m: string, ms: number) {
  return new Promise<void>((ok) => { const done = () => { clearTimeout(t); delete wakers[m]; ok(); }, t = setTimeout(done, ms); wakers[m] = done; });
}
/* paired again: it is asked at once */
export function repaired(m: string) { markOnline(m, true, ""); const w = wakers[m]; if (w) w(); }

/* this computer's GET /api/projects with each paired machine's added after it (an offline one's as last read) */
export async function withProjects(reply: any) {
  const ms = store.get().machines;
  await Promise.all(ms.map(async (x) => {
    if (!x.online) return;
    try { const r = await api(at(x.id, "/api/projects")); if (r && Array.isArray(r.projects)) projs[x.id] = r.projects; } catch (e) {}
  }));
  const more = ms.flatMap((x) => projs[x.id] || []);
  return more.length ? { ...reply, projects: (reply.projects || []).concat(more) } : reply;
}
/* this computer's GET /api/history with each paired machine's saved chats added */
export async function withHistory(saved: any) {
  const ms = store.get().machines;
  await Promise.all(ms.map(async (x) => {
    if (!x.online) return;
    try { const r = await api(at(x.id, "/api/history")); if (r && Array.isArray(r.chats)) hist[x.id] = { chats: r.chats, deleted: r.deleted || [] }; } catch (e) {}
  }));
  const hs = ms.map((x) => hist[x.id]).filter(Boolean);
  if (!hs.length) return saved;
  return { ...saved, chats: (saved.chats || []).concat(...hs.map((h) => h.chats)), deleted: (saved.deleted || []).concat(...hs.map((h) => h.deleted)) };
}

/* the machine the message box sends to: the chat in front's, or on an empty page its project's ("" is this computer) */
export function boxMachine(): string {
  const p = H.agents && H.agents.get(H.current);
  return p ? machineOf(p.id) : H.draftOn ? machineOf(H.curProj) : "";
}
/* that machine's status, so the AI chip offers its AIs and models (null for this computer, or until it has come) */
export function boxStatus(): any {
  const m = boxMachine(); if (!m) return null;
  const s = stat[m];
  if (!s || Date.now() - s.at > 20000) readStatus(m);
  return s ? s.s : null;
}
const asking = new Set<string>();
export async function readStatus(m: string, force = false) {
  if (!force && asking.has(m)) return;
  asking.add(m);
  let r: any = null;
  try { r = await api(at(m, "/api/status")); } catch (e) {}
  /* a failed read is kept as a time too, so it is not asked again on every paint */
  stat[m] = { at: Date.now(), s: r && r.ai ? r : stat[m] ? stat[m].s : null };
  asking.delete(m);
  if (r && r.ai) {
    poke();
    window.dispatchEvent(new CustomEvent("fridae-remote-status", { detail: { machine: m, status: r } }));
  }
}

/* The chip's choice, before the first message: an empty page on that machine's own No project. Coming back to this
   computer goes back to the project the page was on before another machine was picked. */
let cameFrom: string | null = null;
export function choose(m: string) {
  const now = boxMachine();
  if (m === now) return;
  if (!now && H.curProj !== null) cameFrom = H.curProj;
  /* files added for one computer were sent to it: they do not go with a message to another, and nor does an AI or
     account picked for that one (the other may not offer it) */
  C.pending = []; C.draftAccount = null; H.setDraftAi(null);
  host.newChat(m ? withM(m, "") : cameFrom !== null && !machineOf(cameFrom) ? cameFrom : "");
}

/* Forget a paired computer (the pair dialog's Paired computers): this computer stops using it, and its chats and
   projects leave the page at once. They stay on that computer; pairing it again brings them back. */
export async function forget(m: string) {
  let r: any = null;
  try { r = await api("/api/remote/forget", { id: m }); } catch (e) {}
  if (!r || !r.ok) return false;
  const was = boxMachine() === m || machineOf(H.curProj) === m;
  /* its open chats close first, while their ids still name it */
  const gone = H.agents ? [...H.agents.keys()].filter((id: string) => machineOf(id) === m) : [];
  if (gone.length) host.remoteEvents(gone.map((agent: string) => ({ kind: "agent_removed", agent, id: Number.MAX_SAFE_INTEGER })));
  for (const t of [cursor, boots, projs, hist, stat]) delete (t as any)[m];
  store.set({ machines: store.get().machines.filter((x) => x.id !== m) });
  if (was) host.newChat("");
  await Promise.all([host.loadProjects(), host.reloadSaved()]);
  return true;
}

let started = false;
/* (once: the page may call it again) */
export function start() { loadMachines().then(() => { followMux(); }); if (started) return; started = true; setInterval(() => { if (!document.hidden) loadMachines(); }, 20000); }
