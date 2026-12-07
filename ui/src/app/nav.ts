import {
  ALL_AIS, VIEWS, aiName, api, app, boxAis, chatAi, composerEl, defaultAi, docEl, el, fridaeApp, gameTab,
  homeOf, isChat, isGameProj, isHelper, isHome, isPage, machineOf, pane, plainProj, prName, projKey,
  projectChats, samePath, stageName, stagesDone, startStep,
} from "./state";
import { paintBoard, stepsToStore, swarmFocus, swarmPrime } from "./board";
import { host } from "../host";
import { isAgentChatId, isDirectorChatId } from "../agents/servers";
import { nameKey } from "../sidebar/model";
import { setProjectScope } from "../sidebar/scope";

export const chatPoke = () => fridaeApp().chat.poke();
export const paintComposer = () => chatPoke();
export const paintHead = () => chatPoke();
export const paintSwitch = () => chatPoke();
export const paintRunBar = () => chatPoke();
export const closePops = () => fridaeApp().chat.closePops();
export const closeConv = () => fridaeApp().chat.closeConv();

const NO_PROJECTS: any[] = [];
export const projList = () => app.projects.projects || NO_PROJECTS;

let statusJson = "", aisKey = "";
export function statusToStore(asked?: boolean) {
  const s = fridaeApp().store.get(), j = JSON.stringify(app.status), k = app.AIS.map((a) => a[0]).join(" ");
  const wasFirstRun = !!(s.status && s.status.first_run);
  const patch: Record<string, any> = { polls: s.polls + (asked ? 1 : 0) };
  if (j !== statusJson) { statusJson = j; patch.status = Object.assign({}, app.status); }
  if (k !== aisKey) { aisKey = k; patch.ais = app.AIS.slice(); }
  fridaeApp().store.set(patch);
  /* On cold start sign-in detection can take a moment before first_run flips true; switch from NewProject to the Welcome card. */
  if (!wasFirstRun && app.status && app.status.first_run && app.booted && app.view === "newproj" && projList().length === 0) {
    showProject("", "chat");
  }
}

export function savedToStore() {
  fridaeApp().store.set({ saved: app.saved });
}

let sideKept = new Map<string, [string, any]>();
export function sideToStore() {
  const was = fridaeApp().store.get(), chats: any[] = [], keep = new Map<string, [string, any]>();
  for (const p of app.agents.values()) {
    const c = {
      id: p.id, name: p.name || "", project: projKey(p), own: !!p.project, want: !!app.wantProj[p.id],
      parent: p.parent || "", helper: isHelper(p),
      started: !!p.started, busy: !!p.busy, now: p.now || "", last: p.last || "", ai: p.ai || "",
      runsOn: p.runsOn || "", expert: p.expert || "", replay: !!p.replay, persistent: !!p.persistent, agentOwner: p.agentOwner || "",
      asking: !!p.asking,   /* an AI's question waits for the user there (ask_user): the sidebar's dot */
      when: app.xpWhen.get(p.id) || 0,
      xps: Object.values(p.xps || {}).map((x: any) => ({ id: x.id, name: x.name, expert: x.expert, runsOn: x.runsOn, at: x.at })),
    };
    const text = JSON.stringify(c), had = sideKept.get(p.id), use = had && had[0] === text ? had[1] : c;
    keep.set(p.id, [text, use]);
    chats.push(use);
  }
  sideKept = keep;
  const same = was.chats.length === chats.length && chats.every((c: any, i: number) => c === was.chats[i]);
  const nav =
    was.nav.view === app.view && was.nav.proj === app.curProj && was.nav.chat === app.current && was.nav.home === app.homeProj
      ? was.nav
      : { view: app.view, proj: app.curProj, chat: app.current, home: app.homeProj };
  fridaeApp().store.set({ nav, chats: same ? was.chats : chats, projects: projList(), projReply: app.projects });
  paintHead();
}

let sideSoon = false;
export function paintSideSoon() {
  if ((app.bootMark === Infinity && !(new URLSearchParams(location.search).has("once"))) || sideSoon) return;
  sideSoon = true;
  requestAnimationFrame(() => { sideSoon = false; sideToStore(); });
}

