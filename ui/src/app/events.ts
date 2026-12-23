import { connections, guides, schedule } from "../promos/data";
import { loadVoice } from "../promos/voice";
import { shortsEnabled } from "../promos/model";
import {
  ONCE, OPEN_MENU, SHOW, STAGE_NAMES, SW, aiName, allowed, app, bdName, boxAis, boxStatus, caps,
  chatAi, chatKnown, docEl, fridaeApp, hooks, isChat, isGameProj, isHelper, isHome, isPage, leadsRun,
  machineOf, memberOf, modeKept, pane, parentFor, plainProj, prName, projKey, projState,
  projectChats, runActive, setScale, slideMark, splitExpert, stageName, startStep, thingOf, xpState,
} from "./state";
import { streamSse } from "../api";
import { dressPage } from "../motion";
import { withOrgEvent } from "../sidebar/org";
import { eventFrom } from "../remote/route";
import { readStatus } from "../remote/remote";
import { extractSnapshotEvents } from "../agents/servers";
import { onProjectScriptsEvent } from "../project/ProjectScripts";
import { pullsChanged } from "../project/Pulls";
import { addClips, attachedHere, bindBoardAndGlobalListeners, paintBoard, panelClosed, panelOpened, stepsSoon, swarmPrime, swarmSoon } from "./board";
import {
  allowCommands, chatPoke, closePops, closeProject, closeWindows, ensureChat, helloNeeds,
  loadHistory, loadProjects, loadReview, loadUsage, openChatById, openProject, openSaved, openSetup,
  openWaiting, paintNeeds, paintProject, paintSideSoon, projectDeleted, projectRenamed, refresh,
  reloadReview, reloadSaved, runState, rvAnswered, savePlace, say, sayTop, select, setView, showAll,
  showDraft, showNewProject, showProject, sideToStore, statusToStore,
} from "./nav";

function overviewNote(e: any) {
  if (!e.agent || (e.kind !== "tool" && e.kind !== "user")) return;
  const p = app.agents.get(e.agent);
  if (!p) return;
  if (e.kind === "user") { p.steps = 0; stepsSoon(); return; }
  p.steps = (p.steps || 0) + 1;
  if (e.id > app.bootMark) p.recent = (p.recent || []).concat([{ label: e.label, t: Date.now() }]).slice(-4);
  stepsSoon();
}

function onPromo(e: any) {
  const c = e.card || {}; fridaeApp().promos.add(c);
  const p = e.agent && app.agents.get(e.agent);
  if (!p || !c.id || !shortsEnabled(app.status, app.projects.projects?.find(x => x.path === p.project?.path))) return;
  const prev = (p.promoSeen ||= {})[c.id];
  if (prev !== undefined && prev >= (c.mtime || 0)) return;
  p.promoSeen[c.id] = c.mtime || 0;
  fridaeApp().chat.line(p, `${prev === undefined ? "Short ready: " : "Short updated: "}${c.title || (c.folder ? prName(c.folder) : c.id)} —`, "Open in Shorts", () => fridaeApp().promos.show(c.id, e.agent), true);
}

function onReviewItem(e: any) {
  reloadReview();
  const it = e.item || {}, p = it.by_chat && app.agents.get(it.by_chat);
  if (!p || !it.id || it.status !== "waiting" || (p.reviewSeen ||= {})[it.id]) return;
  p.reviewSeen[it.id] = true;
  fridaeApp().chat.line(p, `Ready for you to look at: ${it.title || "Untitled"} —`, "Show it", () => openWaiting(e.project, it.id));
}

const refreshAgents = () => window.dispatchEvent(new Event("fridae-agents-refresh"));
const applyUserCss = (e: any) => { if (typeof (window as any).__applyUserCss === "function") (window as any).__applyUserCss(e); };

