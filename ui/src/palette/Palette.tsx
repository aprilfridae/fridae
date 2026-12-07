/* The palette (Command+K): one box at the top of the window to go anywhere by typing. Empty, it offers what can be
   done and the chats last worked in; typed into, it finds actions, chats, projects, Settings' pages and, from the app,
   the words said in every chat (/api/chats/search, ranked; /api/search for words in quotes). Up and Down move, Enter goes, Escape closes. Its groups, their order and
   how many of each show follow T3 Code's palette (MIT; see THIRD_PARTY.md: CommandPalette.logic.ts). It comes down
   from the top, never in from the side: it grows out of the tab at the top of the page (PullBar.tsx's drawer), its
   highlight slides from row to row, a word found in a message opens in place to show more of it, and what is picked
   goes back into the tab, which holds its name a moment. With no tab in view it is a box of its own, as before. */
import { pointerMoved, useSlide } from "../ui/slide";
import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { store, useStore } from "../store";
import { host } from "../host";
import { H } from "../chat/host";
import { api } from "../api";
import { ago } from "../util";
import { openSetup } from "../windows";
import { PAGES } from "../settings/nav";
import { OLDER, SHORTCUTS, label, labelOf, type Cmd } from "./keys";
import { pal, palView, closePalette, openPalette, type Mode } from "./state";
import { exportCurrent, leaveWindows, run } from "./commands";
import { marks, score } from "./score";
import { findClose, findOpen } from "../chat/Find";
import { head } from "../chat/Head";
import { chatHasChanges, changesClose } from "../changes/Changes";
import { sayInTab } from "../chat/PullBar";
import { ProjectIcon, isGame } from "../ui/projectIcon";
import { unarchive } from "../settings/Chats";
import { bare } from "../remote/route";
import { groupProjects } from "../sidebar/ProjectBar";
import { isAutonomousAgentsEnabled } from "../agents/servers";
import "./palette.css";

/* `say`: the name the tab holds a moment once it is picked (a chat, a project: what the page then shows) */
type Item = { key: string; group: string; title: string; sub?: string; icon: JSX.Element; keys?: string; score: number; go(): void; said?: { who: string; text: string; more?: string }; say?: string };
type Hit = { id: string; name: string; project: string; where: string; role: string; snippet: string; more?: string | null; updated: number };

const svg = (d: JSX.Element) => <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{d}</svg>;
const I = {
  chat: svg(<path d="M2.5 4A1.5 1.5 0 0 1 4 2.5h8A1.5 1.5 0 0 1 13.5 4v5.5A1.5 1.5 0 0 1 12 11H7l-3 2.5V11a1.5 1.5 0 0 1-1.5-1.5z" />),
  plus: svg(<path d="M8 3v10M3 8h10" />),
  folder: svg(<path d="M2 4.5A1.5 1.5 0 0 1 3.5 3h3l1.5 1.5h4.5A1.5 1.5 0 0 1 14 6v5.5a1.5 1.5 0 0 1-1.5 1.5h-9A1.5 1.5 0 0 1 2 11.5z" />),
  find: svg(<><circle cx="7" cy="7" r="4.5" /><path d="M10.5 10.5 14 14" /></>),
  changes: svg(<><path d="M5 2.5v7M2 6.5l3 3 3-3" /><path d="M11 13.5v-7M8 9.5l3-3 3 3" /></>),
  overview: svg(<><circle cx="4" cy="4.5" r="1.8" /><circle cx="12" cy="4.5" r="1.8" /><circle cx="8" cy="12" r="1.8" /><path d="M5.5 5.5 7 10.5M10.5 5.5 9 10.5M5.8 4.5h4.4" /></>),
  usage: svg(<path d="M2.5 13.5h11M4.5 11V8M8 11V4.5M11.5 11V6.5" />),
  routines: svg(<><circle cx="8" cy="8" r="5.5" /><path d="M8 4.8v3.4l2.3 1.4" /></>),
  gear: svg(<><circle cx="8" cy="8" r="2" /><path d="M8 1.8v1.7M8 12.5v1.7M1.8 8h1.7M12.5 8h1.7M3.6 3.6l1.2 1.2M11.2 11.2l1.2 1.2M3.6 12.4l1.2-1.2M11.2 4.8l1.2-1.2" /></>),
  keys: svg(<><rect x="1.5" y="4" width="13" height="8" rx="1.5" /><path d="M4 6.5h.01M6.5 6.5h.01M9 6.5h.01M11.5 6.5h.01M5 9.5h6" /></>),
  download: svg(<><path d="M8 2.5v8M4.5 7 8 10.5 11.5 7" /><path d="M2.5 12.5v1h11v-1" /></>),
  quote: svg(<><path d="M3 9.5c0-2.5 1-4 3-4.5M3 9.5h2.5V12H3zM9 9.5c0-2.5 1-4 3-4.5M9 9.5h2.5V12H9z" /></>),
};

