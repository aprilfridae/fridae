/* Paired computers: discovery list, SSE/long-poll events, projects/history merge, and per-machine status. */
import { api, streamSse } from "../api";
import { host } from "../host";
import { H } from "../chat/host";
import { poke } from "../chat/chatStore";
import { C } from "../chat/compose";
import { store, type Machine } from "../store";
import { at, eventFrom, machineOf, markOnline, withM } from "./route";

const cursor: Record<string, number> = {}, boots: Record<string, string> = {}, following = new Set<string>();
const projs: Record<string, any[]> = {}, hist: Record<string, { chats: any[]; deleted: any[] }> = {};
const stat: Record<string, { at: number; s: any }> = {}, muxDown: Record<string, boolean> = {}, wakers: Record<string, () => void> = {}, asking = new Set<string>();
let muxUnsupported = false, muxStarted = false, cameFrom: string | null = null, started = false;

const known = (m: string) => store.get().machines.some((x) => x.id === m);
const reloadBoth = () => { host.loadProjects(); host.reloadSaved(); };
const sleep = (ms: number) => new Promise<void>((ok) => setTimeout(ok, ms));

function ingestEvents(m: string, evs: any[], first: boolean) {
  let after = cursor[m] || 0;
  const list: any[] = [];
  for (const e of evs) {
    if (typeof e.id === "number" && e.id > after) after = e.id;
    const x = eventFrom(m, e, !first);
    if (x) list.push(x);
  }
  cursor[m] = after;
  if (list.length) host.remoteEvents(list);
}

export async function loadMachines() {
  let r: any = null; try { r = await api("/api/remote/machines"); } catch { return; }
  if (!Array.isArray(r?.machines)) return;
  const here = typeof r.this?.name === "string" ? r.this.name : "";
  if (here && here !== store.get().here) store.set({ here });
  const was = store.get().machines;
  const list: Machine[] = r.machines.map((x: any) => {
    const old = was.find((w) => w.id === x.id), ours = !!old && (following.has(x.id) || (muxStarted && !muxUnsupported));
    return { ...x, online: ours ? old!.online : !!x.online, trouble: x.paired === false ? "unpaired" : ours ? old!.trouble || "" : "" };
  });
  if (JSON.stringify(list) !== JSON.stringify(was)) store.set({ machines: list });
  if (muxUnsupported) for (const x of list) if (!following.has(x.id)) follow(x.id);
}

export function onMuxBatch(msg: any) {
  const m = typeof msg?.machine === "string" ? msg.machine : "";
  if (!m || !known(m)) return;
  if (!msg.online) { markOnline(m, false); muxDown[m] = true; return; }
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
  if (msg.resync || bootChanged || wasDown || reloadNeeded) reloadBoth();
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
      if ((await streamSse("/api/remote/events/stream" + qs, onMuxBatch)) === "unsupported") {
        muxUnsupported = true;
        for (const x of store.get().machines) if (!following.has(x.id)) follow(x.id);
        return;
      }
      await sleep(500);
    } catch { await sleep(1000); }
  }
}

async function follow(m: string) {
  following.add(m);
  let wait = 2000, down = true, behind = "";
  const failed = async () => { markOnline(m, false); down = true; if (m in cursor && !behind) behind = "away"; await nap(m, wait); wait = Math.min(wait * 2, 30000); };
  while (known(m)) {
    if (behind) { if (await resync(m, behind === "restart")) { behind = ""; down = false; wait = 2000; } else if (known(m)) await failed(); continue; }
    let r: any = null; try { r = await api(at(m, "/api/events?after=" + (cursor[m] || 0))); } catch {}
    if (!known(m)) break;
    if (!Array.isArray(r?.events)) { await failed(); continue; }
    const first = !(m in cursor), boot = typeof r.boot === "string" ? r.boot : "";
    if (!first && boot !== (boots[m] || "")) { behind = "restart"; continue; }
    boots[m] = boot; ingestEvents(m, r.events, first); wait = 2000;
    if (down) { down = false; reloadBoth(); }
  }
  following.delete(m);
}

