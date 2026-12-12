import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { ago } from "../util";
import { H } from "./host";
import { poke, useTick } from "./chatStore";
import { closePops } from "./compose";
import { isHome, machineOf, nameOf } from "../remote/route";
import { cell, useStore } from "../store";
import { clearDirectorChat, directorForChat, isDirectorChatId, useAutonomousAgentsEnabled, useHeadlessServers } from "../agents/servers";
import { openRoutines } from "../windows";
import { archiveChat } from "../sidebar/ProjectMenu";
import { PullBar } from "./PullBar";
import { jumpToLatest, useLatest, scrollFromBar } from "./Timeline";
import { FindBar, finder, findClose } from "./Find";
import { ChangesSheet, changesShown, changesClose, changesToggle, changesPrefetch, chatHasChanges, sheet, peek, peekShown, SeeChanges } from "../changes/Changes";
import { ContextTop } from "./Context";
import { ovMode } from "../overview/mode";
import { lib, promoPick, promoTitle } from "../promos/lib";
import { Chevron, ChangesIcon, MoreDots } from "../ui/icons";
import { askDeleteChat } from "../sidebar/DeleteChat";
import { exportChat } from "./convo";
import { Stars } from "./Twinkle";
import { projectBadgeFor } from "../sidebar/ProjectBar";
import { ProjectBadgeMark } from "../ui/projectIcon";

const chatActOpen = cell(false);
export const head = { closeConv: () => {}, closeRun: (_refocus?: boolean) => {} };

const isDirectorPane = (p: any, ids: string[]) => !!p && (!!p.persistent || isDirectorChatId(p.id) || ids.includes(p.id));
const directorSrvId = (p: any, primaryId?: string) => directorForChat(p.id) ?? (machineOf(p.id) || primaryId || "");

export function TopBar() {
  useTick(); promoPick.use(); lib.use();
  const mode = ovMode.use(), actOpen = chatActOpen.use(), csOpen = changesShown(sheet.use());
  const nav = useStore((s) => s.nav), projectsList = useStore((s) => s.projects), directorChatIds = useStore((s) => s.directorChatIds);
  const autonomous = useAutonomousAgentsEnabled(), { primary, servers } = useHeadlessServers();
  const view = H.view, curProj = H.curProj, page = H.isPage(view), cur = nav.chat ? H.agents.get(nav.chat) : null;
  const isDir = view === "chat" && isDirectorPane(cur, directorChatIds);
  const srvId = isDir ? directorSrvId(cur, primary?.id) : "";
  const dirSrvName = (srvId && servers.find((s) => s.id === srvId)?.name) || primary?.name || (srvId ? "Server" : "This server");
  const pr = projectsList.find((x: any) => x.path === curProj) || (H.projects.projects || []).find((x: any) => x.path === curProj);
  const name = view === "newproj" ? "New project" : view === "all" ? "3D Map" : curProj && !isHome(curProj) ? (pr ? pr.name : H.prName(curProj)) : "Chat";
  const crumb = view === "all" ? ["3D Map", mode === "knowledge" ? "Knowledge" : mode === "about" ? "What Fridae knows" : "Chats"] : view === "promos" ? [name, "Promos", promoTitle()] : null;

  return <>
    {crumb ? (
      <nav aria-label={crumb[0] + " breadcrumb"} id={view === "all" ? "ov-crumb" : "pr-crumb"}>
        <ol class="st-crumb">{crumb.map((c, i) => (i < crumb.length - 1 ? [<li>{c}</li>, <li aria-hidden="true" class="st-sep">{Chevron}</li>] : <li aria-current="page">{c}</li>))}</ol>
      </nav>
    ) : isDir ? (
      <div class="dir-top-badge" id="dir-top-badge"><span class={"dot-live" + (cur.busy ? " busy" : "")} aria-hidden="true" /><b>Director</b><span class="dir-top-meta">· {dirSrvName} · 24/7</span></div>
    ) : curProj && !isHome(curProj) && !page ? (
      <button class="pname with-ico" id="b-proj" title="Project details, icon, folder and git" onClick={() => H.openProject()}><ProjectBadgeMark badge={projectBadgeFor(projectsList, curProj, name)} size="sm" /><span>{name}</span></button>
    ) : <span class="pname loose" id="b-proj">{name}</span>}
    <span class="grow" />
    {isDir && autonomous && <button type="button" class="pill sm" id="b-dir-panel" onClick={() => openRoutines("overview")}>Open Agent Panel</button>}
    {view === "chat" && cur && <>
      <button type="button" class={"icon" + (csOpen ? " on" : "")} id="chat-changes" onWheel={scrollFromBar} aria-label="Show changes" aria-pressed={csOpen ? "true" : "false"}
        title={chatHasChanges(cur.id) ? "Changes in this chat (⌘D)" : "No file changes in this chat yet"}
        onPointerEnter={() => changesPrefetch(cur.id)} onFocus={() => changesPrefetch(cur.id)}
        onClick={(ev) => { ev.stopPropagation(); closePops(); head.closeRun(); chatActOpen.set(false); changesToggle(); }}>{ChangesIcon}</button>
      <button type="button" class={"icon" + (actOpen ? " on" : "")} id="chat-actions" onWheel={scrollFromBar} aria-label="Chat actions" aria-haspopup="menu" aria-expanded={actOpen ? "true" : "false"} title="Chat actions"
        onClick={(ev) => { ev.stopPropagation(); const next = !chatActOpen.get(); if (next) { closePops(); head.closeRun(); findClose(); changesClose(); } chatActOpen.set(next); }}>{MoreDots}</button>
    </>}
  </>;
}

