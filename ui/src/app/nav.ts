import { loadAllManagers, managerOf } from "../manager/model";
import { askBots } from "../settings/bots";
import { shortsEnabled } from "../promos/model";
import {
  ALL_AIS, ONCE, VIEWS, aiName, api, app, chatAi, composerEl, defaultAi, docEl, el, fridaeApp,
  homeOf, isChat, isGameProj, isHelper, isHome, isPage, machineOf, pane, projKey, projectChats,
  samePath, stageName, stagesDone, startStep,
} from "./state";
import { paintBoard, stepsToStore, swarmFocus, swarmPrime } from "./board";
import { host } from "../host";
import { nameKey } from "../sidebar/model";
import { setProjectScope } from "../sidebar/scope";
import { boxStatus as remoteBoxStatus, clearDraftTarget, draftTargetFor, prepareDraftProject, readStatus } from "../remote/remote";
import { bare } from "../remote/route";
import { pd } from "../project/strip";
import {acceptPlugins,installs} from "../settings/catalog";
import { doingOf } from "../chat/doing";
import { startTreeDraft, wantsTree, workspaceFor } from "../chat/treePref";
import { quiet } from "../util";
import { remember } from "../saved";

export const chatPoke = () => fridaeApp().chat.poke();
export const closePops = () => fridaeApp().chat.closePops();
const NO_PROJECTS: any[] = [];
const canShowShorts = () => installs.get().shorts==="on" && shortsEnabled(app.status, projList().find(p => p.path === app.curProj));
export const projList = () => app.projects.projects || NO_PROJECTS;

let statusJson = "", aisKey = "";
export function statusToStore(asked?: boolean) {
  const s = fridaeApp().store.get(), j = JSON.stringify(app.status), k = app.AIS.map((a) => a[0]).join(" ");
  const wasFirstRun = !!s.status?.first_run, patch: Record<string, any> = { polls: s.polls + (asked ? 1 : 0) };
  if (j !== statusJson) { acceptPlugins(app.status.official_plugins); statusJson = j; patch.status = { ...app.status }; }
  if (k !== aisKey) { aisKey = k; patch.ais = app.AIS.slice(); }
  fridaeApp().store.set(patch);
  if (!wasFirstRun && app.status?.first_run && app.booted && app.view === "newproj" && !projList().length) showProject("", "chat");
}
export const savedToStore = () => fridaeApp().store.set({ saved: app.saved });

let sideKept = new Map<string, any>();
function chatEq(a: any, b: any): boolean {
  if (a.id !== b.id || a.name !== b.name || a.project !== b.project || a.own !== b.own || a.want !== b.want
      || a.parent !== b.parent || a.helper !== b.helper || a.started !== b.started || a.busy !== b.busy
      || a.now !== b.now || a.last !== b.last || a.ai !== b.ai || a.runsOn !== b.runsOn || a.expert !== b.expert
      || a.replay !== b.replay || a.persistent !== b.persistent || a.agentOwner !== b.agentOwner
      || a.asking !== b.asking || a.when !== b.when || a.branch !== b.branch || a.since !== b.since || a.doing !== b.doing) return false;
  const ax = a.xps, bx = b.xps;
  if (ax.length !== bx.length) return false;
  for (let i = 0; i < ax.length; i++) {
    const p = ax[i], q = bx[i];
    if (p.id !== q.id || p.name !== q.name || p.expert !== q.expert || p.runsOn !== q.runsOn || p.at !== q.at) return false;
  }
  return true;
}
export function sideToStore() {
  const was = fridaeApp().store.get(), chats: any[] = [], keep = new Map<string, any>();
  for (const p of app.agents.values()) {
    const rawXps = p.xps ? Object.values(p.xps) : [];
    const xps = rawXps.length ? rawXps.map((x: any) => ({ id: x.id, name: x.name, expert: x.expert, runsOn: x.runsOn, at: x.at })) : NO_PROJECTS;
    const c = {
      id: p.id, name: p.name || "", project: projKey(p), own: !!p.project, want: !!app.wantProj[p.id],
      parent: p.parent || "", helper: isHelper(p), started: !!p.started, busy: !!p.busy, now: p.now || "",
      last: p.last || "", ai: p.ai || "", runsOn: p.runsOn || "", expert: p.expert || "", replay: !!p.replay,
      persistent: !!p.persistent, agentOwner: p.agentOwner || "", asking: !!p.asking, when: app.xpWhen.get(p.id) || 0, branch: p.tree?.tree?.branch || "",
      since: p.busy ? p.since || 0 : 0, doing: p.busy ? doingOf(p).now : "", xps,
    };
    const had = sideKept.get(p.id), use = had && chatEq(had, c) ? had : c;
    keep.set(p.id, use); chats.push(use);
  }
  sideKept = keep;
  const same = was.chats.length === chats.length && chats.every((c: any, i: number) => c === was.chats[i]);
  const nav = was.nav.view === app.view && was.nav.proj === app.curProj && was.nav.chat === app.current && was.nav.home === app.homeProj
    ? was.nav : { view: app.view, proj: app.curProj, chat: app.current, home: app.homeProj };
  fridaeApp().store.set({ nav, chats: same ? was.chats : chats, projects: projList(), projReply: app.projects });
  chatPoke();
}