async function resync(m: string, restarted: boolean) {
  let r: any = null; try { r = await api(at(m, "/api/events?after=0&wait=0")); } catch {}
  if (!Array.isArray(r?.events)) return false;
  const newest = r.events.reduce((n: number, e: any) => (typeof e.id === "number" && e.id > n ? e.id : n), 0), boot = typeof r.boot === "string" ? r.boot : "";
  if (restarted || boot !== (boots[m] || "") || newest < (cursor[m] || 0)) cursor[m] = newest;
  boots[m] = boot; reloadBoth();
  return true;
}

const nap = (m: string, ms: number) => new Promise<void>((ok) => { const done = () => { clearTimeout(t); delete wakers[m]; ok(); }, t = setTimeout(done, ms); wakers[m] = done; });
export const repaired = (m: string) => { markOnline(m, true, ""); wakers[m]?.(); };

async function fetchOnline(path: string, onReply: (id: string, r: any) => void) {
  const ms = store.get().machines;
  await Promise.all(ms.map(async (x) => { if (!x.online) return; try { const r = await api(at(x.id, path)); if (r) onReply(x.id, r); } catch {} }));
  return ms;
}
export async function withProjects(reply: any) {
  const ms = await fetchOnline("/api/projects", (id, r) => { if (Array.isArray(r.projects)) projs[id] = r.projects; });
  const more = ms.flatMap((x) => projs[x.id] || []);
  return more.length ? { ...reply, projects: (reply.projects || []).concat(more) } : reply;
}
export async function withHistory(saved: any) {
  const ms = await fetchOnline("/api/history", (id, r) => { if (Array.isArray(r.chats)) hist[id] = { chats: r.chats, deleted: r.deleted || [] }; });
  const hs = ms.map((x) => hist[x.id]).filter(Boolean);
  return hs.length ? { ...saved, chats: (saved.chats || []).concat(...hs.map((h) => h.chats)), deleted: (saved.deleted || []).concat(...hs.map((h) => h.deleted)) } : saved;
}

export const boxMachine = (): string => { const p = H.agents?.get(H.current); return p ? machineOf(p.id) : H.draftOn ? machineOf(H.curProj) : ""; };
export function boxStatus(): any {
  const m = boxMachine(); if (!m) return null;
  const s = stat[m];
  if (!s || Date.now() - s.at > 20000) readStatus(m);
  return s ? s.s : null;
}
export async function readStatus(m: string, force = false) {
  if (!force && asking.has(m)) return;
  asking.add(m);
  let r: any = null; try { r = await api(at(m, "/api/status")); } catch {}
  stat[m] = { at: Date.now(), s: r?.ai ? r : stat[m]?.s ?? null };
  asking.delete(m);
  if (r?.ai) { poke(); window.dispatchEvent(new CustomEvent("fridae-remote-status", { detail: { machine: m, status: r } })); }
}

export function choose(m: string) {
  const now = boxMachine(); if (m === now) return;
  if (!now && H.curProj !== null) cameFrom = H.curProj;
  C.pending = []; C.draftAccount = null; H.setDraftAi(null);
  host.newChat(m ? withM(m, "") : cameFrom !== null && !machineOf(cameFrom) ? cameFrom : "");
}

export async function forget(m: string) {
  let r: any = null; try { r = await api("/api/remote/forget", { id: m }); } catch {}
  if (!r?.ok) return false;
  const was = boxMachine() === m || machineOf(H.curProj) === m;
  const gone = H.agents ? [...H.agents.keys()].filter((id: string) => machineOf(id) === m) : [];
  if (gone.length) host.remoteEvents(gone.map((agent: string) => ({ kind: "agent_removed", agent, id: Number.MAX_SAFE_INTEGER })));
  for (const t of [cursor, boots, projs, hist, stat]) delete (t as any)[m];
  store.set({ machines: store.get().machines.filter((x) => x.id !== m) });
  if (was) host.newChat("");
  await Promise.all([host.loadProjects(), host.reloadSaved()]);
  return true;
}

export function start() {
  loadMachines().then(() => { followMux(); });
  if (started) return;
  started = true;
  setInterval(() => { if (!document.hidden) loadMachines(); }, 20000);
}
