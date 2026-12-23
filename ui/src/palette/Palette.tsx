/* Command palette (Mod+K): actions, chats, projects, settings, shortcuts, and full-text message search
   (groups/caps after T3 Code's CommandPalette.logic.ts, MIT; see THIRD_PARTY.md). */
import type { JSX } from "preact";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { pointerMoved, useSlide } from "../ui/slide";
import { store, useStore } from "../store";
import { host } from "../host";
import { H } from "../chat/host";
import { api } from "../api";
import { ago } from "../util";
import { openSetup } from "../windows";
import { PAGES } from "../settings/nav";
import { OLDER, SHORTCUTS, label, labelOf, type Cmd } from "./keys";
import { pal, palView, closePalette, openPalette, type Mode } from "./state";
import { exportCurrent, leaveWindows, previousProject, run } from "./commands";
import { findClose, findOpen } from "../chat/Find";
import { head } from "../chat/Head";
import { projectPath, chatHasChanges, changesClose } from "../changes/Changes";
import { sayInTab } from "../chat/PullBar";
import { isGame } from "../project/kind";
import { ProjectIcon } from "../ui/projectIcon";
import { unarchive } from "../settings/Chats";
import { bare } from "../remote/route";
import { groupProjects } from "../sidebar/ProjectBar";
import "./palette.css";

const fold = (s: string) => (s || "").normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
const wordsOf = (s: string) => s.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
const inOrder = (text: string, q: string) => { let i = 0; for (const ch of text) if (ch === q[i] && ++i === q.length) return true; return false; };
function matchOne(name: string, words: string[], q: string): number {
  if (words.includes(q)) return 1;
  if (words.some((w) => w.startsWith(q))) return 0.8;
  if (q.length >= 2 && words.map((w) => w[0]).join("").startsWith(q)) return 0.6;
  return name.includes(q) ? 0.3 : q.length >= 3 && inOrder(name, q) ? 0.15 : 0;
}
function score(text: string, typed: string, also = ""): number {
  const q = fold(typed).trim(); if (!q) return 1;
  const name = fold(text); if (name === q) return 1.5;
  const words = wordsOf(name), more = fold(also), moreWords = wordsOf(more), terms = q.split(/\s+/);
  let sum = 0;
  for (const t of terms) { const s = matchOne(name, words, t) || (also ? 0.7 * matchOne(more, moreWords, t) : 0); if (!s) return 0; sum += s; }
  return sum / terms.length + (name.startsWith(q) ? 0.2 : 0);
}
function marks(text: string, typed: string): [number, number][] {
  const name = text.split("").map((c) => fold(c).charAt(0) || c).join(""), out: [number, number][] = [];
  const quoted = /^"(.+)"$/.exec(typed.trim()), qs = quoted ? [fold(quoted[1])] : fold(typed).split(/\s+/).filter(Boolean);
  for (const q of qs) for (let at = name.indexOf(q); at >= 0 && out.length < 40; at = name.indexOf(q, at + q.length)) out.push([at, at + q.length]);
  out.sort((a, b) => a[0] - b[0]);
  const merged: [number, number][] = [];
  for (const m of out) { const l = merged[merged.length - 1]; if (l && m[0] <= l[1]) l[1] = Math.max(l[1], m[1]); else merged.push([m[0], m[1]]); }
  return merged;
}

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

const projName = (path: string) => (!path ? "Chats" : store.get().projects.find((x) => x.path === path)?.name || H.prName(path));

function actions(): Item[] {
  const chat = H.view === "chat" && !!H.current, here = H.curProj ? projName(H.curProj) : "";
  const a = (cmd: Cmd, title: string, icon: JSX.Element, also: string, sub?: string) => ({ key: "a:" + cmd, group: "Actions", title, icon, keys: labelOf(cmd), sub, also, go: () => run(cmd) });
  return [
    a("newChat", "New chat", I.plus, "start conversation", here ? "In " + here : undefined),
    a("newProject", "New project", I.folder, "create game folder"),
    a("projects", "Switch project", I.folder, "go to change open projects"),
    chat ? a("find", "Find in this chat", I.find, "search look") : H.view === "all" ? a("find", "Find a note", I.find, "search look knowledge map") : null,
    H.view === "chat" && (projectPath() || chatHasChanges(H.current)) ? a("changes", "Show changes", I.changes, "diff files edits code git branch commit history remote") : null,
    chat && H.agents.get(H.current)?.started ? { key: "a:export", group: "Actions", title: "Export this chat as Markdown", icon: I.download, also: "save download md markdown file share bug report handoff", sub: "Saved in your Downloads folder", go: exportCurrent } : null,
    a("searchAll", "Search every chat", I.quote, "messages words find"),
    a("overview", "Overview", I.overview, "graph all projects"),
    a("usage", "Stats", I.usage, "usage tokens limits cost socials views likes youtube instagram tiktok"),
    a("routines", "Scheduled jobs", I.routines, "schedule cron recurring automation reminders"),
    a("settings", "Settings", I.gear, "preferences options"),
    a("keys", "Keyboard shortcuts", I.keys, "keys hotkeys"),
  ].filter(Boolean).map((x: any) => ({ ...x, score: 1 }));
}