let sideSoon = false;
export function paintSideSoon() {
  if ((app.bootMark === Infinity && !ONCE) || sideSoon) return;
  sideSoon = true;
  requestAnimationFrame(() => { sideSoon = false; sideToStore(); });
}

export function savePlace() {
  if (app.curProj !== null) {
    app.homeProj = app.curProj;
    if (!isPage(app.view)) app.lastTab[app.curProj] = app.view;
  }
  remember("place", { proj: app.homeProj === null ? "" : app.homeProj, view: app.view === "all" ? "all" : isPage(app.view) ? "chat" : app.view });
}

export function paintView() {
  if (app.view === "promos" && app.curProj !== null && !canShowShorts()) { setView("chat"); return; }
  for (const v of ["promos", "newproj", "all"]) document.body.classList.toggle(v, app.view === v);
  chatPoke();
}

export function select(id: string) {
  const p = app.agents.get(id);
  if (!p) return;
  clearDraftTarget();
  if (app.current !== id) fridaeApp().chat.closeBtw();
  app.openSeq++;
  if (app.pendingSelect && app.pendingSelect.id !== id) app.pendingSelect = null;
  app.current = id; app.draftOn = false;
  const key = p.project || isHelper(p) ? projKey(p) : (app.wantProj[id] ?? homeOf(id));
  if (app.curProj !== key) app.curProj = key;
  if (!isHelper(p)) app.lastChat[key] = id;
  if (isPage(app.view)) app.view = "chat";
  savePlace(); paintView(); sideToStore(); paintProject(); swarmFocus(p);
  fridaeApp().chat.front(app.view === "chat");
}

export function showDraft(key: string) {
  clearDraftTarget();
  startTreeDraft();
  fridaeApp().chat.closeBtw();
  app.openSeq++; app.current = null; app.draftOn = true;
  fridaeApp().chat.draft(key, projList().find((x: any) => x.path === key));
  paintNeeds(); sideToStore(); paintBoard();
}

export function showProject(key: string, tab?: string) {
  if (app.curProj !== key) clearDraftTarget();
  app.curProj = key;
  let nextView = tab || app.lastTab[key] || "chat";
  if (!VIEWS.includes(nextView)) nextView = "chat";
  app.view = nextView;
  savePlace();
  const p = app.current ? app.agents.get(app.current) : null;
  if (app.view === "chat" || !p || projKey(p) !== key || isHelper(p)) {
    const lead = app.rvAll[key]?.run?.lead, mine = projectChats(key);
    const want = mine.find((x) => x.id === app.lastChat[key]) || mine.find((x) => x.id === lead) || mine.find((x) => x.id === managerOf(key)?.chat) || mine.filter((x) => x.started).pop() || mine[mine.length - 1];
    if (want) { const keepView = app.view; select(want.id); app.view = keepView; }
    else showDraft(key);
  }
  setView(nextView);
}

export const showNewProject = () => { clearDraftTarget(); app.curProj = null; setView("newproj"); };
export const showAll = () => { clearDraftTarget(); closeWindows(); app.curProj = null; setView("all"); };
export const setView = (v: string) => (window.goScreen ? window.goScreen(() => setViewNow(v)) : setViewNow(v));

function setViewNow(v: string) {
  if (!VIEWS.includes(v)) v = "chat";
  if (app.curProj === null && !isPage(v)) { showProject(app.homeProj ?? projList()[0]?.path ?? "", v); return; }
  if (v === "promos" && !canShowShorts()) v = "chat";
  app.view = v;
  savePlace(); paintView(); sideToStore(); paintBoard();
  const f = fridaeApp();
  if (v !== "chat") { f.chat.closeBtw(); closeWindows(true); }
  if (v === "promos") f.promos.open();
  else if (v === "newproj") f.newProject.open();
  else if (v === "all") openAll();
  else f.chat.focus();
}