export function savePlace() {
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

export function paintView() {
  if (gameTab(app.view) && app.curProj !== null && !isGameProj(app.curProj)) { setView("chat"); return; }
  for (const v of ["promos", "newproj", "all"]) document.body.classList.toggle(v, app.view === v);
  chatPoke();
}

export function select(id: string) {
  const p = app.agents.get(id);
  if (!p) return;
  if (app.current !== id) fridaeApp().chat.closeBtw();
  app.openSeq++;
  if (app.pendingSelect && app.pendingSelect.id !== id) app.pendingSelect = null;
  app.current = id;
  app.draftOn = false;
  const key = p.project || isHelper(p) ? projKey(p) : (app.wantProj[id] !== undefined ? app.wantProj[id] : homeOf(id));
  if (app.curProj !== key) app.curProj = key;
  if (!isHelper(p)) app.lastChat[key] = id;
  if (isPage(app.view)) app.view = "chat";
  savePlace();
  paintView();
  sideToStore();
  paintProject();
  swarmFocus(p);
  fridaeApp().chat.front(app.view === "chat");
}

export function showDraft(key: string) {
  fridaeApp().chat.closeBtw();
  app.openSeq++;
  app.current = null;
  app.draftOn = true;
  const pr = (app.projects.projects || []).find((x: any) => x.path === key);
  fridaeApp().chat.draft(key, pr);
  paintNeeds();
  sideToStore();
  paintBoard();
}

export function showProject(key: string, tab?: string) {
  app.curProj = key;
  let nextView = tab || app.lastTab[key] || "chat";
  if (!VIEWS.includes(nextView)) nextView = "chat";
  app.view = nextView;
  savePlace();
  const p = app.current ? app.agents.get(app.current) : null;
  if (app.view === "chat" || !p || projKey(p) !== key || isHelper(p)) {
    const r = app.rvAll[key], lead = r && r.run && r.run.lead;
    const mine = projectChats(key);
    const want = mine.find((x) => x.id === app.lastChat[key]) || mine.find((x) => x.id === lead) || mine.filter((x) => x.started).pop() || mine[mine.length - 1];
    if (want) { const keepView = app.view; select(want.id); app.view = keepView; }
    else showDraft(key);
  }
  setView(nextView);
}

export function showNewProject() { app.curProj = null; setView("newproj"); }
export function showAll() { closeSetup(); closeUsage(); closeRoutines(); app.curProj = null; setView("all"); }

export function setView(v: string) {
  if (window.goScreen) window.goScreen(() => setViewNow(v));
  else setViewNow(v);
}

function setViewNow(v: string) {
  if (!VIEWS.includes(v)) v = "chat";
  if (app.curProj === null && !isPage(v)) {
    showProject(app.homeProj !== null ? app.homeProj : ((app.projects.projects || [])[0] || { path: "" }).path, v);
    return;
  }
  if (gameTab(v) && !isGameProj(app.curProj)) v = "chat";
  app.view = v;
  savePlace();
  paintView();
  sideToStore();
  paintBoard();
  if (v !== "chat") { fridaeApp().chat.closeBtw(); closeSetup(); closeUsage(); closeRoutines(); closeProject(); }
  if (v === "promos") fridaeApp().promos.open();
  else if (v === "newproj") fridaeApp().newProject.open();
  else if (v === "all") openAll();
  else fridaeApp().chat.focus();
}

export async function ensureChat(key: string, fresh?: boolean, account?: string) {
  if (app.ensuring) return null;
  app.ensuring = true;
  try {
    const m = machineOf(key), there = isHome(key) ? "" : key;
    const wantAi = app.draftAi || defaultAi();
    app.draftAi = null;
    const p = fresh
      ? null
      : [...app.agents.values()].find(
          (x) =>
            isChat(x) &&
            !x.started &&
            !x.busy &&
            !x.project &&
            !x.seed &&
            !x.persistent &&
            !x.agentOwner &&
            !isDirectorChatId(x.id) &&
            !isAgentChatId(x.id) &&
            machineOf(x.id) === m
        );
    let id = p && p.id;
    let createdProject: any = null;
    if (!id) {
      const r = await api(m ? fridaeApp().remote.at(m, "/api/new") : "/api/new", {
        ai: wantAi,
        project: there || undefined,
        account: account || undefined,
      });
      if (!r.ok) { note("All eight agents are busy. Close a chat you are done with, then try again."); return; }
      id = r.agent;
      createdProject = r.project || null;
      if (there) app.wantProj[id] = key;
      const q = pane(id);
      q.ai = wantAi;
      if (createdProject) {
        q.project = createdProject;
        if (q.start) { q.start.step = startStep(createdProject); q.start.paint(); }
      }
      if (app.draftSeed[key]) { q.seed = app.draftSeed[key]; delete app.draftSeed[key]; }
    } else {
      if (there) app.wantProj[id] = key;
      if (app.draftSeed[key]) { pane(id).seed = app.draftSeed[key]; delete app.draftSeed[key]; }
      const ops: Promise<any>[] = [];
      if (chatAi(pane(id)) !== wantAi) {
        ops.push(api("/api/ai", { agent: id, choice: wantAi }).then(() => { pane(id).ai = wantAi; }));
      }
      if (there) {
        ops.push(api("/api/project", { agent: id, action: "use", path: key }).then((r) => {
          if (r && r.ok && r.project) {
            const q = pane(id);
            q.project = r.project;
            if (q.start) { q.start.step = startStep(r.project); q.start.paint(); }
          }
        }));
      }
      if (account) {
        ops.push(api("/api/chat-account", { agent: id, account }).catch(() => {}));
      }
      if (ops.length) await Promise.all(ops);
    }
    if (app.curProj === key) select(id);
    return id;
  } finally {
    app.ensuring = false;
  }
}

export const loadUsage = () => fridaeApp().usage.soon();
export const openUsage = () => fridaeApp().windows.openUsage();
export const closeUsage = () => { if (fridaeApp()) fridaeApp().windows.closeUsage(); };
export const openRoutines = () => fridaeApp().windows.openRoutines();
export const closeRoutines = () => { if (fridaeApp()) fridaeApp().windows.closeRoutines(); };
export const openSetup = (section?: string) => fridaeApp().windows.openSetup(section);
export const closeSetup = () => { if (fridaeApp()) fridaeApp().windows.closeSetup(); };
export const openProject = () => { if (!isPage(app.view)) { closeUsage(); closeRoutines(); fridaeApp().project.open(); } };
export const closeProject = () => { if (fridaeApp()) fridaeApp().project.close(); };
export const paintProject = () => { if (!app.curProj) closeProject(); paintView(); paintSwitch(); };

let histTimer: any = null;
async function readSaved() {
  const r = await api("/api/history");
  return fridaeApp() ? fridaeApp().remote.withHistory(r) : r;
}

export function loadHistory() {
  clearTimeout(histTimer);
  histTimer = setTimeout(async () => {
    try { app.saved = await readSaved(); } catch { return; }
    sideToStore();
    chatPoke();
    savedToStore();
  }, 120);
}

export async function reloadSaved() {
  clearTimeout(histTimer);
  try { app.saved = await readSaved(); } catch {}
  savedToStore();
}

async function readProjects() {
  const r = await api("/api/projects");
  return fridaeApp() ? fridaeApp().remote.withProjects(r) : r;
}

let projSeq = 0;
export async function loadProjects() {
  const mine = ++projSeq;
  try { const r = await readProjects(); if (mine !== projSeq) return; app.projects = r; } catch {}
  for (const p of app.agents.values()) if (p.start && p.start.step === "folder") p.start.paint();
  sideToStore();
  paintView();
}

export async function projectRenamed(path: string, name: string) {
  for (const p of app.agents.values()) if (p.project && samePath(p.project.path, path)) p.project.name = name;
  await loadProjects();
  reviewToStore();
}

export async function projectDeleted(path: string) {
  try { app.projects = await readProjects(); } catch {}
  delete app.rvAll[path];
  if (app.curProj === path || app.homeProj === path) {
    const rest = projList();
    if (rest.length > 0) {
      setProjectScope(nameKey(rest[0]));
      showProject(rest[0].path, "chat");
    } else {
      setProjectScope("");
      app.homeProj = null;
      showNewProject();
    }
  } else {
    sideToStore();
    paintView();
  }
  reviewToStore();
}

export function needRows(): [boolean, string, string][] {
  const have = (app.status.ai || {}).installed || {};
  const rows: [boolean, string, string][] = app.AIS.map(([id, name, via, how]) => [
    !!have[id],
    name + " · " + via,
    have[id] ? (app.status.ai && app.status.ai.default === id ? "Ready. New chats start on it." : "Ready.") : "Not found. " + how,
  ]);
  rows.push([
    !!app.status.studio,
    "Roblox Studio",
    app.status.studio ? "Its MCP server is on, so agents in Roblox projects can work in your place." : "For Roblox projects. In Studio, open Assistant settings and turn on the MCP server.",
  ]);
  return rows;
}

let offSaid: string | null = null;
export function paintNeeds() {
  const have = (app.status.ai || {}).installed || {};
  if (app.status.studio === undefined) return;
  const ai = chatAi(app.current ? app.agents.get(app.current) : null);
  const rbx = isGameProj(app.curProj);
  const off = [have[ai] ? "" : aiName(ai), app.status.studio || !rbx ? "" : "Roblox Studio", app.status.blender || !rbx ? "" : "Blender"].filter(Boolean);
  if (off.join("|") !== offSaid) {
    offSaid = off.join("|");
    fridaeApp().store.set({ notConnected: off });
  }
  chatPoke();
}

export function helloNeeds() {
  if (app.status.studio === undefined) return [];
  const ai = chatAi(app.current ? app.agents.get(app.current) : null), rbx = isGameProj(app.curProj);
  return needRows().filter((r, i) => !r[0] && (app.AIS[i] ? app.AIS[i][0] === ai : rbx && r[1] === "Roblox Studio"));
}

const sayTip = el("div", "saytip");
sayTip.setAttribute("role", "status");
let sayTimer: any = 0;

export function say(text: string, more?: HTMLElement) {
  const host = (app.view === "chat" && composerEl()) || document.querySelector(".stage");
  if (!host) return;
  if (sayTip.parentNode !== host) host.appendChild(sayTip);
  sayTip.classList.toggle("free", !host.classList.contains("composer"));
  sayTip.textContent = text;
  if (more) sayTip.appendChild(more);
  sayTip.classList.add("on");
  clearTimeout(sayTimer);
  sayTimer = setTimeout(() => sayTip.classList.remove("on"), more ? 8000 : 6000);
}

export const note = (text: string) => say(text);

export function openChatById(id: string) {
  if (app.agents.has(id)) { select(id); setView("chat"); return; }
  openSaved(id, "chat");
}

export async function openSaved(id: string, tab?: string) {
  const mine = ++app.openSeq;
  let r: any;
  try { r = await api("/api/open-chat", { id }); } catch { r = { ok: false }; }
  if (!r.ok) { note("That chat could not be opened."); return; }
  if (r.snapshot) host.hydrateSnapshot(r.agent, r.snapshot);
  loadHistory();
  if (mine !== app.openSeq) return;
  if (app.agents.has(r.agent)) { select(r.agent); if (tab) setView(tab); }
  else app.pendingSelect = { id: r.agent, tab };
}

export function reviewToStore() {
  const now = { projects: projList(), review: Object.assign({}, app.rvAll), reviewDone: Object.fromEntries(app.rvDone) };
  fridaeApp().store.set(now);
  fridaeApp().chat.waiting();
}

let rvLoadT: any = 0;
const rvJson: Record<string, string> = {};
let rvProjKey = "";

export async function loadReview(only?: string) {
  const started = Date.now(), list = (app.projects.projects || []).filter((x: any) => !only || x.path === only);
  let moved = false;
  await Promise.all(list.map(async (x: any) => {
    try {
      const r = await api("/api/review?path=" + encodeURIComponent(x.path));
      if (r && r.ok) {
        const j = JSON.stringify(r);
        if (rvJson[x.path] !== j) { rvJson[x.path] = j; app.rvAll[x.path] = r; moved = true; }
      } else if (x.path in app.rvAll) {
        delete app.rvAll[x.path];
        delete rvJson[x.path];
        moved = true;
      }
    } catch {}
  }));
  if (!only) {
    for (const k of Object.keys(app.rvAll)) {
      if (!(app.projects.projects || []).some((x: any) => x.path === k)) {
        delete app.rvAll[k];
        delete rvJson[k];
        moved = true;
      }
    }
  }
  for (const d of app.rvDone.values()) if (d.at < started - 1500 && !d.gone) { d.gone = true; moved = true; }
  const pk = JSON.stringify(app.projects.projects || []);
  if (pk !== rvProjKey) { rvProjKey = pk; moved = true; }
  if (!moved) return;
  reviewToStore();
  paintRunBar();
  if (app.view === "chat") { paintSwitch(); paintComposer(); }
}

export function reloadReview() {
  clearTimeout(rvLoadT);
  rvLoadT = setTimeout(() => loadReview(), 300);
}

export function rvAnswered(id: string, said: string) {
  app.rvDone.set(id, { at: Date.now(), said });
  reviewToStore();
  setTimeout(() => loadReview(), 2500);
}

export function runState(r: any, run: any): [string, string, string, string?] {
  if (stagesDone(run)) return ["Finished", "Every stage is done.", ""];
  if (run.paused && String(run.note || "").startsWith("limit:")) return ["Paused", ("The AI's usage limit was reached. " + run.note.slice(6).trim()).trim() + " Press Resume once it is back.", "resume"];
  if (run.paused && run.note === "failed") return ["Paused", "Three turns in a row failed. Check the Lead's chat, then press Resume.", "resume"];
  if (run.paused) return ["Paused", "Experts already at work finish; nothing new is handed out.", "resume"];
  if (!r.lead_live) return ["Paused", "The Lead's chat is closed. Resume starts a new one.", "resume", "Resume starts a new Lead chat that reads the run and carries on where it stopped."];
  if (!r.lead_active) return ["Paused", "The Lead stopped. Resume picks it up where it left off.", "resume", "The Lead is not working on the run right now (the app was restarted, or the run stopped). Resume picks it up where it stopped."];
  if (run.note === "slots") {
    return r.waiting
      ? ["Waiting for a free slot", "Every agent slot is in use. Closing a chat frees one.", "resume", "Every agent slot is in use: the run's own experts count too. The Lead is woken as soon as one is free; closing a chat you are done with frees one. Resume tries again now."]
      : ["Waiting for a free slot", "Every agent slot is in use. The Lead waits for its experts.", "pause", "Every agent slot is in use: the run's own experts count too. The Lead waits for its experts, then tries again."];
  }
  if (r.waiting) return ["Waiting for you", "Answer at the end of this chat and it goes on.", "pause"];
  return ["Working", run.stage ? "On the " + stageName(run.stage).toLowerCase() + " stage." : "Getting started.", "pause"];
}

let apTimer: any = 0;
export function openAll() {
  loadHistory();
  stepsToStore();
  swarmPrime();
  loadReview();
  skCount();
  clearInterval(apTimer);
  apTimer = setInterval(() => {
    if (document.hidden) return;
    if (app.view === "all") { loadReview(); skCount(); }
    else clearInterval(apTimer);
  }, 5000);
}

export const openWaiting = (path: string, id?: string) => fridaeApp().chat.goWaiting(path, id);
export const skCount = () => fridaeApp().skills.count();

export async function allowCommands(names: string[], allow: boolean) {
  const r = await api("/api/commands", { names, allow });
  if (r && r.commands) app.status.commands = r.commands;
  statusToStore();
  return r && r.ok;
}

export function paintSettingsNote() {
  const n = app.status.settings_put_back;
  let card = docEl("settings-note");
  if (!n || !(n.changes || []).length) { if (card) card.remove(); return; }
  if (card) return;
  card = el("div", "ask settings-note enter", "<h4></h4><p></p><ul></ul><div class=\"act\"><button class=\"pill main\">Keep these</button><button class=\"pill\">Use the file's settings instead</button></div>");
  card.id = "settings-note";
  card.setAttribute("role", "alert");
  card.querySelector("h4").textContent = "Fridae put some settings back";
  card.querySelector("p").textContent = n.unreadable
    ? "The settings file could not be read (it is kept beside the new one as config.json.bad-<time>), so Fridae used the copy it keeps of these settings:"
    : "These settings were changed in the settings file while Fridae was not running, not through Fridae itself, so it used the copy it keeps of them instead:";
  n.changes.forEach((c: string) => { const li = el("li"); li.textContent = c; card.querySelector("ul").appendChild(li); });
  const [keep, file] = card.querySelectorAll("button");
  const close = async (take: boolean) => {
    const r = await api("/api/settings-start", { take_file: take });
    card.remove();
    app.status.settings_put_back = null;
    if (take && r && r.ok) { say("Fridae now uses the settings file's settings."); refresh(); }
  };
  keep.onclick = () => close(false);
  file.onclick = () => close(true);
  file.title = "Only if you changed the file yourself (by hand, or by restoring a backup). Settings changed in Fridae since it started are kept.";
  if (n.unreadable) file.remove();
  document.body.appendChild(card);
}

let refreshing: Promise<void> | null = null;
let refreshAgain = false;
let statusRaw = "";

export function refresh() {
  if (refreshing) { refreshAgain = true; return refreshing; }
  refreshing = (async () => {
    try { do { refreshAgain = false; await refreshOnce(); } while (refreshAgain); }
    finally { refreshing = null; }
  })();
  return refreshing;
}

async function refreshOnce() {
  try {
    const raw = await api("/api/status");
    const j = JSON.stringify(raw);
    const same = j === statusRaw;
    statusRaw = j;
    app.status = raw;
    const offered = (app.status.ai || {}).offered;
    if (Array.isArray(offered)) app.AIS = ALL_AIS.filter((a) => offered.includes(a[0]));
    statusToStore(true);
    if (same) return;
    sideToStore();
    paintSettingsNote();
    paintNeeds();
    fridaeApp().chat.refreshed();
  } catch {}
}