const LIVE_DRAFT_KEY = "fridae_live_draft";
function stashLiveDraft(persist: boolean) {
  const b = document.getElementById("box") as HTMLTextAreaElement | null;
  if (!b || !b.value) return;
  const payload = JSON.stringify({ v: b.value, s: b.selectionStart ?? b.value.length, e: b.selectionEnd ?? b.value.length, at: Date.now() });
  try { (persist ? localStorage : sessionStorage).setItem(b.dataset.draftKey || LIVE_DRAFT_KEY, payload); } catch {}
}

function hotSwapAppCss(hash: string) {
  const prev = document.querySelector<HTMLLinkElement>('link[rel="stylesheet"][href*="app.css"]');
  if (!prev) return false;
  const next = document.createElement("link");
  next.rel = "stylesheet";
  next.href = "app.css?v=" + encodeURIComponent((hash || String(Date.now())).slice(0, 16));
  next.onload = () => { prev.remove(); dressPage(); };
  next.onerror = () => next.remove();
  prev.after(next);
  return true;
}

let uiReloadTimer: any = 0;
let uiReloadBound: (() => void) | null = null;
function scheduleLiveUiReload(hash: string) {
  const key = hash || String(Date.now());
  try { if (sessionStorage.getItem("fridae_ui_hash") === key) return; } catch {}
  const fire = () => {
    clearTimeout(uiReloadTimer);
    if (uiReloadBound) { uiReloadBound(); uiReloadBound = null; }
    try { sessionStorage.setItem("fridae_ui_hash", key); } catch {}
    stashLiveDraft(false);
    sayTop("Updated fridae UI — reloading…");
    setTimeout(() => location.reload(), 220);
  };
  const b = document.getElementById("box") as HTMLTextAreaElement | null;
  if (!b || document.activeElement !== b || !b.value.trim()) { fire(); return; }
  /* User is actively typing a message: wait until a 2s typing pause or blur so we never interrupt mid-word */
  if (uiReloadBound) { uiReloadBound(); uiReloadBound = null; }
  const bump = () => { clearTimeout(uiReloadTimer); uiReloadTimer = setTimeout(fire, 2000); };
  const onBlur = () => fire();
  b.addEventListener("input", bump);
  b.addEventListener("blur", onBlur);
  uiReloadBound = () => { b.removeEventListener("input", bump); b.removeEventListener("blur", onBlur); };
  bump();
}

type BatchEffects = { pokeCurrent: boolean; syncSide: boolean; needHistory: boolean; needRefresh: boolean };
const newBatch = (): BatchEffects => ({ pokeCurrent: false, syncSide: false, needHistory: false, needRefresh: false });
function flushBatch(b: BatchEffects) {
  if (b.syncSide) sideToStore();
  if (b.needHistory) loadHistory();
  if (b.needRefresh) refresh();
  if (b.pokeCurrent) chatPoke();
}