function applyProject(q: any, project: any) {
  if (!project) return;
  q.project = project;
  if (q.start) { q.start.step = startStep(project); q.start.paint(); }
}

export async function ensureChat(key: string, fresh?: boolean, account?: string) {
  if (app.ensuring) return null;
  app.ensuring = true;
  // what is typed for this new chat goes to it, also when the user has opened another by the time it is there
  const typedFor = app.draftOn && app.curProj === key ? fridaeApp().chat.draftKey() : "";
  try {
    const dt = draftTargetFor(key);
    // Snapshot the choice before a project transfer can change the draft's path.
    const wantTree = wantsTree(key), workspace = workspaceFor(key);
    const preM = dt ? dt.to : machineOf(key);
    if (preM && !remoteBoxStatus()) await readStatus(preM);
    const wantAi = app.draftAi || defaultAi();
    let targetKey = key;
    if (dt) {
      const prep = await prepareDraftProject(key, wantAi);
      if (!prep.ok) return null;
      targetKey = prep.key;
      if (app.draftOn && app.curProj === key) app.curProj = targetKey;
    }
    const m = machineOf(targetKey), there = isHome(targetKey) ? "" : targetKey;
    app.draftAi = null;
    const reuse = fresh ? null : [...app.agents.values()].find((x) => isChat(x) && !x.started && !x.busy && !x.project && !x.seed && machineOf(x.id) === m && !fridaeApp().chat.hasDraft(x.id));
    // The receiving host validates Git and the first commit before accepting a worktree.
    let tree = !!there && wantTree, selected=workspace;
    if(tree) {
      const cap=await quiet("/api/chat-tree",{project:there});
      if(!cap?.ok) {sayTop(cap?.error || "Could not check the project workspace. Try again.");return null;}
      if(workspace==="jj" && cap.jjError===undefined) {sayTop("Update the computer running this project to use jj.");return null;}
      const why=workspace==="git" ? cap.gitError : workspace==="jj" ? cap.jjError : cap.why;
      if(!workspace && !cap.can && (cap.localOnly ?? true)) tree=false;
      else if(why || (!workspace && !cap.can)) {sayTop(why || "Choose an available workspace.");return null;}
      else selected=workspace || cap.method;
    }
    let id = reuse?.id, createdProject: any = null, createdAccount: any = null;
    if (!id) {
      const r = await api(m ? fridaeApp().remote.at(m, "/api/new") : "/api/new", { ai: wantAi, project: there ? bare(there) : undefined, account: account || undefined, tree: tree || undefined, method:tree ? selected : undefined });
      if (!r?.ok || !r.agent) { sayTop((r && r.error) || "Could not start a new chat. Try again."); return null; }
      if (tree && !r.tree?.ok) {sayTop(r.tree?.error || "Could not create the requested workspace.");return null;}
      id = r.agent; createdProject = r.project || null; createdAccount = r.account || null;
    }
    if (there) app.wantProj[id] = targetKey;
    const q = pane(id);
    if (app.draftSeed[key]) { q.seed = app.draftSeed[key]; delete app.draftSeed[key]; }
    let projErr = "";
    if (!reuse) {
      q.ai = wantAi;
      if (createdProject) applyProject(q, createdProject);
      else if (there) {
        const pr = await quiet("/api/project", { agent: id, action: "use", path: targetKey });
        if (pr?.ok && pr.project) applyProject(q, pr.project);
        else projErr = (pr && pr.error) || "Could not open that project.";
      }

    } else {
      const ops: Promise<any>[] = [];
      if (chatAi(q) !== wantAi) {
        const changed = await quiet("/api/ai", { agent:id, choice:wantAi });
        if (!changed?.ok) { sayTop(changed?.error || "Could not switch AI."); return null; }
        q.ai = wantAi;
      }
      if (there) ops.push(api("/api/project", { agent: id, action: "use", path: targetKey }).then((r) => {
        if (r?.ok && r.project) applyProject(q, r.project);
        else projErr = (r && r.error) || "Could not open that project.";
      }, () => { projErr = "Could not open that project."; }));

      if (ops.length) await Promise.all(ops);
      if (tree && !projErr) {
        const result=await quiet("/api/chat-tree",{agent:id,action:"want",method:selected});
        if(!result?.ok) projErr=result?.error || "Could not select the requested workspace.";
      }
    }
    if (projErr) { sayTop(projErr); return null; }
    if (account !== undefined && (reuse || !createdAccount)) {
      const picked = await quiet("/api/chat-account", {agent:id, account});
      if (!picked?.ok) { sayTop(picked?.error || "Could not select that account."); return null; }
      q.accountPick = picked.account;
    }
    if (app.curProj === targetKey) select(id);
    if (typedFor) fridaeApp().chat.moveDraft(typedFor, id);
    return id;
  } finally { app.ensuring = false; }
}