/* what can be done, as rows: each with its shortcut beside it */
function actions(): Item[] {
  const chat = H.view === "chat" && !!H.current, here = H.curProj ? projName(H.curProj) : "";
  const autoOn = isAutonomousAgentsEnabled();
  const a = (cmd: Cmd, title: string, icon: JSX.Element, also: string, sub?: string) => ({ key: "a:" + cmd, group: "Actions", title, icon, keys: labelOf(cmd), sub, also, go: () => run(cmd) });
  const list = [
    a("newChat", "New chat", I.plus, "start conversation", here ? "In " + here : undefined),
    a("newProject", "New project", I.folder, "create game folder"),
    chat ? a("find", "Find in this chat", I.find, "search look") : H.view === "all" ? a("find", "Find a note", I.find, "search look knowledge map") : null,
    chat && chatHasChanges(H.current) ? a("changes", "Show what this chat changed", I.changes, "diff files edits code") : null,
    chat && H.agents.get(H.current) && H.agents.get(H.current).started ? { key: "a:export", group: "Actions", title: "Export this chat as Markdown", icon: I.download, also: "save download md markdown file share bug report handoff", sub: "Saved in your Downloads folder", go: exportCurrent } : null,
    a("searchAll", "Search every chat", I.quote, "messages words find"),
    a("overview", "Overview", I.overview, "graph all projects"),
    a("usage", "Usage", I.usage, "tokens limits cost"),
    autoOn ? a("routines", "Agents", I.routines, "director autonomous server routines schedule cron recurring automation briefings") : null,
    a("settings", "Settings", I.gear, "preferences options"),
    a("keys", "Keyboard shortcuts", I.keys, "keys hotkeys"),
  ];
  return list.filter(Boolean).map((x: any) => ({ ...x, score: 1 }));
}

/* every chat of the user's (open first, then saved, newest first): not experts' or the researcher's */
function chats(): { id: string; name: string; project: string; busy: boolean; updated: number; open: boolean }[] {
  const s = store.get(), byBare = new Map<string, { id: string; name: string; project: string; busy: boolean; updated: number; open: boolean }>();
  const isAgentOwned = (c: any) =>
    !!c.persistent ||
    !!c.agentOwner ||
    !!c.agent_owner ||
    s.directorChatIds.includes(c.id) ||
    s.agentChatIds.includes(c.id);
  const openRank = (c: { id: string; busy: boolean }) => (c.id === H.current ? 4 : 0) + (c.busy ? 2 : 0);
  for (const c of s.chats) {
    if (c.helper || isAgentOwned(c) || !(c.started || c.busy)) continue;
    const rawId = bare(c.id);
    const cand = { id: c.id, name: c.name, project: c.project, busy: c.busy, updated: 0, open: true };
    const prev = byBare.get(rawId);
    if (!prev || openRank(cand) > openRank(prev)) byBare.set(rawId, cand);
  }
  for (const c of (s.saved.chats || []) as any[]) {
    if (c.parent || isAgentOwned(c)) continue;
    const rawId = bare(c.id);
    const cand = { id: c.id, name: c.name, project: c.project || "", busy: false, updated: c.updated || 0, open: false };
    const prev = byBare.get(rawId);
    if (prev && (prev.open || prev.updated >= cand.updated)) continue;
    byBare.set(rawId, cand);
  }
  return [...byBare.values()];
}
const projName = (path: string) => { if (!path) return "Chats"; const pr = store.get().projects.find((x) => x.path === path); return pr ? pr.name : H.prName(path); };

