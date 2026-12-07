/* The bar over the tabs (the project's name and its tabs), and the bar above the conversation: the chat's name (press
   it for the project's chats), its state in a few words, and the run's controls while the project has a run going. */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { ago } from "../util";
import { H } from "./host";
import { poke, useTick } from "./chatStore";
import { closePops } from "./compose";
import { isHome, machineOf } from "../remote/route";
import { cell, useStore } from "../store";
import { clearDirectorChat, directorForChat, isDirectorChatId, useAutonomousAgentsEnabled, useHeadlessServers } from "../agents/servers";
import { openRoutines } from "../windows";
import { archiveChat } from "../sidebar/ProjectMenu";
import { PullBar } from "./PullBar";
import { jumpToLatest, useLatest } from "./Timeline";
import { FindBar, finder, findClose } from "./Find";
import { ChangesSheet, changesShown, changesClose, changesToggle, chatHasChanges, sheet, peek, peekShown, SeeChanges } from "../changes/Changes";
import { ContextTop } from "./Context";
import { ovMode } from "../overview/mode";
import { lib, promoPick, promoTitle } from "../promos/lib";
import { Chevron, ChangesIcon, MoreDots } from "../ui/icons";
import { askDeleteChat } from "../sidebar/DeleteChat";
import { exportChat } from "./convo";
import { Stars } from "./Twinkle";
import { projectBadge } from "../sidebar/badge";
import { ProjectBadgeMark } from "../ui/projectIcon";

/* Shared open state between TopBar's ··· button and PullBar's right-aligned morphing menu */
const chatActOpen = cell(false);

/* ---------- the bar over the page: where you are (the project's name, or Director live badge, and in Promos or 3D Map which part), and at
   its right, the run's controls (when active) and the chat's ··· actions button (morphing out of the glass edge,
   matching the Agents/Director top bar). ---------- */
export function TopBar() {
  useTick(); promoPick.use(); lib.use(); const mode = ovMode.use();
  const actOpen = chatActOpen.use();
  const csOpen = changesShown(sheet.use());
  const nav = useStore((s) => s.nav);
  const projectsList = useStore((s) => s.projects);
  const directorChatIds = useStore((s) => s.directorChatIds);
  const autonomous = useAutonomousAgentsEnabled();
  const { primary, servers } = useHeadlessServers();
  const view = H.view, curProj = H.curProj, page = H.isPage(view);
  const cur = nav.chat ? H.agents.get(nav.chat) : null;
  const isDir = view === "chat" && !!cur && (!!cur.persistent || isDirectorChatId(cur.id) || directorChatIds.includes(cur.id));
  const dirSrvId = isDir ? (directorForChat(cur.id) ?? (machineOf(cur.id) || (primary ? primary.id : ""))) : null;
  const dirSrvName = dirSrvId ? (servers.find((s) => s.id === dirSrvId)?.name || primary?.name || "Server") : (primary?.name || "This server");
  const r = view === "chat" && curProj ? H.rvAll[curProj] : null, going = !!(r && r.run && H.runActive(r.run));
  const pr = projectsList.find((x: any) => x.path === curProj) || (H.projects.projects || []).find((x: any) => x.path === curProj);
  const name = view === "newproj" ? "New project" : view === "all" ? "3D Map" : curProj && !isHome(curProj) ? (pr ? pr.name : H.prName(curProj)) : "Chat";
  const ovCrumb = mode === "knowledge" ? "Knowledge" : mode === "about" ? "What Fridae knows" : "Chats";
  const crumb = view === "all" ? ["3D Map", ovCrumb] : view === "promos" ? [name, "Promos", promoTitle()] : null;
  return <>
    {crumb ? <nav aria-label={crumb[0] + " breadcrumb"} id={view === "all" ? "ov-crumb" : "pr-crumb"}><ol class="st-crumb">
      {crumb.map((c, i) => i < crumb.length - 1
        ? [<li>{c}</li>, <li aria-hidden="true" class="st-sep">{Chevron}</li>]
        : <li aria-current="page">{c}</li>)}
    </ol></nav>
      : isDir ? <div class="dir-top-badge" id="dir-top-badge"><span class={"dot-live" + (cur.busy ? " busy" : "")} aria-hidden="true" /><b>Director</b><span class="dir-top-meta">· {dirSrvName} · 24/7</span></div>
      : curProj && !isHome(curProj) && !page ? <button class="pname with-ico" id="b-proj" title="Project details, icon, folder and git" onClick={() => H.openProject()}><ProjectBadgeMark badge={projectBadge(name, pr?.icon, pr?.icon_color)} size="sm" /><span>{name}</span></button>
      : <span class="pname loose" id="b-proj">{name}</span>}
    <span class="grow" />
    {isDir && autonomous && <button type="button" class="pill sm" id="b-dir-panel" onClick={() => openRoutines("overview")}>Open Agent Panel</button>}
    {going && <span class="top-run"><RunPlay path={curProj} /><RunBar /></span>}
    {view === "chat" && cur && (
      <button
        type="button"
        class={"icon" + (csOpen ? " on" : "")}
        id="chat-changes"
        aria-label="Show changes"
        aria-pressed={csOpen ? "true" : "false"}
        title={chatHasChanges(cur.id) ? "Changes in this chat (⌘D)" : "No file changes in this chat yet"}
        onClick={(ev) => {
          ev.stopPropagation();
          closePops();
          head.closeRun();
          chatActOpen.set(false);
          changesToggle();
        }}
      >
        {ChangesIcon}
      </button>
    )}
    {view === "chat" && cur && (
      <button
        type="button"
        class={"icon" + (actOpen ? " on" : "")}
        id="chat-actions"
        aria-label="Chat actions"
        aria-haspopup="menu"
        aria-expanded={actOpen ? "true" : "false"}
        title="Chat actions"
        onClick={(ev) => {
          ev.stopPropagation();
          const next = !chatActOpen.get();
          if (next) {
            closePops();
            head.closeRun();
            findClose();
            changesClose();
          }
          chatActOpen.set(next);
        }}
      >
        {MoreDots}
      </button>
    )}
  </>;
}

