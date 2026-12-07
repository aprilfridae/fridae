import {
  ONCE, OPEN_MENU, SHOW, STAGE_NAMES, SW, aiName, allowed, app, boxAis, boxStatus, caps,
  chatAi, chatKnown, docEl, fridaeApp, hooks, isChat, isGameProj, isHelper, isPage, leadsRun,
  modeKept, pane, parentFor, plainProj, prName, projKey, projState, projectChats, runActive,
  setScale, slideMark, splitExpert, stageName, startStep, thingOf, xpState, memberOf, machineOf,
} from "./state";
import { streamSse } from "../api";
import { eventFrom } from "../remote/route";
import { readStatus } from "../remote/remote";
import { extractSnapshotEvents, isAgentChatId, isDirectorChatId } from "../agents/servers";
import { addClips, attachedHere, bindBoardAndGlobalListeners, paintBoard, panelClosed, panelOpened, stepsSoon, swarmFocus, swarmPrime, swarmSoon } from "./board";
import {
  allowCommands, closePops, closeProject, closeRoutines, closeSetup, closeUsage, ensureChat, helloNeeds,
  loadHistory, loadProjects, loadReview, loadUsage, openChatById, openProject, openSaved, openSetup,
  openWaiting, paintNeeds, paintProject, paintRunBar, paintSwitch, paintView, projectDeleted,
  projectRenamed, refresh, reloadReview, reloadSaved, runState, rvAnswered, say, select,
  setView, showAll, showDraft, showNewProject, showProject, sideToStore, statusToStore,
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
  const c = e.card || {};
  fridaeApp().promos.add(c);
  const p = e.agent && app.agents.get(e.agent);
  if (!p || !c.id) return;
  p.promoSeen = p.promoSeen || {};
  const prev = p.promoSeen[c.id];
  if (prev !== undefined && prev >= (c.mtime || 0)) return;
  p.promoSeen[c.id] = c.mtime || 0;
  fridaeApp().chat.line(
    p,
    (prev === undefined ? "Promo ready: " : "Promo updated: ") + (c.folder ? prName(c.folder) : c.id) + " —",
    "Open in Promos",
    () => fridaeApp().promos.show(c.id, e.agent)
  );
}

function onReviewItem(e: any) {
  reloadReview();
  const it = e.item || {}, p = it.by_chat && app.agents.get(it.by_chat);
  if (!p || !it.id || it.status !== "waiting") return;
  p.reviewSeen = p.reviewSeen || {};
  if (p.reviewSeen[it.id]) return;
  p.reviewSeen[it.id] = true;
  fridaeApp().chat.line(p, "Ready for you to look at: " + (it.title || "Untitled") + " —", "Show it", () => openWaiting(e.project, it.id));
}

function onStudioRun(e: any) {
  if (app.rvAll[e.project]) { app.rvAll[e.project].run = e.run; paintRunBar(); fridaeApp().chat.poke(); }
  reloadReview();
}

