import { useLayoutEffect, useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cssZoom } from "../util";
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
import { ChangesSheet, changesShown, changesClose, changesToggle, changesPrefetch, sheet, peek, peekShown, SeeChanges } from "../changes/Changes";
import { ContextTop } from "./Context";
import { ovMode } from "../overview/mode";
import { lib, promoPick, promoTitle } from "../promos/lib";
import { Chevron, ChangesIcon } from "../ui/icons";
import { askDeleteChat } from "../sidebar/DeleteChat";
import { exportChat } from "./convo";
import { Stars } from "./Twinkle";
import { projectBadgeFor } from "../sidebar/ProjectBar";
import { ProjectBadgeMark } from "../ui/projectIcon";
import { pal } from "../palette/state";
import { FeedbackText, feedbackClass, type Feedback } from "./Feedback";

import { ProjectStrip, stripOpen, closeProject, openProject } from "../project/Project";
import { RunningServersPill } from "../project/ProjectScripts";

function toggleStrip() {
  if (stripOpen.get()) {
    closeProject();
    return;
  }
  closePops();
  findClose();
  changesClose();
  closeTopNote();
  openProject();
}

export const head = { closeConv: () => {}, closeRun: (_refocus?: boolean) => {} };

/* An app message about the chat as a whole or about the app (sayTop in app/nav.ts). It drops out of the chat's bar and looks as the message box's own messages do, and goes back up after 6 seconds (8 with an action
   after the words), on Escape or on a click anywhere else. A new one takes its place. The bar has to be in view with
   none of its own drawers open (the menu, Changes, Find, the palette); otherwise this says no and the message box says it. */
type Note = Feedback & { w: number };
const topNote = cell<Note | null>(null);
let noteT = 0;
export function closeTopNote() { clearTimeout(noteT); if (topNote.get()) topNote.set(null); }
const barTaken = () => stripOpen.get() || changesShown(sheet.get()) || !!(finder.get().open && H.current) || pal.get().open;
export function showTopNote(text: string, more?: HTMLElement): boolean {
  const bar = document.querySelector<HTMLElement>('.headfold[data-keep="headout"]'), b = document.body.classList;
  if (H.view !== "chat" || !bar?.offsetParent || b.contains("setup") || b.contains("usage") || b.contains("routines") || barTaken()) return false;
  /* the drawer hugs the words as the message box's message does: one line up to about 52ch, then they wrap */
  const probe = document.createElement("div"), msg = probe.appendChild(document.createElement("div"));
  probe.className = "top-note"; msg.className = feedbackClass(text); msg.textContent = text;
  if (more) msg.appendChild(document.createElement("span")).appendChild(more.cloneNode(true));
  probe.style.cssText = "position:absolute;left:0;top:0;width:max-content;visibility:hidden;pointer-events:none";
  bar.appendChild(probe);
  const note = { text, more, w: Math.ceil(probe.getBoundingClientRect().width / cssZoom()) };
  probe.remove();
  topNote.set(note);
  clearTimeout(noteT); noteT = window.setTimeout(() => { if (topNote.get() === note) topNote.set(null); }, more ? 8000 : 6000);
  return true;
}
const TopNote = ({ note }: { note: Note }) => <div class="top-note"><FeedbackText text={note.text} more={note.more} /></div>;

const isDirectorPane = (p: any, ids: string[]) => !!p && (!!p.persistent || isDirectorChatId(p.id) || ids.includes(p.id));
const directorSrvId = (p: any, primaryId?: string) => directorForChat(p.id) ?? (machineOf(p.id) || primaryId || "");