/* ---------- single-chat confirmation helper & actions ---------- */
/* a press that must be meant: the first one asks, the second (within a few seconds) does it */
function useSure(ms: number): [string, (id: string) => boolean] {
  const [sure, set] = useState(""), t = useRef(0);
  return [sure, (id) => { if (sure === id) { set(""); return true; } set(id); clearTimeout(t.current); t.current = window.setTimeout(() => set(""), ms); return false; }];
}

/* the chat's state in a few words, which is the way to what waits for the user when that is where to go */
function metaOf(p: any): [string, boolean, string] {
  const path = p && p.project && p.project.path, r = path && H.rvAll[path], run = r && r.run;
  const live = p && p.overnight && p.overnight > Date.now() / 1000;
  let text = "", review = false;
  if (!p) text = "";
  else if (H.isHelper(p)) { const m = H.memberOf(p.id), sw = m && H.SW[m.status]; text = [p.runsOn || H.aiName(H.chatAi(p)), sw && !(p.busy && m.status === "working") ? sw.word : H.xpState(p)[0]].join(" · "); }
  else if (H.leadsRun(p)) { text = H.runState(r, run)[0]; review = true; }
  else if (p.studio && p.studioWaiting) { text = "Waiting for you"; review = true; }
  else if (p.busy) text = "Working";
  else if (live) text = "Overnight until " + new Date(p.overnight * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  else if (p.last === "Needs you" || p.last === "Stopped") text = p.last;
  else if (p.last === "Needs attention") text = "Stopped with an error";
  return [text, review, path || ""];
}

/* The run's state as one button at the right of the top bar while the project's run goes, showing what a press does: a play icon while the
   run is paused, a pause icon while it goes. A press flips it, and the icon morphs at once: the two pause bars reshape into the two halves of the
   play triangle, and back. A run with nothing to flip (finished) shows its state in words instead. */
function RunPlay({ path }: { path: string }) {
  const r = H.rvAll[path], run = r && r.run;
  const [state, why, action, more] = run ? H.runState(r, run) : ["", "", "", ""];
  const [want, setWant] = useState<{ going: boolean; at: number } | null>(null), [err, setErr] = useState("");
  const going = action === "pause";
  /* the morph shows the press at once; the run's own state takes over when it agrees, or after a few seconds */
  const shown = want && want.going !== going && Date.now() - want.at < 6000 ? want.going : going;
  useEffect(() => { if (want && want.going === going) setWant(null); }, [going]);
  if (!action) return <span>{state}</span>;
  const press = async () => {
    setErr(""); setWant({ going: !going, at: Date.now() });
    let res; try { res = await api("/api/studio-run", { path, action }); } catch (e) { res = { ok: false, error: "Could not reach the app." }; }
    if (!res || !res.ok) { setWant(null); setErr((res && res.error) || "That did not work."); }
    H.loadReview(path);
  };
  const tip = state + ". " + (more || why) + (going ? " Press to pause the run." : " Press to resume the run.") + (err ? " " + err : "");
  /* while the run waits on the user, the way to what it waits for stays beside the button */
  return <>
    {state === "Waiting for you" && <button class="linkish" title="Show what waits for you" onClick={() => H.openWaiting(path)}>{state}</button>}
    <button class={"run-play" + (shown ? " going" : "") + (err ? " err" : "")} type="button" onClick={press} title={tip}
      aria-label={(going ? "The run is going (" + state + "). Pause it" : "The run is paused. Resume it")} aria-pressed={shown ? "false" : "true"}>
      <span class="rp-ico" aria-hidden="true"><i /><i /></span>
    </button>
  </>;
}

/* Jump to latest, grown out of the chat bar's tab while the reader is scrolled up. While the chat is still writing it
   is the atom of stars (Twinkle.tsx's); when it finishes, the atom shrinks into the arrow and "Jump to latest" opens
   out beside it (chat.css). Pressed either way, it goes to the newest message. */
const ARROW = <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 1.5v7M1.5 5.5 5 9l3.5-3.5" /></svg>;
function Latest({ busy }: { busy: boolean }) {
  return (
    <div class={"hf-latest" + (busy ? " busy" : "")}>
      <button class="jl" title={busy ? "Still writing. Go to the newest message" : "Go to the newest message"} aria-label={busy ? "Jump to latest (still writing)" : "Jump to latest"} onClick={jumpToLatest}>
        <span class="jl-mark" aria-hidden="true"><span class="jl-dots"><Stars run={busy} variant="dots" width={116} height={28} /></span><span class="jl-arrow">{ARROW}</span></span>
        <span class="jl-text">Jump to latest</span>
      </button>
    </div>
  );
}

/* what the conversation's own menus do when another opens, or Escape is pressed */
export const head = { closeConv: () => {}, closeRun: (_refocus?: boolean) => {} };

/* Morphing top-bar ··· actions menu (same .top-morph-menu style & keyboard nav as Agents/Director) */
function ChatActionsMenu({
  p,
  isDir,
  clearing,
  sureClear,
  onRename,
  onClear,
  onClose,
}: {
  p: any;
  isDir: boolean;
  clearing: boolean;
  sureClear: string;
  onRename: () => void;
  onClear: () => void;
  onClose: () => void;
}) {
  const menuRef = useRef<HTMLDivElement>(null);
  const onKeyDown = (ev: KeyboardEvent) => {
    const items = [...(menuRef.current?.querySelectorAll<HTMLButtonElement>("button:not([disabled])") || [])];
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    if (ev.key === "Escape") {
      ev.preventDefault();
      ev.stopPropagation();
      onClose();
      document.getElementById("chat-actions")?.focus({ preventScroll: true });
    } else if (ev.key === "Tab") {
      onClose();
    } else if (items.length && (ev.key === "ArrowDown" || ev.key === "ArrowUp")) {
      ev.preventDefault();
      items[(i + (ev.key === "ArrowDown" ? 1 : items.length - 1)) % items.length].focus();
    } else if (items.length && (ev.key === "Home" || ev.key === "End")) {
      ev.preventDefault();
      items[ev.key === "Home" ? 0 : items.length - 1].focus();
    }
  };
  const hasTop = (!isDir && !H.isHelper(p)) || !!p.started;
  return (
    <div ref={menuRef} class="top-morph-menu" id="chat-actions-menu" role="menu" aria-label="Chat actions" onKeyDown={onKeyDown}>
      {!isDir && !H.isHelper(p) && (
        <button type="button" role="menuitem" onClick={onRename}>Rename</button>
      )}
      {p.started && (
        <button type="button" role="menuitem" onClick={() => { onClose(); exportChat(p); }}>Export as Markdown</button>
      )}
      {!isDir && !H.isHelper(p) && !p.busy && !machineOf(p.id) && (
        <button type="button" role="menuitem" onClick={() => { onClose(); void archiveChat(p.id, p.name); }}>Archive</button>
      )}
      {hasTop && <hr />}
      {isDir ? (
        <button type="button" role="menuitem" class="danger" disabled={clearing} onClick={onClear}>
          {clearing ? "Clearing…" : sureClear === p.id ? "Confirm clear conversation" : "Clear conversation…"}
        </button>
      ) : (
        <button type="button" role="menuitem" class="danger" onClick={() => { onClose(); askDeleteChat(p.id); }}>
          {H.isHelper(p) ? "Delete expert…" : "Delete chat…"}
        </button>
      )}
    </div>
  );
}

export function ChatHead() {
  useTick();
  const actOpen = chatActOpen.use();
  const p = H.agents.get(H.current);
  const directorChatIds = useStore((s) => s.directorChatIds);
  const { primary } = useHeadlessServers();
  const isDir = !!p && (!!p.persistent || isDirectorChatId(p.id) || directorChatIds.includes(p.id));
  const [renaming, setRenaming] = useState(false), [clearing, setClearing] = useState(false);
  const [sureClear, askClear] = useSure(4000);
  const input = useRef<HTMLInputElement>(null), done = useRef(false);
  const close = () => chatActOpen.set(false);
  head.closeConv = close;
  useEffect(() => { chatActOpen.set(false); }, [H.current]);
  useEffect(() => { if (renaming && input.current) { input.current.value = p ? p.name : ""; input.current.focus(); input.current.select(); } }, [renaming]);
  const rename = () => {
    if (!p || isDir || H.isHelper(p)) return;
    close();
    /* if the details bar is tucked away, pull it down so the inline rename input is visible */
    const tucked = document.querySelector<HTMLButtonElement>('#chat-main > .headfold:not(.out) > .hf-tab');
    if (tucked) tucked.click();
    done.current = false;
    setRenaming(true);
  };
  const finish = async (save: boolean) => {
    if (done.current) return; done.current = true;
    const name = input.current ? input.current.value.trim() : ""; setRenaming(false);
    if (save && p && name && name !== p.name) { p.name = name; poke(); await api("/api/rename", { agent: p.id, name }); }
  };
  const [text, review, path] = metaOf(p);
  const fo = finder.use().open, cs = changesShown(sheet.use()), pk = peekShown(peek.use()), latest = useLatest();
  const srvId = isDir ? (directorForChat(p.id) ?? (machineOf(p.id) || (primary ? primary.id : ""))) : "";
  const handleClearDirector = async () => {
    if (!p || clearing) return;
    if (!askClear(p.id)) return;
    setClearing(true);
    const res = await clearDirectorChat(srvId);
    setClearing(false);
    close();
    if (res.ok) H.say("Director conversation cleared.");
    else H.say(res.error || "Could not clear Director conversation.");
  };
  const actDrawer = actOpen && p
    ? {
        w: 224,
        h: "fit" as const,
        align: "right" as const,
        noFoot: true,
        stay: "#chat-actions",
        dismiss: close,
        body: (
          <ChatActionsMenu
            p={p}
            isDir={isDir}
            clearing={clearing}
            sureClear={sureClear}
            onRename={rename}
            onClear={() => void handleClearDirector()}
            onClose={close}
          />
        ),
      }
    : null;
  return (
    <PullBar keep="headout" what="the chat's bar" bar="chathead" onTuck={() => { close(); closePops(); }}
      drawer={actDrawer || (cs ? { w: 1240, h: "fit", dismiss: changesClose, stay: "#chat-changes", body: <ChangesSheet /> } : fo && H.current ? { w: 540, h: 46, dismiss: findClose, stay: ".scroll-frame", body: <FindBar /> } : pk ? { w: 150, h: 30, body: <SeeChanges /> } : latest && H.current ? { w: p && p.busy ? 148 : 164, h: 30, body: <Latest busy={!!(p && p.busy)} /> } : null)}>
      <span class="conv">
        <span
          class="chat-title-text"
          id="chat-title"
          hidden={renaming}
          title={!isDir && p && !H.isHelper(p) ? "Double-click to rename" : undefined}
          onDblClick={() => rename()}
        >
          <span id="chat-name">{isDir ? "Director" : (p ? p.name : "New chat")}</span>
        </span>
        {renaming && <input class="title-edit" ref={input} aria-label="Chat name" onBlur={() => finish(true)}
          onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); finish(true); } else if (e.key === "Escape") { e.stopPropagation(); finish(false); } }} />}
      </span>
      {/* how full the chat's context is, and Compact (Context.tsx): right-aligned in the pull-down bar */}
      <ContextTop p={p} />
      {/* (the run's own controls and ··· actions live in the actual top bar, always in sight) */}
      <span class="meta" id="chat-meta">{p && H.leadsRun(p) ? null : !text ? null : review ? <button class="linkish" title="Show what waits for you" onClick={() => H.openWaiting(path)}>{text}</button> : text}</span>
    </PullBar>
  );
}