const GLOBAL_EVENTS: Record<string, (e: any, live: boolean, batch?: BatchEffects) => void> = {
  setup: (e) => fridaeApp().store.set({ setupOut: e.text }),
  tts: (e, live) => { if (live && (e.done || e.failed || e.removed)) void loadVoice(); },
  shorts_connections: (_, live) => { if (live) connections.refresh(); },
  shorts_schedule: (_, live) => { if (live) schedule.refresh(); },
  shorts_guides: (_, live) => { if (live) guides.refresh(); },
  promo_engine: (e) => fridaeApp().promos.onEngine(e),
  rag_setup: () => fridaeApp().settings.rag(),
  mode: (e, live) => { if (live || app.bootMark === Infinity) fridaeApp().chat.setGemini(e.gemini); },
  clips: (e, live) => { if (live) addClips(e.paths || []); },
  attached: (e, live) => { if (live) attachedHere(e); },
  promo: onPromo, review: onReviewItem,
  project_scripts: (e, live) => { if (live) onProjectScriptsEvent(e); },
  swarm: (e) => swarmSoon(e.lead),
  alert_open: (e, live) => { if (live && e.chat) { closeWindows(); openChatById(e.chat); } },
  routines_changed: (_e, live) => { if (live) { fridaeApp().routines.soon(); refreshAgents(); } },
  server_agents_changed: (_e, live) => { if (live) refreshAgents(); },
  pulls: (e, live) => { if (live) pullsChanged(e.project); },
  tasks_changed: (_e, live) => { if (live) refreshAgents(); },
  official_plugins: (_,live) => { if(live) void refresh(); },
  vault_sync: (_e, live) => { if (live) window.dispatchEvent(new Event("vault_sync")); },
  server_hooks_changed: (_e, live) => { if (live) refreshAgents(); },
  projects_changed: (_e, live) => { if (live) loadProjects(); },
  history_changed: (_e, live, batch) => { if (live) { if (batch) batch.needHistory = true; else loadHistory(); } },
  settings_changed: (_e, live, batch) => { if (live) { if (_e.what === "tts") void loadVoice(); if (batch) batch.needRefresh = true; else refresh(); } },
  accounts_changed: (e, live, batch) => { if (e.machine) void readStatus(e.machine, true); else if (live) { if (batch) batch.needRefresh = true; else refresh(); } },
  user_css: (e, live) => { if (live) applyUserCss(e); },
  ui_updated: (e, live) => {
    if (!live) return;
    if (e.css_only && hotSwapAppCss(String(e.hash || ""))) { sayTop("Updated fridae styles."); return; }
    scheduleLiveUiReload(String(e.hash || ""));
  },
  update_restarting: (e, live) => {
    if (!live) return;
    stashLiveDraft(true);
    sayTop(`Installing fridae ${e.version || "update"} — reopening…`);
  },
  theme_set: (e, live) => {
    if (!live) return;
    const id = THEME_ORDER.includes(e.themeId) ? e.themeId : themeChoice.id;
    const mode = ["light", "dark", "system"].includes(e.appearance) ? e.appearance : themeChoice.mode;
    if (id !== themeChoice.id || mode !== themeChoice.mode) { setTheme({ id, mode }); fridaeApp().store.set({ theme: { ...themeChoice } }); }
  },
};

const SIDE_KINDS = new Set(["busy", "done", "agent_new", "project", "error", "handed_back", "tree"]);

function onEvent(e: any, batch?: BatchEffects) {
  const live = e.id > app.bootMark, globalHandler = GLOBAL_EVENTS[e.kind];
  if (globalHandler) { globalHandler(e, live, batch); return; }
  if (!e.agent) return;
  if (e.kind === "agent_removed") {
    const p = app.agents.get(e.agent);
    if (!p) return;
    app.agents.delete(e.agent); fridaeApp().chat.closed(p);
    if (app.current === e.agent) {
      app.current = null;
      if (app.bootMark !== Infinity && app.view === "chat") {
        const par = isHelper(p) && p.parent && app.agents.has(p.parent) ? p.parent : null;
        if (par) select(par); else if (app.curProj !== null) showProject(app.curProj, "chat");
      }
    }
    if (batch) { batch.syncSide = true; batch.needHistory = true; batch.needRefresh = true; } else { sideToStore(); loadHistory(); refresh(); }
    return;
  }
  if (e.kind === "org") {
    /* another computer's chats are not sorted here: its saved-chats reply carries no such values to hold them */
    if (machineOf(e.agent)) return;
    const next = withOrgEvent(app.saved, e);
    if (next) { app.saved = next; fridaeApp().store.set({ saved: app.saved }); }
    return;
  }
  const p = pane(e.agent), wasBusy = p.busy;
  if (fridaeApp().chat.event(p, e) === "auto") { if (batch) batch.syncSide = true; else sideToStore(); return; }
  if (e.kind === "agent_new") {
    if (app.pendingSelect?.id === p.id) { const t = app.pendingSelect.tab; app.pendingSelect = null; select(p.id); if (t) setView(t); }
    if (batch) batch.needHistory = true; else loadHistory();
  } else if (e.kind === "agent_cleared" || e.kind === "agent_persistent" || e.kind === "agent_owner") { if (batch) { batch.syncSide = true; batch.needHistory = true; } else { sideToStore(); loadHistory(); } }
  else if (e.kind === "helper_started") paintSideSoon();
  else if (e.kind === "tree") { if (batch) batch.syncSide = true; else sideToStore(); }
  else if (e.kind === "project") {
    if (p.id === app.current && app.bootMark !== Infinity && app.curProj !== projKey(p)) { app.curProj = projKey(p); savePlace(); }
    paintProject(); if (batch) batch.syncSide = true; else sideToStore();
  } else if ((e.kind === "usage" || (e.kind === "busy" && p.busy)) && live) loadUsage();
  else if (e.kind === "done") {
    if (batch) { batch.needRefresh = true; batch.needHistory = true; } else { refresh(); loadHistory(); }
    if (p.project && projKey(p) === app.curProj) fridaeApp().project.done(app.curProj!);
  }
  const xpWords = isHelper(p) ? xpState(p)[0] : "";
  if (xpWords && live && (e.kind === "busy" || (e.kind === "done" && wasBusy) || (e.kind === "agent_new" && !e.restored))) app.xpWhen.set(p.id, Date.now());
  if (SIDE_KINDS.has(e.kind) || xpWords !== (p.xpWords || "")) { p.xpWords = xpWords; paintSideSoon(); }
  if (e.agent === app.current) { if (batch) batch.pokeCurrent = true; else chatPoke(); }
}