export function TopBar() {
  useTick();
  promoPick.use();
  lib.use();
  const mode = ovMode.use(),
    actOpen = stripOpen.use(),
    csOpen = changesShown(sheet.use());
  const nav = useStore((s) => s.nav),
    projectsList = useStore((s) => s.projects),
    directorChatIds = useStore((s) => s.directorChatIds);
  const autonomous = useAutonomousAgentsEnabled(),
    { primary, servers } = useHeadlessServers();
  const view = H.view,
    curProj = H.curProj,
    page = H.isPage(view),
    cur = nav.chat ? H.agents.get(nav.chat) : null;
  const isDir = view === "chat" && isDirectorPane(cur, directorChatIds);
  const srvId = isDir ? directorSrvId(cur, primary?.id) : "";
  const dirSrvName = (srvId && servers.find((s) => s.id === srvId)?.name) || primary?.name || (srvId ? "Server" : "This server");
  const pr = projectsList.find((x: any) => x.path === curProj) || (H.projects.projects || []).find((x: any) => x.path === curProj);
  const name = view === "newproj" ? "New project" : view === "all" ? "3D Map" : curProj && !isHome(curProj) ? (pr ? pr.name : H.prName(curProj)) : "Chat";
  const crumb =
    view === "all"
      ? ["3D Map", mode === "knowledge" ? "Knowledge" : mode === "about" ? "What fridae knows" : "Chats"]
      : view === "promos"
        ? [name, "Promos", promoTitle()]
        : null;

  return (
    <>
      {crumb ? (
        <nav aria-label={crumb[0] + " breadcrumb"} id={view === "all" ? "ov-crumb" : "pr-crumb"}>
          <ol class="st-crumb">
            {crumb.map((c, i) =>
              i < crumb.length - 1 ? (
                [
                  <li>{c}</li>,
                  <li aria-hidden="true" class="st-sep">
                    {Chevron}
                  </li>,
                ]
              ) : (
                <li aria-current="page">{c}</li>
              ),
            )}
          </ol>
        </nav>
      ) : isDir ? (
        <div class="dir-top-badge" id="dir-top-badge">
          <span class={"dot-live" + (cur.busy ? " busy" : "")} aria-hidden="true" />
          <b>Director</b>
          <span class="dir-top-meta">· {dirSrvName} · 24/7</span>
        </div>
      ) : curProj && !isHome(curProj) && !page ? (
        <button class="pname with-ico" id="b-proj" title="Project details" aria-expanded={actOpen} onClick={toggleStrip}>
          <ProjectBadgeMark badge={projectBadgeFor(projectsList, curProj, name)} size="sm" />
          <span>{name}</span>
          <svg width="12" height="12" viewBox="0 0 12 12" class="ps-caret" fill="none" stroke="currentColor">
            <path d="M2 4l4 4 4-4" />
          </svg>
        </button>
      ) : (
        <button class="pname" id="b-proj" onClick={toggleStrip} aria-expanded={actOpen}>
          {name}
        </button>
      )}
      <span class="grow" />
      {isDir && autonomous && (
        <button type="button" class="pill sm" id="b-dir-panel" onClick={() => openRoutines("overview")}>
          Open Agent Panel
        </button>
      )}
      {view === "chat" && (cur || (curProj && !isHome(curProj))) && (
        <div class="ps-tools">
          <RunningServersPill project={curProj && !isHome(curProj) ? curProj : ""} chatId={cur?.id} onOpen={toggleStrip} />
          <ContextTop p={cur} />
          <button
            type="button"
            class={"icon" + (csOpen ? " on" : "")}
            id="chat-changes"
            onWheel={scrollFromBar}
            aria-label="Show changes"
            aria-pressed={csOpen}
            title="Changes and Git"
            onPointerEnter={() => cur && changesPrefetch(cur.id)}
            onFocus={() => cur && changesPrefetch(cur.id)}
            onClick={(ev) => {
              ev.stopPropagation();
              closePops();
              head.closeRun();
              changesToggle();
            }}
          >
            {ChangesIcon}
          </button>
        </div>
      )}
    </>
  );
}

function useSure(ms: number): [string, (id: string) => boolean] {
  const [sure, set] = useState(""), t = useRef(0);
  return [sure, (id) => { if (sure === id) { set(""); return true; } set(id); clearTimeout(t.current); t.current = window.setTimeout(() => set(""), ms); return false; }];
}