/* ---------- the run's controls: one button at the top of a chat of a project with a run going, and behind it Pause or
   Resume, where the run waits for approval, experts at once, Undo this run and End this run ---------- */
const cpName = (c: any) => (c.stage === "start" ? "Start of the run" : "After " + H.stageName(c.stage).toLowerCase()) + " · " + ago(c.at || 0);
function UndoRun({ path, shut }: { path: string; shut(): void }) {
  const run = H.rvAll[path] && H.rvAll[path].run, seen = new Set<string>();
  const list = useRef<any[]>(((run && run.checkpoints) || []).slice().reverse().filter((c: any) => c && c.stage && !seen.has(c.stage) && seen.add(c.stage))).current;
  const [pick, setPick] = useState(list.length ? list[0].stage : ""), [busy, setBusy] = useState(""), [said, setSaid] = useState(""), [files, setFiles] = useState(false), [undone, setUndone] = useState(false);
  const run1 = async (filesOnly: boolean) => {
    setBusy(filesOnly ? "files" : "go");
    let res; try { res = await api("/api/studio-run", { path, action: "undo", stage: pick, files_only: filesOnly }); } catch (e) { res = { ok: false, error: "Could not reach the app." }; }
    setBusy("");
    if (res && res.ok) { setUndone(true); setSaid(res.text || " "); }
    else { setSaid((res && (res.error || res.text)) || "Could not undo the run."); if (res && res.files_only) setFiles(true); }
    H.loadReview(path);
  };
  const some = list.length > 0 && !undone;
  return (
    <div class="ask night-ask run-undo enter">
      <h4>{undone ? "The run was undone" : "Undo this run?"}</h4>
      <p>{said ? said.trim() : list.length
        ? "Goes back to the checkpoint you pick. The project's files go back to how they were then (the run's versions stay in git history). In Studio, the agents' changes since then are undone step by step, stopping at the first step that is yours; and the text of every script goes back to how it was at the checkpoint, your own and other chats' script edits included. First, the scripts as they are now are saved in the game's folder, in .fridae/before-undo/ under the time of the undo (the reply names the folder). Studio must still be open on the same place, without a restart since the checkpoint, with the current Fridae plugin. Later stages are to do again, review items filed since then move to the archive, and the run is left paused. The task cards are kept."
        : "This run has no checkpoints yet. One is taken when the run starts and after each finished stage."}</p>
      {some && <div class="cp-list" role="group" aria-label="Checkpoints, newest first">
        {list.map((c) => <button type="button" aria-pressed={pick === c.stage ? "true" : "false"} onClick={() => setPick(c.stage)}
          title={[c.commit ? "the project's files" : "", c.studio ? "Studio's scripts" : ""].filter(Boolean).join(" and ") || "No files or scripts were saved here: only the run's stages and review go back"}>{cpName(c)}</button>)}
      </div>}
      <div class="act">
        {some && <button class="pill" disabled={!!busy} onClick={() => run1(false)}>{busy === "go" ? "Undoing..." : "Undo this run"}</button>}
        {/* shown only after the app refused Studio's part (closed, restarted since, an old plugin, the scripts not
            saved): the files go back, Studio is left as it is */}
        {some && <button class="pill" hidden={!files} disabled={!!busy} onClick={() => run1(true)}>{busy === "files" ? "Undoing..." : "Undo the files only"}</button>}
        <button class="pill" disabled={!!busy} onClick={shut}>{some ? "Keep it" : "Close"}</button>
      </div>
    </div>
  );
}
/* "End this run": a confirm, then the run is switched off. Nothing is deleted, and a new run may start. */
function EndRun({ path, shut }: { path: string; shut(): void }) {
  const [busy, setBusy] = useState(false), [said, setSaid] = useState("");
  const go = async () => {
    setBusy(true);
    let r; try { r = await api("/api/studio-run", { path, action: "end" }); } catch (e) { r = { ok: false, error: "Could not reach the app." }; }
    if (r && r.ok) { shut(); if (H.rvAll[path] && H.rvAll[path].run) H.rvAll[path].run.on = false; poke(); } else { setBusy(false); setSaid((r && r.error) || "Could not end the run."); }
    H.loadReview(path);
  };
  return (
    <div class="ask night-ask enter">
      <h4>End this run?</h4>
      <p>{said || "The Lead and the experts it started are stopped now, and nothing new starts. The " + H.thingOf(path) + "'s files, review items, checkpoints and task cards stay as they are. Afterwards you can start a new run for it."}</p>
      <div class="act"><button class="pill" disabled={busy} onClick={go}>{busy ? "Ending..." : "End this run"}</button><button class="pill" disabled={busy} onClick={shut}>Keep it</button></div>
    </div>
  );
}
function RunBar() {
  const path = H.view === "chat" && H.curProj ? H.curProj : "", r = path ? H.rvAll[path] : null, run = r && r.run && r.run.on ? r.run : null;
  const [open, setOpen] = useState(false), [box, setBox] = useState({ path: "", undo: 0, end: 0, err: "" }), [toggling, setToggling] = useState(false);
  const more = useRef<HTMLButtonElement>(null), gates = useRef<HTMLDivElement>(null), max = useRef<HTMLDivElement>(null), setBusy = useRef(false), n = useRef(0);
  /* another project in front: what was open for the last one goes (an End or Undo card would act on it) */
  const mine = box.path === path ? box : { path, undo: 0, end: 0, err: "" };
  const shown = open && !!run && box.path === path;
  head.closeRun = (refocus) => { if (!shown) return; setOpen(false); if (refocus && more.current) more.current.focus(); };
  useEffect(() => {
    const out = (ev: MouseEvent) => { if (!(ev.target as Element).closest("#runbar")) setOpen(false); };
    document.addEventListener("mousedown", out);
    return () => document.removeEventListener("mousedown", out);
  }, []);
  /* where the run waits and how many experts work at once follow the run, except while a change is on its way */
  useEffect(() => {
    if (!run || setBusy.current || !gates.current || !max.current) return;
    const g = run.gates || [];
    gates.current.querySelectorAll("input").forEach((i) => (i.checked = g.includes(i.value)));
    max.current.querySelectorAll("button").forEach((b) => b.classList.toggle("on", +b.dataset.n! === (run.max_experts || 2)));
  });
  const [, why, action] = run ? H.runState(r, run) : ["", "", ""];
  const settings = async (body: any) => {
    setBusy.current = true; setBox({ ...mine, err: "" });
    let res; try { res = await api("/api/studio-run", Object.assign({ path, action: "settings" }, body)); } catch (e) { res = { ok: false, error: "Could not reach the app." }; }
    setBusy.current = false;
    if (!res.ok) setBox((b) => (b.path === path ? { ...b, err: res.error || "Could not change the settings." } : b));   /* (not onto another project's box) */
    H.loadReview(path);
  };
  const toggle = async () => {
    setToggling(true); setBox({ ...mine, err: "" });
    let res; try { res = await api("/api/studio-run", { path, action }); } catch (e) { res = { ok: false, error: "Could not reach the app." }; }
    setToggling(false);
    if (!res.ok) setBox((b) => (b.path === path ? { ...b, err: res.error || "That did not work." } : b));
    H.loadReview(path);
  };
  return (
    <span class="run-ctl" id="runbar" hidden={!run} onKeyDown={(ev) => { if (ev.key === "Escape" && shown) { ev.preventDefault(); ev.stopPropagation(); head.closeRun(true); } }}>
      <button class="icon" id="run-more" ref={more} aria-label="The run" title="The run: pause, settings, undo, end" aria-haspopup="dialog" aria-expanded={shown ? "true" : "false"}
        onClick={(ev) => { ev.stopPropagation(); if (shown) { setOpen(false); return; } closePops(); head.closeConv(); if (box.path !== path) setBox(mine); setOpen(true); }}>
        <svg aria-hidden="true" width="16" height="16" viewBox="0 0 16 16" fill="currentColor"><circle cx="3.5" cy="8" r="1.25" /><circle cx="8" cy="8" r="1.25" /><circle cx="12.5" cy="8" r="1.25" /></svg>
      </button>
      <div class={"menu down run-menu" + (shown ? " on" : "")} id="run-menu" role="dialog" aria-label="The run">
        <button class="pill" data-r="rv-toggle" hidden={!action} disabled={toggling} title={why} onClick={toggle}>{action === "resume" ? "Resume the run" : "Pause the run"}</button>
        <span class="pr-label">Wait for my approval after</span>
        <div class="rv-gates" data-r="rv-gates" ref={gates} onChange={() => settings({ gates: [...gates.current!.querySelectorAll("input:checked")].map((i) => (i as HTMLInputElement).value) })}>
          {H.STAGE_NAMES.map(([id, name]: [string, string]) => <label class="check-row"><input type="checkbox" value={id} /><span>{name}</span></label>)}
        </div>
        <span class="pr-label">Experts at once</span>
        <div class="seg" data-r="rv-max" ref={max} onClick={(e) => { const b = (e.target as Element).closest("button"); if (!b) return; max.current!.querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b)); settings({ max_experts: +b.dataset.n! }); }}>
          {[1, 2, 3, 4].map((k) => <button data-n={k}>{k}</button>)}
        </div>
        <div class="act"><button class="pill sm" data-r="rv-undo" title="Put the project back as it was at one of the run's checkpoints" onClick={() => setBox({ ...mine, undo: ++n.current })}>Undo this run</button><button class="pill sm" data-r="rv-end" title="Stop this run so a new one can start. The project's files, finished work and checkpoints stay." onClick={() => setBox({ ...mine, end: ++n.current })}>End this run</button></div>
        <div data-r="rv-undo-box">{mine.undo > 0 && <UndoRun key={mine.undo} path={path} shut={() => setBox((b) => ({ ...b, undo: 0 }))} />}</div>
        <div data-r="rv-end-box">{mine.end > 0 && <EndRun key={mine.end} path={path} shut={() => setBox((b) => ({ ...b, end: 0 }))} />}</div>
        <p class="rv-err" data-r="rv-err">{mine.err}</p>
      </div>
    </span>
  );
}