function remoteEvents(list: any[]) {
  const batch = newBatch();
  for (const e of list) { onEvent(e, batch); overviewNote(e); }
  batch.syncSide = false; /* the final sideToStore below covers it once */
  flushBatch(batch);
  if (list.length > 40) fridaeApp().chat.calm();
  if (list.length) fridaeApp().chat.waiting();
  sideToStore();
}

function bootView() {
  const list = app.projects.projects || [], hasLoose = [...app.agents.values()].some((p) => isChat(p) && !p.project && p.started);
  if (!list.length && !app.status?.first_run && !hasLoose) { showNewProject(); return; }
  const known = (k: string) => (k === "" ? !!(app.status?.first_run || hasLoose) : list.some((x: any) => x.path === k));
  let key = app.curProj !== null && known(app.curProj) ? app.curProj : null;
  if (key === null) {
    const p = [...app.agents.values()].filter((x) => isChat(x) && x.started && x.project).pop();
    key = p ? projKey(p) : list.length ? list[0].path : "";
  }
  if (list.some((x: any) => runActive(app.rvAll[x.path]?.run) || projState(x.path).n)) { app.homeProj = key; showAll(); return; }
  showProject(key, isPage(app.view) ? "chat" : app.view);
}

async function poll() {
  const f = fridaeApp();
  let replay: { agent: string; until: number } | null = null;
  let resync = false, stream: AbortController | undefined;
  const applyBatch = (r: any, replace = false): boolean => {
    if (resync && !replace) return true;
    if (!r || !Array.isArray(r.events)) return true;
    if (r.boot !== undefined) { if (app.appBoot !== null && r.boot !== app.appBoot) { location.reload(); return false; } app.appBoot = r.boot; }
    const first = !app.booted; app.booted = true;
    // A lost portion of the event ring can return either a tail or a full
    // snapshot with synthetic IDs. Neither is safe to append as a live delta.
    if (!first && !replace && r.events.length && r.events.some((e: any, i: number) =>
        e.id !== app.after + i + 1 || (e.kind === "agent_new" && e.restored && !e.replay_count && app.agents.get(e.agent)?.started))) {
      resync = true;
      stream?.abort();
      return true;
    }
    if (replace) {
      replay = null;
      app.after = 0;
      app.bootMark = r.events.at(-1)?.id || 0;
      resync = false;
    }
    const batch = newBatch();
    for (const e of r.events) {
      if (replace && e.kind === "agent_new") {
        const existing = app.agents.get(e.agent);
        if (existing) f.chat.event(existing, { kind: "rewound", id: 0, agent: e.agent });
      }
      if (!first && !replace && typeof e.id === "number" && e.id > 0 && e.id <= app.after) continue;
      if (typeof e.id === "number" && e.id > app.after) app.after = e.id;
      // An open-chat response can beat the same atomic batch over SSE.
      // Bound the skip by bus ID so even a connection gap cannot hide a live reply.
      if (replay && e.id > replay.until) replay = null;
      if (replay && e.agent === replay.agent) continue;
      if (!first && !replace && e.kind === "agent_new" && e.restored && e.replay_count > 0 && app.agents.get(e.agent)?.started) {
        replay = { agent: e.agent, until: e.id + e.replay_count };
        continue;
      }
      onEvent(e, batch); overviewNote(e);
    }
    if (first) {
      /* The boot already refreshed the page and loaded history; replaying the backlog must not fetch them again. */
      batch.needHistory = false;
      batch.needRefresh = false;
    }
    flushBatch(batch);
    if (r.events.length > 40) f.chat.calm();
    if (r.events.length) f.chat.waiting();
    if (first) { app.bootMark = app.after; bootView(); f.chat.toLatest(); swarmPrime(); f.remote.start(); }
    return true;
  };
  if (ONCE) {
    const r = await f.api("/api/events?after=0&wait=0&recent=1");
    for (const e of r.events) { onEvent(e); overviewNote(e); }
    if (SHOW) select(SHOW);
    f.chat.toLatest(); swarmPrime();
    if (OPEN_MENU) docEl("model")?.click();
    return;
  }
  let sseFallback = false;
  for (;;) {
    try {
      if (resync) {
        if (!applyBatch(await f.api("/api/events?after=0&wait=0&recent=1"), true)) return;
        continue;
      }
      if (!app.booted || sseFallback) { if (!applyBatch(await f.api("/api/events?after=" + app.after + (app.booted ? "" : "&wait=0&recent=1")))) return; }
      else {
        stream = new AbortController();
        if ((await streamSse("/api/events/stream?after=" + app.after, applyBatch, stream.signal)) === "unsupported") sseFallback = true;
        else if (!resync) await new Promise((ok) => setTimeout(ok, 200));
      }
    } catch { await new Promise((ok) => setTimeout(ok, sseFallback ? 800 : 500)); }
  }
}