function chatItem(c: ReturnType<typeof chats>[number], sc: number): Item {
  return { key: "c:" + c.id, group: "Chats", title: c.name || "Chat", icon: I.chat, score: sc, say: c.name || "Chat",
    sub: [projName(c.project), c.busy ? "Working" : c.updated ? ago(c.updated) : "Open"].join(" · "), go: () => { leaveWindows(); host.openChatById(c.id); } };
}

/* the rows for what is typed (or not), in their groups */
function build(mode: Mode, q: string, hits: Hit[]): { group: string; items: Item[] }[] {
  const typed = q.trim();
  if (mode === "keys") {
    const autoOn = isAutonomousAgentsEnabled();
    const rows: Item[] = SHORTCUTS.filter((s) => autoOn || s.cmd !== "routines")
      .map((s) => ({ key: "k:" + s.cmd, group: "Keyboard shortcuts", title: s.what, icon: I.keys, keys: label(s.keys), score: score(s.what, typed), go: () => (s.cmd === "jump" ? run("jump", 1) : run(s.cmd)) }))
      .concat(OLDER.map((o) => ({ key: "k:" + o.keys, group: "Keyboard shortcuts", title: o.what, icon: I.keys, keys: label(o.keys), score: score(o.what, typed), go: () => closePalette(true) })));
    return [{ group: "Keyboard shortcuts", items: rows.filter((r) => r.score > 0) }];
  }
  const said: Item[] = hits.slice(0, 10).map((h, i) => ({
    key: "m:" + h.id + ":" + i, group: "In messages", title: h.where === "name" ? h.name : h.name || "Chat", icon: I.quote, score: 0, say: h.where === "name" ? h.name || "Chat" : undefined,   /* (a message: the drawer becomes Find at it) */
    sub: projName(h.project) + (h.updated ? " · " + ago(h.updated) : ""), said: h.where === "name" ? undefined : { who: h.role === "user" ? "You" : "Reply", text: h.snippet, more: h.more || undefined },
    go: () => { leaveWindows(); host.openChatById(h.id); if (h.where !== "name") findOpen(typed, { chat: h.id, near: h.snippet }); },
  }));
  if (mode === "messages") {
    if (!typed) return [];
    const named = chats().map((c) => chatItem(c, score(c.name, typed))).filter((x) => x.score > 0).sort((a, b) => b.score - a.score).slice(0, 5);
    return [{ group: "In messages", items: said }, { group: "Chats", items: named }];
  }
  if (!typed) {
    const recent = chats().filter((c) => c.id !== H.current).slice(0, 12).map((c) => chatItem(c, 1));
    return [{ group: "Actions", items: actions() }, { group: "Recent chats", items: recent }];
  }
  const acts = actions().map((x: any) => ({ ...x, score: score(x.title, typed, x.also) })).filter((x) => x.score > 0);
  const named = chats().map((c) => chatItem(c, score(c.name, typed, projName(c.project)))).filter((x) => x.score > 0);
  const projs: Item[] = groupProjects(store.get().projects, store.get().machines)
    .map((g) => ({
      key: "p:" + g.primary.path,
      group: "Projects",
      title: g.name,
      icon: <ProjectIcon game={isGame(g.primary)} icon={g.primary.icon} color={g.primary.icon_color} name={g.name} w={1.5} />,
      sub: g.where ? "On " + g.where : "Project",
      score: score(g.name, typed),
      say: g.name,
      go: () => { leaveWindows(); host.showProject(g.primary.path, "chat"); },
    }))
    .filter((x) => x.score > 0);
  /* archived chats are found by name only: choosing one takes it out of the archive and opens it */
  const kept: Item[] = (((store.get().saved as any).archived || []) as any[]).map((c) => ({ key: "r:" + c.id, group: "Archived chats", title: "Archived: " + (c.name || "Chat"), icon: I.chat, say: c.name || "Chat",
    sub: projName(c.project || "") + (c.updated ? " · " + ago(c.updated) : "") + " · Opens it and puts it back in the sidebar", score: score(c.name || "", typed), go: () => { leaveWindows(); unarchive(c.id, true); } })).filter((x) => x.score > 0);
  const pages: Item[] = PAGES.map((p) => ({ key: "s:" + p.id, group: "Settings", title: p.name, icon: p.icon, sub: "Settings", score: score(p.name, typed, "settings"), go: () => openSetup(p.id) })).filter((x) => x.score > 0);
  const best = (xs: Item[]) => xs.sort((a, b) => b.score - a.score);
  /* while chats match, the other kinds show only their best few (T3 Code's rule): the chat is usually what is wanted */
  const few = named.length ? 3 : 8;
  const groups = [
    { group: "Actions", items: best(acts).slice(0, few) },
    { group: "Chats", items: best(named).slice(0, 20) },
    { group: "Projects", items: best(projs).slice(0, few) },
    { group: "Settings", items: best(pages).slice(0, few) },
    { group: "Archived chats", items: best(kept).slice(0, few) },
  ].filter((g) => g.items.length).sort((a, b) => b.items[0].score - a.items[0].score);
  return groups.concat(said.length ? [{ group: "In messages", items: said }] : []);
}

