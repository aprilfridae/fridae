/* Paired computers: discovery list, SSE/long-poll events, projects/history merge, and per-machine status. */
import { remember, rememberedObject } from "../saved";
import { api, streamSse } from "../api";
import { host } from "../host";
import { H } from "../chat/host";
import { poke } from "../chat/chatStore";
import { C, carryDraft, moveAttachments } from "../chat/compose";
import { store, type Machine } from "../store";
import { sayChip } from "./notice";
import { at, bare, eventFrom, isHome, machineOf, markOnline, nameOf, troubleOf, troubleSaid, withM } from "./route";
import { setupBusy } from "../providerSetup";
import { newId, noSlash, quiet } from "../util";

const cursor: Record<string, number> = {}, boots: Record<string, string> = {}, following = new Set<string>();
const projs: Record<string, any[]> = {}, hist: Record<string, { chats: any[]; deleted: any[] }> = {};
/** Deleted here, and still to be deleted on a computer that is away (the app's list, `project_delete::leaving`). */
let leaving = new Set<string>();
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

/* An app from before 3.0.43 doesn't say which of its computers is a Linux server, and may still show this page (it comes from the
   server). Then the page asks each once, and keeps the answer for when that computer is off. */
const SERVERS = "servers-seen", probing = new Set<string>();
const seenServer = (id: string): boolean | null => rememberedObject(SERVERS)[id] ?? null;
async function probeServer(id: string) {
  if (probing.has(id)) return;
  probing.add(id);
  const r = await api(at(id, "/api/status")).catch(() => null);
  probing.delete(id);
  if (!r?.ai || typeof r.always_on_capable !== "boolean") return;
  remember(SERVERS, { ...rememberedObject(SERVERS), [id]: r.always_on_capable });
  store.set({ machines: store.get().machines.map((m) => (m.id === id ? { ...m, server: m.server ?? r.always_on_capable } : m)) });
}