export const loadUsage = () => fridaeApp().usage.soon();
export const openSetup = (section?: string) => fridaeApp().windows.openSetup(section);
export const closeProject = () => fridaeApp()?.project.close();
export function closeWindows(withProject?: boolean) {
  const f = fridaeApp();
  if (!f) return;
  f.windows.closeSetup(); f.windows.closeUsage();
  if (withProject) f.project.close();
}
export function openProject() {
  if (isPage(app.view)) return;
  const f = fridaeApp();
  f?.windows.closeUsage(); f.project.open();
}
export const paintProject = () => { if (!app.curProj) closeProject(); paintView(); chatPoke(); };

let histTimer: any = null, projSeq = 0;
const readSaved = async () => { const r = await api("/api/history"); return fridaeApp() ? fridaeApp().remote.withHistory(r) : r; };
const readProjects = async () => { const r = await api("/api/projects"); return fridaeApp() ? fridaeApp().remote.withProjects(r) : r; };

export function loadHistory() {
  clearTimeout(histTimer);
  histTimer = setTimeout(async () => {
    try { app.saved = await readSaved(); } catch { return; }
    sideToStore(); chatPoke(); savedToStore();
  }, 120);
}
export async function reloadSaved() {
  clearTimeout(histTimer);
  try { app.saved = await readSaved(); } catch {}
  savedToStore();
}
export async function loadProjects() {
  const mine = ++projSeq;
  try { const r = await readProjects(); if (mine !== projSeq) return; app.projects = r; } catch {}
  for (const p of app.agents.values()) if (p.start?.step === "folder") p.start.paint();
  sideToStore(); paintView(); loadAllManagers(); void askBots();
}
export async function projectRenamed(path: string, name: string) {
  for (const p of app.agents.values()) if (p.project && samePath(p.project.path, path)) p.project.name = name;
  await loadProjects(); reviewToStore();
}
export async function projectDeleted(paths: string[]) {
  /* a list that was asked for before this must not bring them back (`projSeq`), nor one a computer is slow to send */
  const mine = ++projSeq, gone = (p: string | null | undefined) => !!p && paths.some((x) => samePath(x, p));
  fridaeApp().remote.projectsGone(paths);
  app.projects = { ...app.projects, projects: projList().filter((x: any) => !gone(x.path)) };
  try { const r = await readProjects(); if (mine === projSeq) app.projects = r; } catch {}
  for (const p of paths) delete app.rvAll[p];
  if (gone(pd.get().path)) closeProject();
  void reloadSaved();
  if (gone(app.curProj) || gone(app.homeProj)) {
    const rest = projList();
    if (rest.length > 0) { setProjectScope(nameKey(rest[0])); showProject(rest[0].path, "chat"); }
    else { setProjectScope(""); app.homeProj = null; showNewProject(); }
  } else { sideToStore(); paintView(); }
  reviewToStore();
}

function needRows(): [boolean, string, string][] {
  const have = app.status.ai?.installed || {};
  return [
    ...app.AIS.map(([id, name, via, how]): [boolean, string, string] => [
      !!have[id], `${name} · ${via}`, have[id] ? (app.status.ai?.default === id ? "Ready. New chats start on it." : "Ready.") : "Not found. " + how,
    ]),
    [!!app.status.studio, "Roblox Studio", app.status.studio ? "Its MCP server is on, so agents in Roblox projects can work in your place." : "For Roblox projects. In Studio, open Assistant settings and turn on the MCP server."],
  ];
}

