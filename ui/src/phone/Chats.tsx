/* The first tab: every chat, the working ones on top. */
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { cell, store, useStore } from "../store";
import { host } from "../host";
import { remember, remembered } from "../saved";
import { groupProjects, type ProjectGroup } from "../sidebar/ProjectBar";
import { ALL_PROJECTS } from "../sidebar/scope";
import { rowsOf, type Row, type ThreadCardRow } from "../sidebar/model";
import { redraw } from "../sidebar/fold";
import { secOpen, setSecOpen, settledAll, settling } from "../sidebar/org";
import { ProjectBadgeMark } from "../ui/projectIcon";
import { noSlash, valOf } from "../util";
import { ChatRow, fullName, lineOf } from "./ChatRow";
import { RowSheet, rowSheet } from "./RowSheet";
import { Line, Lines, Sheet } from "./Sheet";
import { ChatsIcon, FoldersIcon, PlusIcon, SearchIcon } from "./icons";
import { UpdateLine } from "./SettingsTab";

const KEY = "ph-scope";
const scopeCell = cell<string>(remembered(KEY) || ALL_PROJECTS);
const pickScope = (k: string) => { scopeCell.set(k); remember(KEY, k === ALL_PROJECTS ? null : k); };
const picking = cell(false);

/* The same row object as last time when nothing in it changed, so only changed rows are drawn again. */
const seen = new Map<string, { key: string; r: ThreadCardRow }>();
function same(r: ThreadCardRow): ThreadCardRow {
  const key = JSON.stringify(r), was = seen.get(r.id);
  if (was?.key === key) return was.r;
  seen.set(r.id, { key, r }); return r;
}

export type Section = { id: string; label: string; n: number; open: boolean; cards: ThreadCardRow[]; more: number };
const LABEL: Record<string, string> = { active: "Recent" };
const ORDER = ["working", "pinned", "active", "snoozed", "settled"];

/** The chats of one project (its group's key) or of all, sorted into sections as the desktop's sidebar sorts them. */
export function useSections(scope: string, query = ""): Section[] {
  const chats = useStore("chats"), projects = useStore("projects"), review = useStore("review"), reviewDone = useStore("reviewDone");
  const saved = useStore("saved"), teams = useStore("teams"), ais = useStore("ais"), machines = useStore("machines"), here = useStore("here");
  const nav = useStore("nav"), defaultAi = useStore((s) => s.status?.ai?.default || "claude");
  const fold = redraw.use(), gone = settling.use();
  useEffect(() => { const t = setInterval(() => redraw.poke(), 30000); return () => clearInterval(t); }, []);
  /* no chat is "in front" of a list that fills the screen */
  const rows = rowsOf({ nav: { ...nav, chat: null, view: "list" }, chats, projects, review, reviewDone, saved, teams, ais, machines, here, defaultAi, scope, query });
  void fold; void gone;
  const out: Section[] = [];
  const cardsIn = (list: Row[]): ThreadCardRow[] => list.flatMap((r) => (r.t === "card" ? [same(r)] : r.t === "box" && r.key.startsWith("g:") ? cardsIn(r.rows) : []));
  for (const r of rows) {
    if (r.t === "sec" && !r.grp) out.push({ id: r.id, label: LABEL[r.id] || r.label, n: r.n, open: r.open, cards: [], more: 0 });
    else if (r.t === "box" && out.length) { const s = out[out.length - 1]; s.cards = cardsIn(r.rows); const few = r.rows.find((x) => x.t === "few"); s.more = few?.t === "few" ? few.n : 0; }
  }
  return out.sort((a, b) => ORDER.indexOf(a.id) - ORDER.indexOf(b.id));
}

const act = (r: ThreadCardRow) => rowSheet.set(r.id);
export function SectionList({ list, slim, bare }: { list: Section[]; slim?: boolean; bare?: boolean }) {
  return <>{list.map((s) => (
    <section class="ph-sec" key={s.id}>
      {!(bare && list.length === 1) && <button type="button" class="ph-sec-h" aria-expanded={s.open} onClick={() => { setSecOpen(s.id, !s.open); redraw.poke(); }}>
        <span>{s.label}</span>{(!s.open || s.id === "settled") && <em>{s.n}</em>}
        <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 4.2 6 7.8l3.5-3.6" /></svg>
      </button>}
      {s.open && s.cards.map((r) => <ChatRow key={r.id} r={r} name={fullName(r.id, r.name)} said={lineOf(r)} act={act} plainRow={slim} />)}
      {s.open && s.more > 0 && <button type="button" class="ph-all" onClick={() => { settledAll.on = true; redraw.poke(); }}>Show {s.more} earlier</button>}
    </section>
  ))}</>;
}