function onEvent(e: any) {
  if (e.kind === "setup") { fridaeApp().store.set({ setupOut: e.text }); return; }
  if (e.kind === "promo_engine") { fridaeApp().promos.onEngine(e); return; }
  if (e.kind === "rag_setup") { fridaeApp().settings.rag(); return; }
  if (e.kind === "mode") { if (e.id > app.bootMark || app.bootMark === Infinity) fridaeApp().chat.setGemini(e.gemini); return; }
  if (e.kind === "clips") { if (e.id > app.bootMark) (app.view === "promos" ? fridaeApp().promos.addPaths : addClips)(e.paths || []); return; }
  if (e.kind === "attached") { if (e.id > app.bootMark) attachedHere(e); return; }
  if (e.kind === "promo") { onPromo(e); return; }
  if (e.kind === "review") { onReviewItem(e); return; }
  if (e.kind === "studio_run") { onStudioRun(e); return; }
  if (e.kind === "swarm") { swarmSoon(e.lead); return; }
  if (e.kind === "alert_open") {
    if (e.id > app.bootMark && e.chat) { closeSetup(); closeUsage(); closeRoutines(); openChatById(e.chat); }
    return;
  }
  if (e.kind === "routines_changed") {
    if (e.id > app.bootMark) {
      fridaeApp().routines.soon();
      window.dispatchEvent(new Event("fridae-agents-refresh"));
    }
    return;
  }
  if (e.kind === "server_agents_changed" || e.kind === "tasks_changed" || e.kind === "server_hooks_changed") {
    if (e.id > app.bootMark) window.dispatchEvent(new Event("fridae-agents-refresh"));
    return;
  }
  if (e.kind === "projects_changed") { if (e.id > app.bootMark) loadProjects(); return; }
  if (e.kind === "history_changed") { if (e.id > app.bootMark) loadHistory(); return; }
  if (e.kind === "settings_changed") { if (e.id > app.bootMark) refresh(); return; }
  if (e.kind === "accounts_changed") {
    if (e.machine) { void readStatus(e.machine, true); return; }
    if (e.id > app.bootMark) refresh();
    return;
  }
  if (e.kind === "user_css") {
    if (e.id > app.bootMark && typeof (window as any).__applyUserCss === "function") (window as any).__applyUserCss(e);
    return;
  }
  if (e.kind === "theme_set") {
    if (e.id > app.bootMark) {
      const id = THEME_ORDER.includes(e.themeId) ? e.themeId : themeChoice.id;
      const mode = ["light", "dark", "system"].includes(e.appearance) ? e.appearance : themeChoice.mode;
      if (id !== themeChoice.id || mode !== themeChoice.mode) {
        setTheme({ id, mode });
        fridaeApp().store.set({ theme: Object.assign({}, themeChoice) });
      }
    }
    return;
  }
  if (!e.agent) return;
  if (e.kind === "agent_removed") {
    const p = app.agents.get(e.agent);
    if (!p) return;
    app.agents.delete(e.agent);
    fridaeApp().chat.closed(p);
    if (app.current === e.agent) {
      app.current = null;
      if (app.bootMark !== Infinity && app.view === "chat") {
        const par = isHelper(p) && p.parent && app.agents.has(p.parent) ? p.parent : null;
        if (par) select(par);
        else if (app.curProj !== null) showProject(app.curProj, "chat");
      }
    }
    sideToStore();
    loadHistory();
    refresh();
    return;
  }
  const p = pane(e.agent), wasBusy = p.busy;
  if (fridaeApp().chat.event(p, e) === "auto") { sideToStore(); return; }
  if (e.kind === "agent_new") {
    if (app.pendingSelect && app.pendingSelect.id === p.id) {
      const t = app.pendingSelect.tab;
      app.pendingSelect = null;
      select(p.id);
      if (t) setView(t);
    }
    loadHistory();
  } else if (e.kind === "agent_cleared" || e.kind === "agent_persistent" || e.kind === "agent_owner") {
    sideToStore();
    loadHistory();
  } else if (e.kind === "helper_started") {
    paintSideSoon();
  } else if (e.kind === "project") {
    if (p.id === app.current && app.bootMark !== Infinity && app.curProj !== projKey(p)) { app.curProj = projKey(p); savePlace(); }
    paintProject();
    sideToStore();
  } else if (e.kind === "usage") {
    if (e.id > app.bootMark) loadUsage();
  } else if (e.kind === "busy") {
    if (p.busy && e.id > app.bootMark) loadUsage();
  } else if (e.kind === "done") {
    refresh();
    loadHistory();
    if (p.project && projKey(p) === app.curProj) fridaeApp().project.done(app.curProj!);
  }
  const xpWords = isHelper(p) ? xpState(p)[0] : "";
  if (xpWords && e.id > app.bootMark && (e.kind === "busy" || (e.kind === "done" && wasBusy) || (e.kind === "agent_new" && !e.restored))) {
    app.xpWhen.set(p.id, Date.now());
  }
  if (["busy", "done", "agent_new", "project", "error", "handed_back"].includes(e.kind) || xpWords !== (p.xpWords || "")) {
    p.xpWords = xpWords;
    paintSideSoon();
  }
  if (e.agent === app.current) fridaeApp().chat.poke();
}

function savePlace() {
  if (app.curProj !== null) {
    app.homeProj = app.curProj;
    if (!isPage(app.view)) app.lastTab[app.curProj] = app.view;
  }
  try {
    localStorage.setItem(
      "place",
      JSON.stringify({ proj: app.homeProj === null ? "" : app.homeProj, view: app.view === "all" ? "all" : isPage(app.view) ? "chat" : app.view })
    );
  } catch {}
}

let sideSoonPending = false;
function paintSideSoon() {
  if ((app.bootMark === Infinity && !ONCE) || sideSoonPending) return;
  sideSoonPending = true;
  requestAnimationFrame(() => { sideSoonPending = false; sideToStore(); });
}

function remoteEvents(list: any[]) {
  for (const e of list) { onEvent(e); overviewNote(e); }
  if (list.length > 40) fridaeApp().chat.calm();
  if (list.length) fridaeApp().chat.waiting();
  sideToStore();
}