let offSaid: string | null = null;
export function paintNeeds() {
  if (app.status.studio === undefined) return;
  const have = app.status.ai?.installed || {}, ai = chatAi(app.current ? app.agents.get(app.current) : null), rbx = isGameProj(app.curProj);
  const off = [have[ai] ? "" : aiName(ai), app.status.studio || !rbx ? "" : "Roblox Studio", app.status.blender || !rbx ? "" : "Blender"].filter(Boolean);
  const key = off.join("|");
  if (key !== offSaid) { offSaid = key; fridaeApp().store.set({ notConnected: off }); }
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
  const hostEl = (app.view === "chat" && composerEl()) || document.querySelector(".stage");
  if (!hostEl) return;
  /* (the message box is in the page on every view, hidden: only in a chat can it say something) */
  const feedback = app.view === "chat" && hostEl.querySelector("[data-composer-feedback]");
  if (feedback) {
    clearTimeout(sayTimer);
    sayTip.classList.remove("on");
    feedback.dispatchEvent(new CustomEvent("feedback", { detail: { text, more } }));
    return;
  }
  if (sayTip.parentNode !== hostEl) hostEl.appendChild(sayTip);
  sayTip.classList.toggle("free", !hostEl.classList.contains("composer"));
  sayTip.textContent = text;
  if (more) sayTip.appendChild(more);
  sayTip.classList.add("on");
  clearTimeout(sayTimer);
  sayTimer = setTimeout(() => sayTip.classList.remove("on"), more ? 8000 : 6000);
}

/* The same message for what concerns the chat as a whole, its project or the app: it drops out of the chat's top bar
   (Head.tsx). With another view in front, or one of the bar's own drawers open, the message box says it instead. */
export function sayTop(text: string, more?: HTMLElement) {
  if (!fridaeApp()?.chat.sayTop(text, more)) { say(text, more); return; }
  clearTimeout(sayTimer);
  sayTip.classList.remove("on");
}

export function openChatById(id: string) { if (app.agents.has(id)) { select(id); setView("chat"); } else openSaved(id, "chat"); }
export async function openSaved(id: string, tab?: string) {
  const mine = ++app.openSeq;
  const r = await api("/api/open-chat", { id, recent: true }).catch(() => ({ ok: false }));
  if (!r.ok) { sayTop("That chat could not be opened."); return; }
  if (r.snapshot) host.hydrateSnapshot(r.agent, r.snapshot);
  loadHistory();
  if (mine !== app.openSeq) return;
  if (app.agents.has(r.agent)) { select(r.agent); if (tab) setView(tab); }
  else app.pendingSelect = { id: r.agent, tab };
}

export function reviewToStore() {
  fridaeApp().store.set({ projects: projList(), review: { ...app.rvAll }, reviewDone: Object.fromEntries(app.rvDone) });
  fridaeApp().chat.waiting();
}

let rvLoadT: any = 0, rvProjKey = "";
const rvJson: Record<string, string> = {};

export async function loadReview(only?: string) {
  const started = Date.now(), all = projList(), list = only ? all.filter((x: any) => x.path === only) : all;
  let moved = false;
  /* this computer's projects come in one answer; another computer's are asked for one by one */
  const here: any[] = only ? [] : (await quiet("/api/reviews"))?.reviews || [];
  await Promise.all(list.map(async (x: any) => {
    try {
      const r = here.find((one) => one.project === x.path) || await api("/api/review?path=" + encodeURIComponent(x.path));
      if (r?.ok) {
        const j = JSON.stringify(r);
        if (rvJson[x.path] !== j) { rvJson[x.path] = j; app.rvAll[x.path] = r; moved = true; }
      } else if (x.path in app.rvAll) { delete app.rvAll[x.path]; delete rvJson[x.path]; moved = true; }
    } catch {}
  }));
  if (!only) for (const k of Object.keys(app.rvAll)) if (!all.some((x: any) => x.path === k)) { delete app.rvAll[k]; delete rvJson[k]; moved = true; }
  for (const d of app.rvDone.values()) if (d.at < started - 1500 && !d.gone) { d.gone = true; moved = true; }
  const pk = JSON.stringify(all);
  if (pk !== rvProjKey) { rvProjKey = pk; moved = true; }
  if (!moved) return;
  reviewToStore(); chatPoke();
}
export function reloadReview() { clearTimeout(rvLoadT); rvLoadT = setTimeout(() => loadReview(), 300); }
export function rvAnswered(id: string, said: string) { app.rvDone.set(id, { at: Date.now(), said }); reviewToStore(); setTimeout(() => loadReview(), 2500); }