function chats() {
  const s = store.get(), byBare = new Map<string, { id: string; name: string; project: string; busy: boolean; updated: number; open: boolean }>();
  const isAgentOwned = (c: any) => !!c.persistent || !!c.agentOwner || !!c.agent_owner || s.directorChatIds.includes(c.id) || s.agentChatIds.includes(c.id);
  const openRank = (c: { id: string; busy: boolean }) => (c.id === H.current ? 4 : 0) + (c.busy ? 2 : 0);
  for (const c of s.chats) {
    if (c.helper || isAgentOwned(c) || !(c.started || c.busy)) continue;
    const raw = bare(c.id), cand = { id: c.id, name: c.name, project: c.project, busy: c.busy, updated: 0, open: true }, prev = byBare.get(raw);
    if (!prev || openRank(cand) > openRank(prev)) byBare.set(raw, cand);
  }
  for (const c of (s.saved.chats || []) as any[]) {
    if (c.parent || isAgentOwned(c)) continue;
    const raw = bare(c.id), cand = { id: c.id, name: c.name, project: c.project || "", busy: false, updated: c.updated || 0, open: false }, prev = byBare.get(raw);
    if (!prev || (!prev.open && prev.updated < cand.updated)) byBare.set(raw, cand);
  }
  return [...byBare.values()];
}

const chatItem = (c: ReturnType<typeof chats>[number], sc: number): Item => ({
  key: "c:" + c.id, group: "Chats", title: c.name || "Chat", icon: I.chat, score: sc, say: c.name || "Chat",
  sub: [projName(c.project), c.busy ? "Working" : c.updated ? ago(c.updated) : "Open"].join(" · "),
  go: () => { leaveWindows(); host.openChatById(c.id); },
});

function projectItems(typed: string): Item[] {
  const st = store.get();
  return groupProjects(st.projects, st.machines).map((g) => ({ key: "p:" + g.primary.path, group: "Projects", title: g.name, icon: <ProjectIcon game={isGame(g.primary)} icon={g.badge.icon} color={g.badge.bg} name={g.name} w={1.5} />, sub: g.where ? "On " + g.where : "Project", score: score(g.name, typed), say: g.name, go: () => { leaveWindows(); host.showProject(g.primary.path, "chat"); } })).filter((x) => x.score > 0);
}
/* Every project, the one before this one first and then as they were last worked in; the one in front comes last. */
function switchItems(typed: string): Item[] {
  const st = store.get(), last = previousProject(), at = new Map<string, number>(), working = new Set<string>();
  for (const c of chats()) {
    if (c.busy) working.add(c.project);
    at.set(c.project, Math.max(at.get(c.project) || 0, c.updated));
  }
  return groupProjects(st.projects, st.machines).map((g, i) => {
    const has = (key: string | null) => key !== null && g.paths.includes(key), here = has(H.curProj), before = has(last);
    const when = Math.max(0, ...g.paths.map((p) => at.get(p) || 0)), busy = g.paths.some((p) => working.has(p));
    const sub = [here ? "You are here" : before ? "Last project" : "", g.where ? "On " + g.where : "", busy ? "Working" : when ? ago(when) : ""].filter(Boolean).join(" · ") || "Project";
    const item: Item = { key: "p:" + g.primary.path, group: "Projects", title: g.name, icon: <ProjectIcon game={isGame(g.primary)} icon={g.badge.icon} color={g.badge.bg} name={g.name} w={1.5} />, sub, keys: before ? labelOf("lastProject") : undefined, score: score(g.name, typed), say: g.name, go: () => { leaveWindows(); host.showProject(before ? last! : here ? H.curProj : g.primary.path, "chat"); } };
    return { item, rank: before ? 2 : here ? 0 : 1, when: busy ? Infinity : when, i };
  }).filter((x) => x.item.score > 0)
    .sort((a, b) => (typed ? b.item.score - a.item.score : 0) || b.rank - a.rank || (a.when === b.when ? a.i - b.i : b.when - a.when)).map((x) => x.item);
}