function bootView() {
  const list = app.projects.projects || [];
  const hasLoose = [...app.agents.values()].some(
    (p) => isChat(p) && !p.persistent && !p.agentOwner && !isDirectorChatId(p.id) && !isAgentChatId(p.id) && !p.project && p.started
  );
  if (list.length === 0 && !app.status?.first_run && !hasLoose) {
    showNewProject();
    return;
  }
  const known = (k: string) =>
    k === "" ? !!(app.status?.first_run || hasLoose) : list.some((x: any) => x.path === k);
  let key = app.curProj !== null && known(app.curProj) ? app.curProj : null;
  if (key === null) {
    const p = [...app.agents.values()].filter((x) => isChat(x) && x.started && x.project).pop();
    key = p ? projKey(p) : list.length ? list[0].path : "";
  }
  const going = list.some((x: any) => runActive(app.rvAll[x.path] && app.rvAll[x.path].run) || projState(x.path).n);
  if (going) { app.homeProj = key; showAll(); return; }
  showProject(key, isPage(app.view) ? "chat" : app.view);
}

async function poll() {
  const f = fridaeApp();
  const applyBatch = (r: any): boolean => {
    if (!r || !Array.isArray(r.events)) return true;
    if (r.boot !== undefined) {
      if (app.appBoot !== null && r.boot !== app.appBoot) { location.reload(); return false; }
      app.appBoot = r.boot;
    }
    const first = !app.booted;
    app.booted = true;
    for (const e of r.events) { app.after = e.id; onEvent(e); overviewNote(e); }
    if (r.events.length > 40) f.chat.calm();
    if (r.events.length) f.chat.waiting();
    if (first) {
      app.bootMark = app.after;
      bootView();
      f.chat.toLatest();
      swarmPrime();
      f.remote.start();
    }
    return true;
  };
  if (ONCE) {
    const r = await f.api("/api/events?after=0&wait=0");
    for (const e of r.events) { onEvent(e); overviewNote(e); }
    if (SHOW) select(SHOW);
    f.chat.toLatest();
    swarmPrime();
    if (OPEN_MENU && docEl("model")) docEl("model").click();
    return;
  }
  let sseFallback = false;
  for (;;) {
    try {
      if (!app.booted || sseFallback) {
        const r = await f.api("/api/events?after=" + app.after + (app.booted ? "" : "&wait=0"));
        if (!applyBatch(r)) return;
      } else {
        const st = await streamSse("/api/events/stream?after=" + app.after, applyBatch);
        if (st === "unsupported") sseFallback = true;
        else await new Promise((ok) => setTimeout(ok, 200));
      }
    } catch {
      await new Promise((ok) => setTimeout(ok, sseFallback ? 800 : 500));
    }
  }
}

function hydrateSnapshot(id: string, snapshot: any) {
  const events = extractSnapshotEvents(snapshot);
  if (!id || !events.length) return;
  const f = fridaeApp();
  const existing = app.agents.get(id);
  if (existing && (existing.started || existing.busy || f.chat.rows(id) > 1)) return;
  const m = machineOf(id);
  pane(id);
  for (const raw of events) {
    const ev = m ? eventFrom(m, raw, false) : { ...raw, id: 0 };
    if (!ev) continue;
    if (!ev.agent) ev.agent = id;
    onEvent(ev);
    overviewNote(ev);
  }
  sideToStore();
  if (app.current === id) f.chat.toLatest();
}