export function runState(r: any, run: any): [string, string, string, string?] {
  if (stagesDone(run)) return ["Finished", "Every stage is done.", ""];
  if (run.paused) {
    const note = String(run.note || "");
    if (note.startsWith("limit:")) return ["Paused", ("The AI's usage limit was reached. " + note.slice(6).trim()).trim() + " Press Resume once it is back.", "resume"];
    if (note === "failed") return ["Paused", "Three turns in a row failed. Check the Lead's chat, then press Resume.", "resume"];
    return ["Paused", "Experts already at work finish; nothing new is handed out.", "resume"];
  }
  if (!r.lead_live) return ["Paused", "The Lead's chat is closed. Resume starts a new one.", "resume", "Resume starts a new Lead chat that reads the run and carries on where it stopped."];
  if (!r.lead_active) return ["Paused", "The Lead stopped. Resume picks it up where it left off.", "resume", "The Lead is not working on the run right now (the app was restarted, or the run stopped). Resume picks it up where it stopped."];
  if (run.note === "slots") {
    return r.waiting
      ? ["Waiting for a free slot", "Every agent slot is in use. Closing a chat frees one.", "resume", "Every agent slot is in use: the run's own experts count too. The Lead is woken as soon as one is free; closing a chat you are done with frees one. Resume tries again now."]
      : ["Waiting for a free slot", "Every agent slot is in use. The Lead waits for its experts.", "pause", "Every agent slot is in use: the run's own experts count too. The Lead waits for its experts, then tries again."];
  }
  if (r.waiting) return ["Waiting for you", "Answer at the end of this chat and it goes on.", "pause"];
  return ["Working", run.stage ? `On the ${stageName(run.stage).toLowerCase()} stage.` : "Getting started.", "pause"];
}

let apTimer: any = 0;
export function openAll() {
  loadHistory(); stepsToStore(); swarmPrime(); loadReview(); fridaeApp().skills.count();
  clearInterval(apTimer);
  apTimer = setInterval(() => {
    if (document.hidden) return;
    if (app.view === "all") { loadReview(); fridaeApp().skills.count(); }
    else clearInterval(apTimer);
  }, 5000);
}
export const openWaiting = (path: string, id?: string) => fridaeApp().chat.goWaiting(path, id);

export async function allowCommands(names: string[], allow: boolean) {
  const r = await api("/api/commands", { names, allow });
  if (r?.commands) app.status.commands = r.commands;
  statusToStore();
  return r?.ok;
}

function paintSettingsNote() {
  const n = app.status.settings_put_back;
  let card = docEl("settings-note");
  if (!n?.changes?.length) { card?.remove(); return; }
  if (card) return;
  card = el("div", "ask settings-note enter", '<h4>fridae put some settings back</h4><p></p><ul></ul><div class="act"><button class="pill main">Keep these</button><button class="pill">Use the file\'s settings instead</button></div>');
  card.id = "settings-note"; card.setAttribute("role", "alert");
  card.querySelector("p").textContent = n.unreadable
    ? "The settings file could not be read (it is kept beside the new one as config.json.bad-<time>), so fridae used the copy it keeps of these settings:"
    : "These settings were changed in the settings file while fridae was not running, not through fridae itself, so it used the copy it keeps of them instead:";
  const ul = card.querySelector("ul");
  n.changes.forEach((c: string) => { const li = el("li"); li.textContent = c; ul.appendChild(li); });
  const [keep, file] = card.querySelectorAll("button");
  const close = async (take: boolean) => {
    const r = await api("/api/settings-start", { take_file: take });
    card.remove(); app.status.settings_put_back = null;
    if (take && r?.ok) { sayTop("fridae now uses the settings file's settings."); refresh(); }
  };
  keep.onclick = () => close(false); file.onclick = () => close(true);
  file.title = "Only if you changed the file yourself (by hand, or by restoring a backup). Settings changed in fridae since it started are kept.";
  if (n.unreadable) file.remove();
  document.body.appendChild(card);
}

let refreshing: Promise<void> | null = null, refreshAgain = false, statusRaw = "";
export function refresh() {
  if (refreshing) { refreshAgain = true; return refreshing; }
  return (refreshing = (async () => {
    try { do { refreshAgain = false; await refreshOnce(); } while (refreshAgain); }
    finally { refreshing = null; }
  })());
}
async function refreshOnce() {
  try {
    const raw = await api("/api/status"), j = JSON.stringify(raw), same = j === statusRaw;
    statusRaw = j; app.status = raw;
    const offered = app.status.ai?.offered;
    if (Array.isArray(offered)) app.AIS = ALL_AIS.filter((a) => offered.includes(a[0]));
    statusToStore(true);
    if (same) return;
    if (app.view === "promos" && !canShowShorts()) setView("chat");
    sideToStore(); paintSettingsNote(); paintNeeds(); fridaeApp().chat.refreshed();
  } catch {}
}