/** Projects by when something last happened in them. */
export function useGroups(): (ProjectGroup & { chats: number; working: number; at: number })[] {
  const projects = useStore("projects"), machines = useStore("machines"), chats = useStore("chats"), saved = useStore("saved");
  return useMemo(() => {
    const times = new Map<string, number>(), count = new Map<string, number>(), busy = new Map<string, number>();
    const seenId = new Set<string>();
    for (const c of (saved.chats || []) as any[]) {
      if (c.parent || !c.project) continue;
      const k = noSlash(c.project); seenId.add(c.id);
      count.set(k, (count.get(k) || 0) + 1); times.set(k, Math.max(times.get(k) || 0, c.updated || 0));
    }
    for (const c of chats) {
      if (c.helper || c.persistent || !c.started || !c.project) continue;
      const k = noSlash(c.project), born = Number(/^(?:.*~)?c(\d{10})/.exec(c.id)?.[1]) || 0;
      if (!seenId.has(c.id)) count.set(k, (count.get(k) || 0) + 1);
      if (c.busy) busy.set(k, (busy.get(k) || 0) + 1);
      times.set(k, Math.max(times.get(k) || 0, born, c.busy ? Date.now() / 1000 : 0));
    }
    const sum = (m: Map<string, number>, paths: string[]) => paths.reduce((n, p) => n + (m.get(noSlash(p)) || 0), 0);
    return groupProjects(projects, machines).map((g) => ({ ...g, chats: sum(count, g.paths), working: sum(busy, g.paths), at: Math.max(0, ...g.paths.map((p) => times.get(noSlash(p)) || 0)) }))
      .sort((a, b) => b.at - a.at);
  }, [projects, machines, chats, saved]);
}

/** The round button beside the tabs. In one project it starts there; with all of them in view it asks which. */
export function newChat() {
  const groups = groupProjects(store.get().projects, store.get().machines), g = groups.find((x) => x.key === scopeCell.get());
  if (g) host.newChat(g.primary.path); else if (!groups.length) host.showNewProject(); else picking.set(true);
}
export function PickProject() {
  const open = picking.use(), groups = useGroups();
  const go = (f: () => void) => { picking.set(false); f(); };
  return (
    <Sheet open={open} onClose={() => picking.set(false)} title="New chat in">
      <Lines>{groups.map((g) => <Line key={g.key} icon={<ProjectBadgeMark badge={g.badge} size="lg" />} name={g.name} hint={g.where || undefined} onClick={() => go(() => host.newChat(g.primary.path))} />)}</Lines>
      <Lines>
        <Line icon={ChatsIcon} name="No project" onClick={() => go(() => host.newChat(""))} />
        <Line icon={PlusIcon} name="New project" onClick={() => go(() => host.showNewProject())} />
      </Lines>
    </Sheet>
  );
}

export function ChatsTab() {
  const wanted = scopeCell.use(), groups = useGroups(), [q, setQ] = useState<string | null>(null), box = useRef<HTMLInputElement>(null);
  const scope = groups.some((g) => g.key === wanted) ? wanted : ALL_PROJECTS;
  const list = useSections(scope, q || ""), here = groups.find((g) => g.key === scope), looking = q !== null;
  useEffect(() => { if (looking) box.current?.focus(); }, [looking]);
  return <>
    <header class="ph-head">
      {looking ? <>
        <label class="ph-find">{SearchIcon}<input ref={box} type="search" value={q!} placeholder="Search chats" aria-label="Search chats" enterkeyhint="search" autocomplete="off" onInput={(e) => setQ(valOf(e))} /></label>
        <button type="button" class="ph-text" onClick={() => setQ(null)}>Cancel</button>
      </> : <>
        <h1>Chats</h1>
        <button type="button" class="ph-ico" aria-label="Search chats" onClick={() => setQ("")}>{SearchIcon}</button>
      </>}
    </header>
    {groups.length > 1 && (
      <div class="ph-chips" role="group" aria-label="Show chats from">
        <button type="button" class="ph-chip" aria-pressed={scope === ALL_PROJECTS} onClick={() => pickScope(ALL_PROJECTS)}>All</button>
        {groups.map((g) => <button type="button" key={g.key} class="ph-chip" aria-pressed={scope === g.key} onClick={() => pickScope(scope === g.key ? ALL_PROJECTS : g.key)}><ProjectBadgeMark badge={g.badge} /><span>{g.name}</span></button>)}
      </div>
    )}
    <div class="ph-scroll">
      <UpdateLine />
      {list.length ? <SectionList list={list} />
        : <div class="ph-none">{q ? <p>No chats match “{q}”.</p>
          : !groups.length ? <><span aria-hidden="true">{FoldersIcon}</span><p>Chats live in projects. Make one to start.</p><button type="button" class="ph-btn" onClick={() => host.showNewProject()}>New project</button></>
          : <><span aria-hidden="true">{ChatsIcon}</span><p>{here ? `No chats in ${here.name} yet.` : "No chats yet."}</p><button type="button" class="ph-btn" onClick={newChat}>New chat</button></>}</div>}
    </div>
    <RowSheet /><PickProject />
  </>;
}