export function bootApp() {
  const f = fridaeApp();
  hooks.paintNeeds = paintNeeds;
  hooks.paintBoard = paintBoard;
  hooks.openSetup = openSetup;
  hooks.openChatById = openChatById;
  hooks.closeOverlays = () => { closeSetup(); closeUsage(); closeRoutines(); closeProject(); };
  hooks.setView = setView;

  f.chat.init({
    agents: app.agents,
    rvAll: app.rvAll,
    SW,
    STAGE_NAMES,
    get current() { return app.current; },
    get curProj() { return app.curProj; },
    get view() { return app.view; },
    get status() { return boxStatus(); },
    get projects() { return app.projects; },
    get saved() { return app.saved; },
    get AIS() { return boxAis(); },
    get bootMark() { return app.bootMark; },
    get draftOn() { return app.draftOn; },
    setDraftAi: (id: string) => { app.draftAi = id; },
    tied: (p: any) => { delete app.wantProj[p.id]; },
    select,
    showDraft,
    showProject,
    ensureChat,
    setView,
    openProject,
    openChatById,
    openSaved,
    loadHistory,
    loadReview,
    loadProjects,
    refresh,
    openWaiting,
    reviewAnswered: rvAnswered,
    paintProject,
    paintNeeds,
    helloNeeds,
    say,
    slideMark,
    isHelper,
    isPage,
    isGameProj,
    projectChats,
    thingOf,
    prName,
    aiName,
    chatAi,
    caps,
    modeKept,
    leadsRun,
    runState,
    runActive,
    stageName,
    xpState,
    splitExpert,
    memberOf,
    bdName: (s: any) => String(s || "").trim().replace(/^@/, "").toLowerCase(),
    chatKnown,
    frontProj: () => (isPage(app.view) || !app.curProj ? null : (app.projects.projects || []).find((x: any) => x.path === app.curProj) || { path: app.curProj, name: prName(app.curProj) }),
    startStep,
    plainProj,
    parentFor,
    allowed,
    allowCommands,
  });

  f.setHost({
    refresh,
    panelOpened,
    panelClosed,
    closePops,
    closeProject,
    loadProjects,
    say,
    allowCommands,
    reloadSaved,
    setScale,
    showAll,
    showNewProject,
    setView,
    showProject,
    openChatById,
    openSaved,
    hydrateSnapshot,
    openWaiting,
    projectRenamed,
    projectDeleted,
    openChat: (id: string) => { select(id); setView("chat"); },
    /* a chat moved to another project (the sidebar's drag or menu): listed there at once, and the project comes along
       to the front when the chat is the one in front (its "project" event, which follows, says the same) */
    chatMoved: (id: string, project: any) => {
      const p = app.agents.get(id); if (!p) return;
      p.project = project && typeof project === "object" ? project : { path: "" }; p.projectId = p.project.projectId || ""; delete app.wantProj[id];
      if (app.current === id) select(id); else sideToStore();
    },
    newChat: (key: string) => { closeSetup(); closeUsage(); closeRoutines(); showProject(key, "chat"); showDraft(key); f.chat.front(true); },
    ink: () => INK_RGB,
    anyBusy: () => [...app.agents.values()].some((x) => x.busy),
    example: (example: string) => {
      closeSetup(); closeUsage(); closeRoutines();
      if (example === "@newproj") showNewProject();
      else if (example === "@promos") setView("promos");
      else { setView("chat"); f.chat.setBox(example); }
    },
    setTheme: (next: { id: string; mode: string }) => { setTheme(next); f.store.set({ theme: Object.assign({}, themeChoice) }); },
    themes: () => ({ THEMES, ORDER: THEME_ORDER, colors: themeColors }),
    remoteEvents,
    swarmCeiling: (n: number) => {
      app.status.swarm_ceiling = n;
      for (const s of app.swarm.values()) s.ceiling = n;
      paintBoard();
      statusToStore();
    },
  });

  f.store.set({ theme: Object.assign({}, themeChoice) });
  f.mount("chat-top", docEl("top"));
  f.mount("chat", docEl("chat-main"));
  f.mount("sidebar", docEl("side"));
  f.mount("side-over", docEl("side-over"));
  f.mount("overview", docEl("allproj"));
  f.mount("settings", docEl("sd"));
  f.mount("usage", docEl("ud"));
  f.mount("routines", docEl("rd"));
  f.mount("win-bar", docEl("win-bar"));
  f.mount("promos", docEl("promos"));
  f.mount("newproj", docEl("newproj"));
  f.mount("project", docEl("pd"));
  f.mount("lightbox", docEl("light-host"));

  setScale(app.scale);
  bindBoardAndGlobalListeners();

  Promise.all([refresh().catch(() => {}), loadProjects().then(() => loadReview())]).then(() => poll());
  f.api("/api/user-theme").then((r: any) => { if (r && r.ok && typeof (window as any).__applyUserCss === "function") (window as any).__applyUserCss(r); }, () => {});
  f.promos.load();
  loadHistory();

  let stTick = 0;
  if (!ONCE) {
    setInterval(() => {
      if (document.hidden) return;
      const st = (app.status.update || {}).status, quick = st === "downloading" || st === "checking";
      stTick += 1500;
      if (quick || stTick >= 4000) { stTick = 0; refresh(); }
    }, 1500);
    document.addEventListener("visibilitychange", () => { if (!document.hidden) { stTick = 0; refresh(); loadReview(); } });
    let rvTicks = 0;
    setInterval(() => {
      if (document.hidden) return;
      const p = app.view === "chat" && app.current && app.agents.get(app.current);
      if (p && p.busy) return;
      const key = p && p.waitRow && p.waitRow.path;
      if (++rvTicks % 4 === 0) loadReview();
      else if (key) loadReview(key);
    }, 5000);
  }
}