export async function loadMachines() {
  let r: any = null; try { r = await api("/api/remote/machines"); } catch { return; }
  if (!Array.isArray(r?.machines)) return;
  const here = typeof r.this?.name === "string" ? r.this.name : "";
  if (here && here !== store.get().here) store.set({ here });
  const hereId = typeof r.this?.id === "string" ? r.this.id : "";
  if (hereId && hereId !== store.get().hereId) store.set({ hereId });
  const was = store.get().machines;
  const list: Machine[] = r.machines.map((x: any) => {
    const old = was.find((w) => w.id === x.id), ours = !!old && (following.has(x.id) || (muxStarted && !muxUnsupported));
    return { ...x, server: x.server ?? seenServer(x.id), online: ours ? old!.online : !!x.online, trouble: x.paired === false ? "unpaired" : ours ? old!.trouble || "" : "" };
  });
  if (JSON.stringify(list) !== JSON.stringify(was)) store.set({ machines: list });
  await Promise.all(list.filter((x) => x.server === null && x.online).map((x) => probeServer(x.id)));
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
  let r: any = null; try { r = await api(at(m, "/api/events?after=0&wait=0&recent=1")); } catch {}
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
const isLeaving = (path: any) => typeof path === "string" && leaving.has(noSlash(path));
/** Off what is remembered of each computer, which stands in for one that does not answer. */
export function projectsGone(paths: string[]) {
  const gone = new Set(paths.map(noSlash));
  for (const m in projs) projs[m] = projs[m].filter((x) => !gone.has(noSlash(x.path)));
}
export async function withProjects(reply: any) {
  const ms = await fetchOnline("/api/projects", (id, r) => { if (Array.isArray(r.projects)) projs[id] = r.projects; });
  if (Array.isArray(reply?.leaving)) leaving = new Set(reply.leaving.map((x: any) => noSlash(withM(String(x.machine), String(x.path)))));
  const more = ms.flatMap((x) => projs[x.id] || []).filter((x: any) => !isLeaving(x.path));
  return more.length ? { ...reply, projects: (reply.projects || []).concat(more) } : reply;
}
export async function withHistory(saved: any) {
  const ms = await fetchOnline("/api/history", (id, r) => { if (Array.isArray(r.chats)) hist[id] = { chats: r.chats, deleted: r.deleted || [] }; });
  const hs = ms.map((x) => hist[x.id]).filter(Boolean);
  return hs.length ? { ...saved, chats: (saved.chats || []).concat(...hs.map((h) => h.chats.filter((c: any) => !isLeaving(c.project)))), deleted: (saved.deleted || []).concat(...hs.map((h) => h.deleted)) } : saved;
}

export type DraftTarget = { from: string; sourcePath: string; projectName: string; to: string };
export type DraftCopy = { from: string; to: string; projectName: string; stage: "check" | "copy" | "go"; copied?: [number, number] };

let draftTarget: DraftTarget | null = null;
let draftCopy: DraftCopy | null = null;
let preservingDraftTarget = false;

const normProjName = (x: { name?: string; path: string }) => {
  const n = (x.name || "").trim().toLowerCase();
  if (n) return n;
  const b = noSlash(bare(x.path));
  return (b.split(/[\\/]/).filter(Boolean).pop() || b).toLowerCase();
};

export function findProjectOnMachine(sourcePath: string, targetMachine: string): any | null {
  if (!sourcePath || isHome(sourcePath)) return null;
  const list = store.get().projects || [];
  const src = list.find((x: any) => x.path === sourcePath);
  const key = src ? normProjName(src) : normProjName({ path: sourcePath });
  return list.find((x: any) => machineOf(x.path) === targetMachine && normProjName(x) === key) || null;
}

export function draftTargetFor(key?: string | null): DraftTarget | null {
  if (!draftTarget) return null;
  const k = key !== undefined ? key : H.draftOn ? H.curProj : null;
  return k && draftTarget.sourcePath === k ? draftTarget : null;
}

export function clearDraftTarget() {
  if (preservingDraftTarget || !draftTarget) return;
  draftTarget = null;
  poke();
}

export const draftCopyState = (): DraftCopy | null => draftCopy;
export const isDraftCopying = (): boolean => !!draftCopy;
export function draftCopyLine(): string {
  if (!draftCopy) return "";
  const dst = nameOf(draftCopy.to);
  if (draftCopy.stage === "check") return "Checking " + dst + "…";
  if (draftCopy.stage === "go") return "Starting chat on " + dst + "…";
  const c = draftCopy.copied;
  if (c && c[1]) return "Copying " + draftCopy.projectName + " to " + dst + "… " + Math.min(100, Math.floor((c[0] * 100) / c[1])) + "%";
  return "Copying " + draftCopy.projectName + " to " + dst + "…";
}

export function boxMachine(): string {
  const p = H.agents?.get(H.current);
  if (p) return machineOf(p.id);
  if (H.draftOn) {
    if (draftTarget && draftTarget.sourcePath === H.curProj) return draftTarget.to;
    return machineOf(H.curProj);
  }
  return "";
}
export function boxStatus(m = boxMachine()): any {
  if (!m) return null;
  const s = stat[m];
  if (!s || Date.now() - s.at > 20000) readStatus(m);
  return s ? s.s : null;
}
let soon = 0;
export async function readStatus(m: string, force = false) {
  if (!force && asking.has(m)) return;
  asking.add(m);
  let r: any = null; try { r = await api(at(m, "/api/status")); } catch {}
  stat[m] = { at: Date.now(), s: r?.ai ? r : stat[m]?.s ?? null };
  asking.delete(m);
  /* a sign-in or an install going on there: looked at often, so its end shows as soon as it would here */
  clearTimeout(soon);
  if (setupBusy(r?.ai) && boxMachine() === m) soon = window.setTimeout(() => void readStatus(m, true), 2000);
  if (r?.ai) { poke(); window.dispatchEvent(new CustomEvent("fridae-remote-status", { detail: { machine: m, status: r } })); }
}


export async function prepareDraftProject(key: string, wantAi: string): Promise<{ ok: boolean; key: string }> {
  const dt = draftTargetFor(key);
  if (!dt) return { ok: true, key };
  const existing = findProjectOnMachine(dt.sourcePath, dt.to);
  if (existing) { draftTarget = null; poke(); return { ok: true, key: existing.path }; }
  const fail = (msg: string) => { draftCopy = null; poke(); sayChip(msg); host.say(msg); return { ok: false, key }; };
  if (dt.to && troubleOf(dt.to)) return fail(troubleSaid(dt.to));
  if (dt.from && troubleOf(dt.from)) return fail(`${nameOf(dt.from)} isn't reachable right now, so ${dt.projectName}'s files can't be copied to ${nameOf(dt.to)}.`);

  draftCopy = { from: dt.from, to: dt.to, projectName: dt.projectName, stage: "check" }; poke();
  let ok: any = await quiet(at(dt.to, "/api/chat-move"), { action: "check", ai: wantAi });
  if (ok && !ok.ok && ok.error === "Unknown action.") ok = { ok: true, room: true, installed: true };
  const why = !ok || !ok.ok ? "Couldn't reach " + nameOf(dt.to) + "."
    : !ok.room ? nameOf(dt.to) + " has as many chats open as it can. Close one there first."
    : !ok.installed ? "No AI is installed on " + nameOf(dt.to) + ". Install one there in Settings, Connections, first."
    : ok.signed_out ? (ok.name || "Its AI") + " isn't signed in on " + nameOf(dt.to) + ". Sign in there in Settings, Connections, first." : "";
  if (why) return fail(why);

  draftCopy = { from: dt.from, to: dt.to, projectName: dt.projectName, stage: "copy" }; poke();
  const job = newId();
  const ask = setInterval(async () => {
    const r = await quiet("/api/project-copy", { action: "progress", job });
    if (draftCopy && draftCopy.stage === "copy" && r && r.ok) { draftCopy = { ...draftCopy, copied: [r.done, r.total] }; poke(); }
  }, 1000);
  const c = await quiet("/api/project-copy", { action: "copy", from: dt.from, path: bare(dt.sourcePath), to: dt.to, job });
  clearInterval(ask);
  if (!c || !c.ok || !c.path) return fail((c && c.error) || `Couldn't copy ${dt.projectName}'s files to ${nameOf(dt.to)}.`);

  draftCopy = { from: dt.from, to: dt.to, projectName: dt.projectName, stage: "go" }; poke();
  const targetKey = withM(dt.to, c.path);
  await Promise.resolve(host.loadProjects()).catch(() => {});
  draftTarget = null; draftCopy = null; poke();
  return { ok: true, key: targetKey };
}

export function choose(m: string, opts?: { loose?: boolean; sourcePath?: string }) {
  if (draftCopy) return;
  const explicit = opts && typeof opts.sourcePath === "string" ? opts.sourcePath : undefined;
  const now = boxMachine();
  if (explicit === undefined && !opts?.loose && m === now) return;
  if (!now && H.curProj !== null && !draftTarget) cameFrom = H.curProj;

  const resetDraftBox = (changed: boolean) => {
    if (!changed) return;
    if (H.draftOn && !opts) moveAttachments(m);
    else if (H.draftOn) C.pending = [];
    C.draftAccount = null; H.setDraftAi(null);
  };

  if (opts?.loose) {
    draftTarget = null; resetDraftBox(m !== now);
    carryDraft(() => host.newChat(m ? withM(m, "") : ""));
    if (m) void readStatus(m);
    return;
  }

  const curKey = explicit !== undefined ? explicit
    : draftTarget && H.draftOn && draftTarget.sourcePath === H.curProj ? draftTarget.sourcePath
    : H.draftOn && H.curProj && !isHome(H.curProj) ? H.curProj : "";

  if (!curKey) {
    draftTarget = null; resetDraftBox(m !== now);
    carryDraft(() => host.newChat(m ? withM(m, "") : cameFrom !== null && !machineOf(cameFrom) ? cameFrom : ""));
    if (m) void readStatus(m);
    return;
  }

  const srcMachine = machineOf(curKey);
  if (m === srcMachine) {
    draftTarget = null; resetDraftBox(m !== now);
    carryDraft(() => host.newChat(curKey));
    if (m) void readStatus(m);
    return;
  }

  const existing = findProjectOnMachine(curKey, m);
  if (existing) {
    draftTarget = null; resetDraftBox(m !== now);
    carryDraft(() => host.newChat(existing.path));
    if (m) void readStatus(m);
    return;
  }

  const srcProj = (store.get().projects || []).find((x: any) => x.path === curKey);
  const projectName = (srcProj && srcProj.name) || bare(curKey).split(/[\\/]/).filter(Boolean).pop() || "Project";
  if (srcMachine && troubleOf(srcMachine)) {
    const msg = `${nameOf(srcMachine)} isn't reachable right now, so ${projectName}'s files can't be copied to ${nameOf(m)}.`;
    sayChip(msg);
    if (explicit !== undefined) host.say(msg);
    return;
  }
  if (m && troubleOf(m)) {
    const msg = `${nameOf(m)} isn't reachable. Make sure fridae is open there and both computers are on the same network.`;
    sayChip(msg);
    if (explicit !== undefined) host.say(msg);
    return;
  }

  resetDraftBox(m !== now);
  draftTarget = { from: srcMachine, sourcePath: curKey, projectName, to: m };
  if (explicit !== undefined || !H.draftOn || H.curProj !== curKey) {
    preservingDraftTarget = true;
    try { carryDraft(() => host.newChat(curKey)); } finally { preservingDraftTarget = false; }
  }
  if (m) void readStatus(m);
  poke();
  if (H.paintNeeds) H.paintNeeds();
}

export async function forget(m: string) {
  let r: any = null; try { r = await api("/api/remote/forget", { id: m }); } catch {}
  if (!r?.ok) return false;
  const was = boxMachine() === m || machineOf(H.curProj) === m || (!!draftTarget && (draftTarget.from === m || draftTarget.to === m));
  if (draftTarget && (draftTarget.from === m || draftTarget.to === m)) draftTarget = null;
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