function build(mode: Mode, q: string, hits: Hit[]): { group: string; items: Item[] }[] {
  const typed = q.trim();
  if (mode === "keys") {
    const rows: Item[] = SHORTCUTS
      .map((s) => ({ key: "k:" + s.cmd, group: "Keyboard shortcuts", title: s.what, icon: I.keys, keys: label(s.keys), score: score(s.what, typed), go: () => (s.cmd === "jump" ? run("jump", 1) : run(s.cmd)) }))
      .concat(OLDER.map((o) => ({ key: "k:" + o.keys, group: "Keyboard shortcuts", title: o.what, icon: I.keys, keys: label(o.keys), score: score(o.what, typed), go: () => closePalette(true) })));
    return [{ group: "Keyboard shortcuts", items: rows.filter((r) => r.score > 0) }];
  }
  if (mode === "projects") return [{ group: "Projects", items: switchItems(typed) }];
  const said: Item[] = hits.slice(0, 10).map((h, i) => ({
    key: `m:${h.id}:${i}`, group: "In messages", title: h.where === "name" ? h.name : h.name || "Chat", icon: I.quote, score: 0,
    say: h.where === "name" ? h.name || "Chat" : undefined,
    sub: projName(h.project) + (h.updated ? " · " + ago(h.updated) : ""),
    said: h.where === "name" ? undefined : { who: h.role === "user" ? "You" : "Reply", text: h.snippet, more: h.more || undefined },
    go: () => { leaveWindows(); host.openChatById(h.id); if (h.where !== "name") findOpen(typed, { chat: h.id, near: h.snippet }); },
  }));
  if (mode === "messages") {
    if (!typed) return [];
    const named = chats().map((c) => chatItem(c, score(c.name, typed))).filter((x) => x.score > 0).sort((a, b) => b.score - a.score).slice(0, 5);
    return [{ group: "In messages", items: said }, { group: "Chats", items: named }];
  }
  if (!typed) return [{ group: "Actions", items: actions() }, { group: "Recent chats", items: chats().filter((c) => c.id !== H.current).slice(0, 12).map((c) => chatItem(c, 1)) }];
  const best = (xs: Item[]) => xs.sort((a, b) => b.score - a.score);
  const acts = actions().map((x: any) => ({ ...x, score: score(x.title, typed, x.also) })).filter((x) => x.score > 0);
  const named = chats().map((c) => chatItem(c, score(c.name, typed, projName(c.project)))).filter((x) => x.score > 0);
  const projs = projectItems(typed);
  const kept: Item[] = (((store.get().saved as any).archived || []) as any[]).map((c) => ({ key: "r:" + c.id, group: "Archived chats", title: "Archived: " + (c.name || "Chat"), icon: I.chat, say: c.name || "Chat", sub: `${projName(c.project || "")}${c.updated ? " · " + ago(c.updated) : ""} · Opens it and puts it back in the sidebar`, score: score(c.name || "", typed), go: () => { leaveWindows(); unarchive(c.id, true); } })).filter((x) => x.score > 0);
  const pages: Item[] = PAGES.map((p) => ({ key: "s:" + p.id, group: "Settings", title: p.name, icon: p.icon, sub: "Settings", score: score(p.name, typed, "settings"), go: () => openSetup(p.id) })).filter((x) => x.score > 0);
  const few = named.length ? 3 : 8;
  const groups = [
    { group: "Actions", items: best(acts).slice(0, few) }, { group: "Chats", items: best(named).slice(0, 20) },
    { group: "Projects", items: best(projs).slice(0, few) }, { group: "Settings", items: best(pages).slice(0, few) }, { group: "Archived chats", items: best(kept).slice(0, few) },
  ].filter((g) => g.items.length).sort((a, b) => b.items[0].score - a.items[0].score);
  return groups.concat(said.length ? [{ group: "In messages", items: said }] : []);
}