/* the typed words in bold */
function Marked({ text, q }: { text: string; q: string }) {
  const m = q.trim() ? marks(text, q) : [];
  if (!m.length) return <>{text}</>;
  const out: (string | JSX.Element)[] = [];
  let at = 0;
  m.forEach(([a, b], i) => { if (a > at) out.push(text.slice(at, a)); out.push(<mark key={i}>{text.slice(a, b)}</mark>); at = b; });
  if (at < text.length) out.push(text.slice(at));
  return <>{out}</>;
}

const PLACE: Record<Mode, string> = { all: "Go to a chat, project, setting or action", messages: "Search every chat", keys: "Find a shortcut" };

const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

/* the palette: the box to type in, the rows found, and the keys at its foot. `drawer`: held by the tab's drawer, where
   it stays drawn (as it was) while the drawer shrinks back into the tab */
export function PaletteBody({ drawer }: { drawer?: boolean }) {
  const st = pal.use(), projects = useStore((s) => s.projects), machines = useStore((s) => s.machines), saved = useStore((s) => s.saved), open = useStore((s) => s.chats);
  const autonomous = useStore((s) => isAutonomousAgentsEnabled(s.status));
  const [q, setQ] = useState(""), [at, setAt] = useState(0), [hits, setHits] = useState<Hit[]>([]), [looking, setLooking] = useState(false), [picked, setPicked] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null), list = useRef<HTMLDivElement>(null), pill = useRef<HTMLDivElement>(null), chip = useRef<HTMLButtonElement>(null), asked = useRef(0);
  const slide = useSlide(list, pill, ".pal-row.on");

  /* each opening starts empty, with the keyboard in the box */
  useEffect(() => { if (!st.open) return; setQ(""); setAt(0); setHits([]); setLooking(false); setPicked(null); requestAnimationFrame(() => input.current && input.current.focus()); }, [st.n]);
  /* the words in every chat, from the app: asked a moment after typing stops; an older answer never replaces a newer one */
  useEffect(() => {
    const typed = q.trim();
    if (!st.open || st.mode === "keys" || typed.length < 2) { setHits([]); setLooking(false); return; }
    const n = ++asked.current; setLooking(true);
    const t = setTimeout(async () => {
      /* ranked by the chat index (chat_index.rs), as an AI's chat_search is; words in quotes are found as written */
      const exact = typed.includes('"');
      let r: any = null; try { r = await api((exact ? "/api/search?q=" : "/api/chats/search?q=") + encodeURIComponent(typed)); } catch (e) { r = null; }
      if (n !== asked.current) return;
      const found: Hit[] = (r && Array.isArray(r.results) ? r.results : []).map((x: any) => (exact ? x : { id: x.chatId, name: x.title, project: x.project || "", where: x.kind === "title" ? "name" : "message",
        role: x.role === "user" ? "user" : "assistant", snippet: x.snippet, more: x.more || null, updated: x.updated || 0 }));
      setHits(found.filter((h: Hit) => st.mode === "messages" || h.where !== "name"));
      setLooking(false);
    }, 160);
    return () => clearTimeout(t);
  }, [q, st.mode, st.open]);

  /* (closed, the rows stay as they were while the drawer shrinks away) */
  const last = useRef<{ group: string; items: Item[] }[]>([]);
  const groups = useMemo(() => (st.open ? build(st.mode, q, hits) : last.current), [st.open, st.mode, q, hits, projects, machines, saved, open, autonomous]);
  last.current = groups;
  const flat = groups.flatMap((g) => g.items);
  const sel = Math.min(at, Math.max(0, flat.length - 1));
  useEffect(() => { const el = list.current && list.current.querySelector(".pal-row.on"); if (el) (el as HTMLElement).scrollIntoView({ block: "nearest" }); }, [sel, groups]);
  useLayoutEffect(() => slide(true), [groups, st.n]);
  useLayoutEffect(() => slide(false), [sel]);
  /* the chip naming where it looks grows out of the box's left edge, and goes back into it */
  const chipText = useRef("Every chat");
  if (st.mode !== "all") chipText.current = st.mode === "messages" ? "Every chat" : "Shortcuts";
  useLayoutEffect(() => {
    const c = chip.current, t = c && (c.firstElementChild as HTMLElement | null);
    if (c && t) c.style.width = st.mode !== "all" ? t.offsetWidth + "px" : "0px";
  }, [st.mode, st.n]);
  if (!st.open && !drawer) return null;

  const move = (n: number) => { slide(false, n > sel ? 1 : -1); setAt(n); };
  /* picked: in the drawer, a chat or a project goes back into the tab with its name, the other rows fading first */
  const go = (it: Item | undefined) => {
    if (!it || !st.open || picked) return;
    if (it.key === "a:searchAll" || it.key === "a:keys") { it.go(); return; }   /* the palette stays, looking elsewhere */
    if (drawer && it.say && !still()) {
      setPicked(it.key);
      const tab = st.host;
      setTimeout(() => { closePalette(); it.go(); if (tab) sayInTab(tab, it.say!); }, 110);
      return;
    }
    closePalette(); it.go();
  };
  const key = (e: KeyboardEvent) => {
    if (e.isComposing) return;
    if (e.key === "ArrowDown" || (e.key === "n" && e.ctrlKey)) { e.preventDefault(); move((sel + 1) % Math.max(1, flat.length)); }
    else if (e.key === "ArrowUp" || (e.key === "p" && e.ctrlKey)) { e.preventDefault(); move((sel - 1 + flat.length) % Math.max(1, flat.length)); }
    else if (e.key === "Enter") { e.preventDefault(); go(flat[sel]); }
    else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); if (e.repeat) return; if (st.mode !== "all" && !q) openPalette("all"); else closePalette(true); }
    else if (e.key === "Backspace" && !q && st.mode !== "all") { e.preventDefault(); openPalette("all"); }
    else if (e.key === "Tab") e.preventDefault();   /* the keyboard stays in the box */
  };
  let i = -1;
  const none = q.trim() && !flat.length && !looking;
  const qq = q.replace(/"/g, "");
  return (
    <div class={"pal pal-" + st.mode + (drawer ? " in-drawer" : " boxed")} role="dialog" aria-modal={drawer ? undefined : "true"} aria-label={PLACE[st.mode]}>
      <div class="pal-in">
        {st.mode === "keys" ? I.keys : I.find}
        <button class={"pal-chip" + (st.mode !== "all" ? " on" : "")} ref={chip} tabIndex={-1} aria-hidden={st.mode === "all" ? "true" : undefined} title="Back to everything" onClick={() => { openPalette("all"); }}><span>{chipText.current}</span></button>
        <input ref={input} value={q} placeholder={PLACE[st.mode]} spellcheck={false} autocomplete="off" role="combobox" aria-expanded="true" aria-controls="pal-list" readOnly={!st.open}
          aria-activedescendant={flat[sel] ? "pal-" + sel : undefined} onInput={(e) => { setQ((e.target as HTMLInputElement).value); setAt(0); }} onKeyDown={key} />
        {looking && <span class="pal-spin" aria-label="Looking in every chat" />}
        <kbd>{label("esc")}</kbd>
      </div>
      <div class="pal-list" id="pal-list" role="listbox" ref={list} data-fit>
        <div class={"pal-inner" + (picked ? " picking" : "")}>
          <div class="pal-hi slide-hi" ref={pill} aria-hidden="true" />
          {groups.map((g) => g.items.length > 0 && (
            <div class="pal-group" role="group" aria-label={g.group} key={g.group}>
              <h6>{g.group}</h6>
              {g.items.map((it) => {
                const me = ++i, s = it.said;
                return (
                  <button type="button" class={"pal-row" + (me === sel ? " on" : "") + (picked === it.key ? " chosen" : "") + (s && s.more ? " opens" : "")} id={"pal-" + me} role="option" aria-selected={me === sel ? "true" : "false"} tabIndex={-1} key={it.key}
                    onMouseMove={(ev) => { if (pointerMoved(ev) && me !== sel) move(me); }} onClick={() => go(it)}>
                    <span class={"pal-ico g-" + g.group.split(" ")[0].toLowerCase()}>{it.icon}</span>
                    <span class="pal-txt">
                      <b><Marked text={it.title} q={q} /></b>
                      {s ? (s.more
                        /* found in a message: one line, and on this row more of what was said, opening in place */
                        ? <span class="pal-said-x">
                            <small class="pal-said one"><i>{s.who}:</i> <Marked text={s.text} q={qq} /></small>
                            <small class="pal-said full"><span><i>{s.who}:</i> <Marked text={s.more} q={qq} /></span><em>Opens the chat at this message</em></small>
                          </span>
                        : <small class="pal-said"><i>{s.who}:</i> <Marked text={s.text} q={qq} /></small>)
                        : it.sub && <small>{it.sub}</small>}
                    </span>
                    {s && <span class="pal-where">{it.sub}</span>}
                    {it.keys && <kbd>{it.keys}</kbd>}
                  </button>
                );
              })}
            </div>
          ))}
          {none && <p class="pal-none">{st.mode === "keys" ? "No shortcut by that name" : "Nothing found. Words in quotes are found exactly as written."}</p>}
          {st.mode === "messages" && !q.trim() && <p class="pal-none">Type words said in any chat, yours or the AI's. Put words in "quotes" to find them exactly.</p>}
        </div>
      </div>
      <div class="pal-foot">
        <span><kbd>↑</kbd><kbd>↓</kbd> to move</span><span><kbd>↵</kbd> to open</span>
        {st.mode === "all" && <span class="grow" />}
        {st.mode === "all" && <button class="linkish" onClick={() => openPalette("keys")}>All shortcuts <kbd>{labelOf("keys")}</kbd></button>}
      </div>
    </div>
  );
}
palView.Body = PaletteBody;

/* the palette's own place: with a tab in view it grows out of that (PullBar.tsx holds it, and Find or what the chat
   changed are put away, the drawer holding one at a time); with none, a box in the middle of the window */
export function Palette() {
  const st = pal.use();
  useEffect(() => { if (st.open && st.host) { findClose(); changesClose(); head.closeConv(); } }, [st.n]);
  if (!st.open || st.host) return null;
  return (
    <div class="pal-wrap" onMouseDown={(e) => { if (e.target === e.currentTarget) closePalette(true); }}>
      <PaletteBody />
    </div>
  );
}