function metaOf(p: any): string {
  const live = p?.overnight && p.overnight > Date.now() / 1000;
  let text = "";
  if (!p) text = "";
  else if (H.isHelper(p)) { const m = H.memberOf(p.id), sw = m && H.SW[m.status]; text = [p.runsOn || H.aiName(H.chatAi(p)), sw && !(p.busy && m.status === "working") ? sw.word : H.xpState(p)[0]].join(" · "); }
  else if (p.busy) text = "";
  else if (live) text = "Overnight until " + new Date(p.overnight * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  else if (p.last === "Needs you" || p.last === "Stopped") text = p.last;
  else if (p.last === "Needs attention") text = "Stopped with an error";
  return text;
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

export function ChatActions({
  p,
  isDir,
  clearing,
  sureClear,
  onClear,
  label, onFinish, onDelete,
}: {
  onFinish?: () => void;
  onDelete?: () => void;
  p: any;
  isDir: boolean;
  clearing: boolean;
  sureClear: string;
  onClear: () => void;
  label: string;
}) {
  const [editing, edit] = useState(false),
    [error, setError] = useState(""),
    [saving, save] = useState(false);
  const input = useRef<HTMLInputElement>(null),
    regular = !isDir && !H.isHelper(p);
  useEffect(() => {
    if (editing) {
      input.current?.focus();
      input.current?.select();
    }
  }, [editing]);
  async function submit() {
    const name = input.current?.value.trim();
    if (!name || saving) return;
    if (name === p.name) {
      edit(false);
      return;
    }
    save(true);
    try {
      const r = await api("/api/rename", { agent: p.id, name });
      if (!r || r.ok === false) throw Error();
      p.name = name;
      poke();
      onFinish?.();
      edit(false);
    } catch {
      setError("Couldn’t rename this chat. Try again.");
    } finally {
      save(false);
    }
  }
  if (editing)
    return (
      <form
        class="ps-line"
        onSubmit={(e) => {
          e.preventDefault();
          void submit();
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            edit(false);
          }
        }}
      >
        <label class="ps-label" for="ps-input">
          Chat name
        </label>
        <input ref={input} class="pd-input" id="ps-input" aria-label="Chat name" autocomplete="off" defaultValue={p.name} required pattern=".*\S.*" />
        <button class="pd-btn quiet" type="button" disabled={saving} onClick={() => edit(false)}>
          Cancel
        </button>
        <button class="pd-btn primary" disabled={saving}>
          Save ✓
        </button>
        {error && <span role="alert">{error}</span>}
      </form>
    );
  return (
    <div class="ps-line">
      <span class="ps-label">Current chat</span>
      <button
        class="ps-name"
        id="chat-rename"
        onClick={() => {
          setError("");
          edit(true);
        }}
        title={regular ? "Rename chat" : p.name}
        disabled={!regular}
      >
        <span id="chat-name">{isDir ? "Director" : p.name}</span>
        {regular && (
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5">
            <path d="M15 5l4 4M4 20l4-1L21 6l-4-4L4 15z" />
          </svg>
        )}
      </button>
      {label && <small id="chat-meta">{label}</small>}
      <span class="grow" />
      {p.started && (
        <button
          class="pd-btn quiet"
          onClick={() => {
            (onFinish || closeProject)();
            void exportChat(p);
          }}
        >
          Export Markdown
        </button>
      )}
      {regular && !p.busy && !machineOf(p.id) && (
        <button
          class="pd-btn quiet"
          onClick={() => {
            (onFinish || closeProject)();
            void archiveChat(p.id, p.name).then(() => onFinish?.());
          }}
        >
          Archive
        </button>
      )}
      {isDir ? (
        <button class="pd-btn quiet ps-danger" disabled={clearing} onClick={onClear}>
          {clearing ? "Clearing…" : sureClear === p.id ? "Confirm clear conversation" : "Clear conversation"}
        </button>
      ) : (
        <button
          class="pd-btn quiet ps-danger"
          onClick={() => {
            (onFinish || closeProject)();
            if (onDelete) onDelete(); else askDeleteChat(p.id);
          }}
        >
          {H.isHelper(p) ? "Delete expert" : "Delete chat"}
        </button>
      )}
    </div>
  );
}

export function ChatHead() {
  useTick();
  const actOpen = stripOpen.use(),
    p = H.agents.get(H.current),
    note = topNote.use(),
    palOpen = pal.use().open;
  const directorChatIds = useStore((s) => s.directorChatIds),
    { primary } = useHeadlessServers();
  const isDir = isDirectorPane(p, directorChatIds);
  const [clearing, setClearing] = useState(false),
    [sureClear, askClear] = useSure(4000);
  const close = () => {
    if (stripOpen.get()) closeProject();
  };
  head.closeConv = close;
  const hasProject = !!H.curProj && !isHome(H.curProj);
  useLayoutEffect(() => {
    close();
    changesClose();
  }, [H.current, H.curProj, H.view]);
  const text = metaOf(p);
  const label = useStore(() => text || (p && document.body.classList.contains("framed") ? nameOf(machineOf(p.id)) : ""));
  const fo = finder.use().open,
    cs = changesShown(sheet.use()),
    pk = peekShown(peek.use()),
    latest = useLatest();
  const handleClearDirector = async () => {
    if (!p || clearing || !askClear(p.id)) return;
    setClearing(true);
    const res = await clearDirectorChat(directorSrvId(p, primary?.id));
    setClearing(false);
    close();
    H.sayTop(res.ok ? "Director conversation cleared." : res.error || "Could not clear Director conversation.");
  };
  /* one of the bar's own drawers, or another view, sends the message back up for good */
  const taken = actOpen || cs || !!(fo && H.current) || palOpen || H.view !== "chat";
  useEffect(() => {
    if (taken) closeTopNote();
  }, [taken]);

  const drawer = actOpen
    ? {
        w: 906,
        h: "fit" as const,
        lockWidth: true,
        clip: true,
        stay: "#b-proj",
        dismiss: close,
        body: (
          <ProjectStrip
            hasProject={hasProject}
            actions={
              p ? (
                <ChatActions
                  key={p.id}
                  p={p}
                  isDir={isDir}
                  clearing={clearing}
                  sureClear={sureClear}
                  onClear={() => void handleClearDirector()}
                  label={label}
                />
              ) : (
                <p class="cd-note">Start a chat to see its settings.</p>
              )
            }
          />
        ),
      }
    : cs
      ? { w: 906, h: "fit" as const, lockWidth: true, clip: true, dim: true, dismiss: changesClose, stay: "#chat-changes", body: <ChangesSheet /> }
      : fo && H.current
        ? { w: 540, h: 46, dismiss: findClose, stay: ".scroll-frame", body: <FindBar /> }
        : note
          ? { w: note.w, h: "fit" as const, least: 0, lockWidth: true, clip: true, noFoot: true, dismiss: closeTopNote, body: <TopNote note={note} /> }
          : pk
            ? { w: 150, h: 30, body: <SeeChanges /> }
            : latest && H.current
              ? { w: p?.busy ? 148 : 164, h: 30, body: <Latest busy={!!p?.busy} /> }
              : null;

  return (
    <PullBar keep="headout" what={hasProject ? "project details" : "chat settings"} bar="chathead" onPull={toggleStrip} pullOpen={actOpen} drawer={drawer}>
      {null}
    </PullBar>
  );
}