function hydrateSnapshot(id: string, snapshot: any) {
  const events = extractSnapshotEvents(snapshot);
  if (!id || !events.length) return;
  const f = fridaeApp(), existing = app.agents.get(id);
  if (existing && (existing.started || existing.busy || f.chat.rows(id) > 1)) return;
  const m = machineOf(id), batch = newBatch(); pane(id);
  for (const raw of events) {
    const ev = m ? eventFrom(m, raw, false) : { ...raw, id: 0 };
    if (!ev) continue;
    if (!ev.agent) ev.agent = id;
    onEvent(ev, batch); overviewNote(ev);
  }
  batch.syncSide = true;
  flushBatch(batch);
  f.chat.calm(); if (app.current === id) f.chat.toLatest();
}

const MOUNTS: [string, string][] = [
  ["chat-top", "top"], ["chat", "chat-main"], ["sidebar", "side"], ["side-over", "side-over"],
  ["overview", "allproj"], ["settings", "sd"], ["usage", "ud"],
  ["win-bar", "win-bar"], ["promos", "promos"], ["newproj", "newproj"], ["project", "pd"], ["lightbox", "light-host"],
];

export function bootApp() {
  const f = fridaeApp();
  Object.assign(hooks, { paintNeeds, openSetup, openChatById, setView, closeOverlays: () => closeWindows(true) });

  f.chat.init({
    agents: app.agents, rvAll: app.rvAll, SW, STAGE_NAMES,
    get current() { return app.current; }, get curProj() { return app.curProj; }, get view() { return app.view; },
    get status() { return boxStatus(); }, get projects() { return app.projects; }, get saved() { return app.saved; },
    get AIS() { return boxAis(); }, get bootMark() { return app.bootMark; }, get draftOn() { return app.draftOn; },
    setDraftAi: (id: string) => { app.draftAi = id; }, tied: (p: any) => { delete app.wantProj[p.id]; },
    select, showDraft, showProject, ensureChat, setView, openProject, openChatById, openSaved,
    loadHistory, loadReview, loadProjects, refresh, openWaiting, reviewAnswered: rvAnswered,
    paintProject, paintNeeds, helloNeeds, say, sayTop, slideMark, isHelper, isHome, isPage, isGameProj,
    projectChats, thingOf, prName, aiName, chatAi, caps, modeKept, leadsRun, runState,
    runActive, stageName, xpState, splitExpert, memberOf, bdName, chatKnown,
    frontProj: () => (isPage(app.view) || !app.curProj ? null : (app.projects.projects || []).find((x: any) => x.path === app.curProj) || { path: app.curProj, name: prName(app.curProj) }),
    startStep, plainProj, parentFor, allowed, allowCommands,
  });

  f.setHost({
    refresh, panelOpened, panelClosed, closePops, closeProject, loadProjects, say, sayTop, allowCommands,
    reloadSaved, setScale, showAll, showNewProject, setView, showProject, openChatById, openSaved,
    hydrateSnapshot, openWaiting, projectRenamed, projectDeleted, remoteEvents,
    openChat: (id: string) => { select(id); setView("chat"); },
    chatMoved: (id: string, project: any) => {
      const p = app.agents.get(id);
      if (!p) return;
      p.project = project && typeof project === "object" ? project : { path: "" };
      p.projectId = p.project.projectId || ""; delete app.wantProj[id];
      if (app.current === id) select(id); else sideToStore();
    },
    newChat: (key: string) => { closeWindows(); showProject(key, "chat"); showDraft(key); f.chat.front(true); },
    ink: () => INK_RGB,
    anyBusy: () => [...app.agents.values()].some((x) => x.busy),
    example: (example: string) => {
      closeWindows();
      if (example === "@newproj") showNewProject(); else if (example === "@promos") setView("promos");
      else { setView("chat"); f.chat.setBox(example); }
    },
    setTheme: (next: { id: string; mode: string }) => { setTheme(next); f.store.set({ theme: { ...themeChoice } }); },
    themes: () => ({ THEMES, ORDER: THEME_ORDER, colors: themeColors }),
  });

  f.store.set({ theme: { ...themeChoice } });
  for (const [name, id] of MOUNTS) f.mount(name, docEl(id));
  setScale(app.scale);
  bindBoardAndGlobalListeners();

  Promise.all([refresh().catch(() => {}), loadProjects().then(() => loadReview())]).then(() => poll());
  f.api("/api/user-theme").then((r: any) => { if (r?.ok) applyUserCss(r); }, () => {});
  loadHistory(); void loadVoice();

  let stTick = 0, rvTicks = 0;
  if (!ONCE) {
    setInterval(() => {
      if (document.hidden) return;
      const st = app.status.update?.status; stTick += 1500;
      if (st === "downloading" || st === "checking" || stTick >= 15000) { stTick = 0; refresh(); }
    }, 1500);
    document.addEventListener("visibilitychange", () => { if (!document.hidden) { stTick = 0; refresh(); loadReview(); } });
    setInterval(() => {
      if (document.hidden || !app.projects.length) return;
      const p = app.view === "chat" && app.current && app.agents.get(app.current);
      if (p?.busy) return;
      if (++rvTicks % 2 === 0) loadReview(); else if (p?.waitRow?.path) loadReview(p.waitRow.path);
    }, 15000);
  }
}