function useSure(ms: number): [string, (id: string) => boolean] {
  const [sure, set] = useState(""), t = useRef(0);
  return [sure, (id) => { if (sure === id) { set(""); return true; } set(id); clearTimeout(t.current); t.current = window.setTimeout(() => set(""), ms); return false; }];
}

function metaOf(p: any): [string, boolean, string] {
  const path = p?.project?.path, live = p?.overnight && p.overnight > Date.now() / 1000;
  let text = "";
  const review = false;
  if (!p) text = "";
  else if (H.isHelper(p)) { const m = H.memberOf(p.id), sw = m && H.SW[m.status]; text = [p.runsOn || H.aiName(H.chatAi(p)), sw && !(p.busy && m.status === "working") ? sw.word : H.xpState(p)[0]].join(" · "); }
  else if (p.busy) text = "";
  else if (live) text = "Overnight until " + new Date(p.overnight * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  else if (p.last === "Needs you" || p.last === "Stopped") text = p.last;
  else if (p.last === "Needs attention") text = "Stopped with an error";
  return [text, review, path || ""];
}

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

function ChatActionsMenu({ p, isDir, clearing, sureClear, onRename, onClear, onClose }: {
  p: any; isDir: boolean; clearing: boolean; sureClear: string; onRename: () => void; onClear: () => void; onClose: () => void;
}) {
  const menuRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const onEsc = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape") return;
      ev.preventDefault(); ev.stopPropagation(); onClose(); document.getElementById("chat-actions")?.focus({ preventScroll: true });
    };
    document.addEventListener("keydown", onEsc, true);
    return () => document.removeEventListener("keydown", onEsc, true);
  }, [onClose]);
  const onKeyDown = (ev: KeyboardEvent) => {
    const items = [...(menuRef.current?.querySelectorAll<HTMLButtonElement>("button:not([disabled])") || [])], i = items.indexOf(document.activeElement as HTMLButtonElement);
    if (ev.key === "Escape") { ev.preventDefault(); ev.stopPropagation(); onClose(); document.getElementById("chat-actions")?.focus({ preventScroll: true }); }
    else if (ev.key === "Tab") onClose();
    else if (items.length && (ev.key === "ArrowDown" || ev.key === "ArrowUp")) { ev.preventDefault(); items[(i + (ev.key === "ArrowDown" ? 1 : items.length - 1)) % items.length].focus(); }
    else if (items.length && (ev.key === "Home" || ev.key === "End")) { ev.preventDefault(); items[ev.key === "Home" ? 0 : items.length - 1].focus(); }
  };
  const regular = !isDir && !H.isHelper(p);
  return (
    <div ref={menuRef} class="top-morph-menu" id="chat-actions-menu" role="menu" aria-label="Chat actions" onKeyDown={onKeyDown}>
      {regular && <button type="button" role="menuitem" onClick={onRename}>Rename</button>}
      {p.started && <button type="button" role="menuitem" onClick={() => { onClose(); void exportChat(p); }}>Export as Markdown</button>}
      {regular && !p.busy && !machineOf(p.id) && <button type="button" role="menuitem" onClick={() => { onClose(); void archiveChat(p.id, p.name); }}>Archive</button>}
      {(regular || !!p.started) && <hr />}
      {isDir ? (
        <button type="button" role="menuitem" class="danger" disabled={clearing} onClick={onClear}>{clearing ? "Clearing…" : sureClear === p.id ? "Confirm clear conversation" : "Clear conversation…"}</button>
      ) : (
        <button type="button" role="menuitem" class="danger" onClick={() => { onClose(); askDeleteChat(p.id); }}>{H.isHelper(p) ? "Delete expert…" : "Delete chat…"}</button>
      )}
    </div>
  );
}