function Marked({ text, q }: { text: string; q: string }) {
  const m = q.trim() ? marks(text, q) : [];
  if (!m.length) return <>{text}</>;
  const out: (string | JSX.Element)[] = [];
  let at = 0;
  m.forEach(([a, b], i) => { if (a > at) out.push(text.slice(at, a)); out.push(<mark key={i}>{text.slice(a, b)}</mark>); at = b; });
  if (at < text.length) out.push(text.slice(at));
  return <>{out}</>;
}

const PLACE: Record<Mode, string> = { all: "Go to a chat, project, setting or action", messages: "Search every chat", keys: "Find a shortcut", projects: "Switch project" };
const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

export function PaletteBody({ drawer }: { drawer?: boolean }) {
  const st = pal.use(), projects = useStore((s) => s.projects), machines = useStore((s) => s.machines), saved = useStore((s) => s.saved), open = useStore((s) => s.chats);
  const [q, setQ] = useState(""), [at, setAt] = useState(0), [hits, setHits] = useState<Hit[]>([]), [looking, setLooking] = useState(false), [picked, setPicked] = useState<string | null>(null);
  const input = useRef<HTMLInputElement>(null), list = useRef<HTMLDivElement>(null), pill = useRef<HTMLDivElement>(null), chip = useRef<HTMLButtonElement>(null), asked = useRef(0);
  const slide = useSlide(list, pill, ".pal-row.on");

  useEffect(() => { if (!st.open) return; setQ(""); setAt(0); setHits([]); setLooking(false); setPicked(null); requestAnimationFrame(() => input.current?.focus()); }, [st.n]);
  useEffect(() => {
    const typed = q.trim();
    if (!st.open || st.mode === "keys" || st.mode === "projects" || typed.length < 2) { setHits([]); setLooking(false); return; }
    const n = ++asked.current; setLooking(true);
    const t = setTimeout(async () => {
      const exact = typed.includes('"');
      let r: any = null; try { r = await api((exact ? "/api/search?q=" : "/api/chats/search?q=") + encodeURIComponent(typed)); } catch {}
      if (n !== asked.current) return;
      const found: Hit[] = (Array.isArray(r?.results) ? r.results : []).map((x: any) => (exact ? x : {
        id: x.chatId, name: x.title, project: x.project || "", where: x.kind === "title" ? "name" : "message",
        role: x.role === "user" ? "user" : "assistant", snippet: x.snippet, more: x.more || null, updated: x.updated || 0,
      }));
      setHits(found.filter((h) => st.mode === "messages" || h.where !== "name"));
      setLooking(false);
    }, 160);
    return () => clearTimeout(t);
  }, [q, st.mode, st.open]);

  const last = useRef<{ group: string; items: Item[] }[]>([]);
  const groups = useMemo(() => (st.open ? build(st.mode, q, hits) : last.current), [st.open, st.mode, q, hits, projects, machines, saved, open]);
  last.current = groups;
  const flat = groups.flatMap((g) => g.items), sel = Math.min(at, Math.max(0, flat.length - 1));
  useEffect(() => { (list.current?.querySelector(".pal-row.on") as HTMLElement | null)?.scrollIntoView({ block: "nearest" }); }, [sel, groups]);
  useLayoutEffect(() => slide(true), [groups, st.n]);
  useLayoutEffect(() => slide(false), [sel]);
  const chipText = useRef("Every chat");
  if (st.mode !== "all") chipText.current = st.mode === "messages" ? "Every chat" : st.mode === "projects" ? "Projects" : "Shortcuts";
  useLayoutEffect(() => {
    const c = chip.current, t = c?.firstElementChild as HTMLElement | null;
    if (c && t) c.style.width = st.mode !== "all" ? t.offsetWidth + "px" : "0px";
  }, [st.mode, st.n]);
  if (!st.open && !drawer) return null;

  const move = (n: number) => { slide(false, n > sel ? 1 : -1); setAt(n); };
  const go = (it: Item | undefined) => {
    if (!it || !st.open || picked) return;
    if (it.key === "a:searchAll" || it.key === "a:keys" || it.key === "a:projects") { it.go(); return; }
    if (drawer && it.say && !still()) {
      setPicked(it.key); const tab = st.host;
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
    else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); if (!e.repeat) { if (st.mode !== "all" && !q) openPalette("all"); else closePalette(true); } }
    else if (e.key === "Backspace" && !q && st.mode !== "all") { e.preventDefault(); openPalette("all"); }
    else if (e.key === "Tab" && !e.ctrlKey) e.preventDefault();
  };
  let i = -1;
  const none = q.trim() && !flat.length && !looking, qq = q.replace(/"/g, "");
  return (
    <div class={"pal pal-" + st.mode + (drawer ? " in-drawer" : " boxed")} role="dialog" aria-modal={drawer ? undefined : "true"} aria-label={PLACE[st.mode]}>
      <div class="pal-in">
        {st.mode === "keys" ? I.keys : I.find}
        <button class={"pal-chip" + (st.mode !== "all" ? " on" : "")} ref={chip} tabIndex={-1} aria-hidden={st.mode === "all" ? "true" : undefined} title="Back to everything" onClick={() => openPalette("all")}><span>{chipText.current}</span></button>
        <input ref={input} value={q} aria-label={PLACE[st.mode]} placeholder={PLACE[st.mode]} spellcheck={false} autocomplete="off" role="combobox" aria-expanded="true" aria-controls="pal-list" readOnly={!st.open} aria-activedescendant={flat[sel] ? "pal-" + sel : undefined} onInput={(e) => { setQ((e.target as HTMLInputElement).value); setAt(0); }} onKeyDown={key} />
        {looking && <span class="pal-spin" aria-label="Looking in every chat" />}
        <kbd>{label("esc")}</kbd>
      </div>
      <div class="pal-list" id="pal-list" role="listbox" ref={list} data-fit>
        <div class={"pal-inner" + (picked ? " picking" : "")}>
          <div class="pal-hi slide-hi" ref={pill} aria-hidden="true" />
          {groups.map((g) => g.items.length > 0 && (
            <div class="pal-group" role="group" aria-label={g.group} key={g.group}><h6>{g.group}</h6>
              {g.items.map((it) => {
                const me = ++i, s = it.said;
                return (
                  <button type="button" class={"pal-row" + (me === sel ? " on" : "") + (picked === it.key ? " chosen" : "") + (s?.more ? " opens" : "")} id={"pal-" + me} role="option" aria-selected={me === sel ? "true" : "false"} tabIndex={-1} key={it.key} onMouseMove={(ev) => { if (pointerMoved(ev) && me !== sel) move(me); }} onClick={() => go(it)}>
                    <span class={"pal-ico g-" + g.group.split(" ")[0].toLowerCase()}>{it.icon}</span>
                    <span class="pal-txt"><b><Marked text={it.title} q={q} /></b>
                      {s ? (s.more ? <span class="pal-said-x"><small class="pal-said one"><i>{s.who}:</i> <Marked text={s.text} q={qq} /></small><small class="pal-said full"><span><i>{s.who}:</i> <Marked text={s.more} q={qq} /></span><em>Opens the chat at this message</em></small></span>
                        : <small class="pal-said"><i>{s.who}:</i> <Marked text={s.text} q={qq} /></small>) : it.sub && <small>{it.sub}</small>}
                    </span>
                    {s && <span class="pal-where">{it.sub}</span>}{it.keys && <kbd>{it.keys}</kbd>}
                  </button>
                );
              })}
            </div>
          ))}
          {none && <p class="pal-none">{st.mode === "keys" ? "No shortcut by that name" : st.mode === "projects" ? "No project by that name" : "Nothing found. Words in quotes are found exactly as written."}</p>}
          {st.mode === "messages" && !q.trim() && <p class="pal-none">Type words said in any chat, yours or the AI's. Put words in "quotes" to find them exactly.</p>}
        </div>
      </div>
      <div class="pal-foot">
        <span><kbd>↑</kbd><kbd>↓</kbd> to move</span><span><kbd>↵</kbd> to open</span>
        {st.mode === "all" && <><span class="grow" /><button class="linkish" onClick={() => openPalette("keys")}>All shortcuts <kbd>{labelOf("keys")}</kbd></button></>}
      </div>
    </div>
  );
}
palView.Body = PaletteBody;

export function Palette() {
  const st = pal.use();
  useEffect(() => { if (st.open && st.host) { findClose(); changesClose(); head.closeConv(); } }, [st.n]);
  if (!st.open || st.host) return null;
  return <div class="pal-wrap" onMouseDown={(e) => { if (e.target === e.currentTarget) closePalette(true); }}><PaletteBody /></div>;
}