export function ChatHead() {
  useTick();
  const actOpen = chatActOpen.use(), p = H.agents.get(H.current);
  const directorChatIds = useStore((s) => s.directorChatIds), { primary } = useHeadlessServers();
  const isDir = isDirectorPane(p, directorChatIds);
  const [renaming, setRenaming] = useState(false), [clearing, setClearing] = useState(false), [sureClear, askClear] = useSure(4000);
  const input = useRef<HTMLInputElement>(null), done = useRef(false);
  const close = () => chatActOpen.set(false);
  head.closeConv = close;

  useEffect(() => { chatActOpen.set(false); }, [H.current]);
  useEffect(() => { if (renaming && input.current) { input.current.value = p?.name || ""; input.current.focus(); input.current.select(); } }, [renaming]);

  const rename = () => {
    if (!p || isDir || H.isHelper(p)) return;
    close(); document.querySelector<HTMLButtonElement>("#chat-main > .headfold:not(.out) > .hf-tab")?.click();
    done.current = false; setRenaming(true);
  };
  const finish = async (save: boolean) => {
    if (done.current) return;
    done.current = true;
    const name = input.current?.value.trim() || ""; setRenaming(false);
    if (save && p && name && name !== p.name) { p.name = name; poke(); await api("/api/rename", { agent: p.id, name }); }
  };

  const [text, review, path] = metaOf(p);
  const label = useStore(() => text || (p && document.body.classList.contains("framed") ? nameOf(machineOf(p.id)) : ""));
  const fo = finder.use().open, cs = changesShown(sheet.use()), pk = peekShown(peek.use()), latest = useLatest();
  const handleClearDirector = async () => {
    if (!p || clearing || !askClear(p.id)) return;
    setClearing(true); const res = await clearDirectorChat(directorSrvId(p, primary?.id)); setClearing(false); close();
    H.say(res.ok ? "Director conversation cleared." : res.error || "Could not clear Director conversation.");
  };

  const drawer = actOpen && p
    ? { w: 248, h: "fit" as const, lockWidth: true, stay: "#chat-actions", dismiss: close, body: <ChatActionsMenu p={p} isDir={isDir} clearing={clearing} sureClear={sureClear} onRename={rename} onClear={() => void handleClearDirector()} onClose={close} /> }
    : cs ? { w: 1240, h: "fit" as const, lockWidth: true, dismiss: changesClose, stay: "#chat-changes", body: <ChangesSheet /> }
    : fo && H.current ? { w: 540, h: 46, dismiss: findClose, stay: ".scroll-frame", body: <FindBar /> }
    : pk ? { w: 150, h: 30, body: <SeeChanges /> }
    : latest && H.current ? { w: p?.busy ? 148 : 164, h: 30, body: <Latest busy={!!p?.busy} /> } : null;

  return (
    <PullBar keep="headout" what="the chat's bar" bar="chathead" onTuck={() => { close(); closePops(); }} drawer={drawer}>
      <span class="conv" onWheel={scrollFromBar}>
        <span class="chat-title-text" id="chat-title" hidden={renaming} title={!isDir && p && !H.isHelper(p) ? "Double-click to rename" : undefined} onDblClick={rename}>
          <span id="chat-name">{isDir ? "Director" : p ? p.name : "New chat"}</span>
        </span>
        {renaming && <input class="title-edit" ref={input} aria-label="Chat name" onBlur={() => void finish(true)}
          onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); void finish(true); } else if (e.key === "Escape") { e.stopPropagation(); void finish(false); } }} />}
      </span>
      <span class="meta" id="chat-meta" title={label || undefined}>{!label ? null : review ? <button class="linkish" title="Show what waits for you" onClick={() => H.openWaiting(path)}>{text}</button> : label}</span>
      <ContextTop p={p} />
    </PullBar>
  );
}

