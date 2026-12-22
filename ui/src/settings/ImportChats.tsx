/* Settings, Import chats: the chats other AI apps keep on this computer, or in an export file, brought into fridae.
   An app is a row that says how many chats it has. It opens in place, in the order a person decides: search and a tab for
   each folder, two chats and a line that opens the rest, where they go, and last the one button beside what it will do. */
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { cell, useStore } from "../store";
import { host } from "../host";
import { ago, post } from "../util";
import { AiLogo } from "../ui/AiLogo";
import { Coffee } from "../ui/Coffee";
import { FoldList } from "../ui/FoldList";
import { Group } from "../ui/Group";
import { Check } from "../ui/icons";
import { Grow, MorphPane } from "../ui/MorphPane";
import { Segmented } from "../ui/Segmented";
import { SettingsRow } from "../ui/SettingsRow";
import { SlideTabs } from "../ui/SlideTabs";
import { Press } from "../ui/controls";
import { SearchBar } from "../sidebar/SearchBar";
import { closeSetup } from "../windows";
import { machineOf } from "../remote/route";
import { Fold } from "./Fold";
import { again, broke, button, ended, fresh, hint, landed, newest, opened, outcome, placeOf, plainly, plural, seen, tabsOf, type Job, type Listed, type Look, type Place, type Row, type Source } from "./importJob";

const URL = "/api/chat-import", FILE = "export";
const PLACES: [Place, string][] = [["own", "Project per folder"], ["one", "One project"], ["none", "No project"]];

/* Kept while the page is away, so coming back shows what it knew at once and looks again behind it. */
type Page = { sources: Source[] | null; why: string; looks: Record<string, Look>; job: Job | null };
const page = cell<Page>({ sources: null, why: "", looks: {}, job: null });
const put = (p: Partial<Page>) => page.set({ ...page.get(), ...p });
const putLook = (id: string, l: Look) => put({ looks: { ...page.get().looks, [id]: l } });

async function look(id: string, body: Record<string, unknown> = { action: "scan" }) {
  const was = page.get().looks[id] || {};
  putLook(id, { list: was.list, busy: true });
  const r = await post(URL, { source: id, file: was.list?.file, ...body });
  putLook(id, landed(was, r, body.action === "pick"));
}
/* What the last file brought over is old news once there is another. */
async function choose() {
  const was = page.get().looks[FILE] || {};
  await look(FILE, { action: "pick" });
  const { looks, job } = page.get(), now = looks[FILE];
  if (job?.source === FILE && !job.running && (now.list !== was.list || now.error !== was.error)) put({ job: null });
}
/* An import that ended before this page was opened is old news. */
const take = (job?: Job) => { if (job && (job.running || page.get().job)) put({ job }); };

/* One reading of the apps at a time. Asked for again meanwhile, it runs once more after this one, so nothing is missed. */
let now: Promise<void> | null = null, next: Promise<void> | null = null;
function read(but = ""): Promise<void> {
  if (now) return (next ||= now.then(() => { next = null; return read(); }));
  const all = (page.get().sources || []).filter((s) => s.there && s.id !== but).map((s) => look(s.id));
  return (now = Promise.all(all).then(() => { now = null; }));
}
/* The end of an import. The app it ran for is read before the page hears of it, so its list never comes back with chats
   that went over. The others follow by themselves: T3 Code's chats are Claude's and Codex's too. A file this page no longer
   knows, because it was loaded again meanwhile, has nothing to read. */
async function finish(job: Job) {
  if (job.source !== FILE || page.get().looks[FILE]?.list) await look(job.source);
  take(job);
  void read(job.source);
}
async function begin() {
  const r = await post(URL, { action: "status" }), job = r?.job as Job | undefined;
  put(opened(r));
  if (job && !job.running && page.get().job?.running) return finish(job);
  take(job);
  await read();
}
async function follow() {
  const r = await post(URL, { action: "status" });
  if (!r?.job || !page.get().job?.running) return;
  if (r.job.running) take(r.job); else await finish(r.job);
}

function Chat({ r, i, on, where, onTick }: { r: Row; i: number; on: boolean; where: string; onTick(e: MouseEvent): void }) {
  return (
    <li style={{ "--i": Math.min(i, 6) }}>
      <button type="button" class="im-row" role="checkbox" aria-checked={on ? "true" : "false"} title={[r.origin, r.folder].filter(Boolean).join(" · ")} onClick={onTick}>
        <span class="sh-box" aria-hidden="true">{on && Check}</span><b>{r.name}</b><small>{where}</small>
      </button>
    </li>
  );
}

function Said({ job, list }: { job: Job; list?: Listed }) {
  const n = job.chats.length, lost = job.failed, why = broke(job);
  return <>
    {(n > 0 || !lost.length) && <div class="im-said" role="status">
      <p>{ended(job)}</p>
      {n > 0 && <button type="button" class="pill sm" onClick={() => { closeSetup(); host.openChatById(newest(job, list)); }}>{n === 1 ? "Open" : "Open latest"}</button>}
    </div>}
    {lost.length > 0 && <Coffee icon="chat" title={why ? "The import didn’t finish" : `${plural(lost.length, "chat")} didn’t come over`}
      body={why ? plainly(why) : again(n, lost.length)} raw={why && lost.length === 1 ? why : lost.map((f) => `${f.name}: ${f.error}`).join("\n")} />}
  </>;
}

function Chats({ id }: { id: string }) {
  const { looks, job } = page.use(), k = looks[id], list = k?.list, mine = job?.source === id ? job : null;
  const projects = useStore((s) => s.projects).filter((p) => !machineOf(p.path));
  const [query, setQuery] = useState(""), [tab, setTab] = useState("all"), [picked, setPicked] = useState<Set<string>>(new Set()), last = useRef("");
  const [wish, setWish] = useState<Place>("own"), [one, setOne] = useState(""), [error, setError] = useState("");
  const rows = useMemo(() => fresh(list), [list]), folders = list?.folders || [], tabs = useMemo(() => tabsOf(rows, folders), [rows]);
  const at = tabs.some((t) => t.id === tab) ? tab : "all", shown = useMemo(() => seen(rows, folders, tabs, at, query), [rows, tabs, at, query]);
  const ticked = rows.filter((r) => picked.has(r.id)), chosen = ticked.length ? ticked : shown;
  // (two ticks in plain sight need no button to undo them, unless more are ticked than the list shows now)
  const untick = ticked.length > 0 && (shown.length > 2 || shown.filter((r) => picked.has(r.id)).length < ticked.length);

  const own = folders.some((f) => f.path && f.there), target = projects.find((p) => p.path === one);
  const places = PLACES.filter(([p]) => (p !== "own" || own) && (p !== "one" || projects.length)), place = placeOf(wish, own, !!target);
  // (kept by its path from the moment it is on screen: the list of projects can change while someone is choosing)
  const putIn = (p: Place) => { setWish(p); setError(""); if (p === "one" && !target) setOne(projects[0].path); };
  const other = !!job?.running && !mine, says = other ? "Another import is running." : chosen.length && places.length > 1 ? outcome(chosen, folders, place, target?.name || target?.path) : "";
  const folderOf = (r: Row) => folders.find((f) => f.path === r.folder)?.name || "";

  // another file has nothing to do with what was searched and ticked in the last one
  useLayoutEffect(() => { setQuery(""); setTab("all"); setPicked(new Set()); setError(""); }, [list?.file]);

  const tick = (e: MouseEvent, r: Row) => {
    const next = new Set(picked), on = !next.has(r.id), a = shown.findIndex((x) => x.id === last.current), b = shown.indexOf(r);
    const span = e.shiftKey && a >= 0 ? shown.slice(Math.min(a, b), Math.max(a, b) + 1) : [r];
    for (const x of span) if (on) next.add(x.id); else next.delete(x.id);
    last.current = r.id; setPicked(next);
  };
  /* Down from the search goes into the list, and up from its first chat goes back. */
  const arrows = (e: KeyboardEvent) => {
    const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (!step) return;
    const all = [...(e.currentTarget as HTMLElement).closest(".im-pane")!.querySelectorAll<HTMLElement>(".sb-search input, .im-row")], i = all.indexOf(e.target as HTMLElement), to = i < 0 ? undefined : all[i + step];
    if (to) { e.preventDefault(); to.focus(); }
  };
  const go = async () => {
    setError("");
    const to = place === "one" ? target!.path : place;
    const r = await post(URL, { action: "import", source: id, file: list?.file, ids: chosen.map((c) => c.id), places: Object.fromEntries(chosen.map((c) => [c.folder, to])) });
    if (!r?.ok) { setError(r?.error || "The import didn’t start. Try again."); return; }
    put({ job: r.job }); setPicked(new Set()); setQuery("");
  };

  const phase = mine?.running ? "run" : rows.length ? "pick" : k?.error ? "error" : list || (id === FILE && !k?.busy) ? "none" : "look";
  return (
    <MorphPane k={phase + at} flow={query + (untick ? "|" : "")} cls="im-pane" role="group">
      {mine && !mine.running && <div data-k="said"><Said job={mine} list={list} /></div>}
      {phase === "look" && <p class="sub" data-k="look">Looking for chats…</p>}
      {phase === "error" && <div data-k="error">{id === FILE
        ? <Coffee icon="find" title="Nothing to import from that file" body={plainly(k!.error!)} raw={k!.error} />
        : <Coffee icon="chat" title="These chats couldn’t be read" body="Check the details before trying again." raw={k!.error}><button type="button" onClick={() => look(id)}>Try again</button></Coffee>}</div>}
      {phase === "run" && <div class="im-run" data-k="run">
        <div class="eng-bar" role="progressbar" aria-label="Importing chats" aria-valuemin={0} aria-valuemax={mine!.total} aria-valuenow={mine!.done}><i style={{ width: `${(100 * mine!.done) / (mine!.total || 1)}%` }}></i></div>
        <Press cls="pill sm" onPress={() => post(URL, { action: "stop" })}>Stop</Press>
      </div>}
      {phase === "pick" && <>
        <div class="mem-top" data-k="find" onKeyDown={arrows}>
          <div class="sb-morph"><SearchBar label="Search chats" placeholder="Search chats" value={query} onValue={setQuery} /></div>
          {tabs.length > 0 && <SlideTabs cls="compact mem-kinds" label="Folders" value={at} onChange={setTab} items={tabs} />}
        </div>
        <div class="im-chats" data-k="chats">
          <FoldList k={at} flow={query} items={shown} cls="im-list" onKeyDown={arrows}
            row={(r, i) => <Chat key={r.id} r={r} i={i} on={picked.has(r.id)} where={[at === "all" || at === "rest" ? folderOf(r) : "", r.updated > 0 ? ago(r.updated) : ""].filter(Boolean).join(" · ")} onTick={(e) => tick(e, r)} />}
            end={untick && <button type="button" class="linkish mem-more-btn im-untick" onClick={() => setPicked(new Set())}>Untick all</button>} />
          {!shown.length && <p class="mem-empty">No chats match that search.</p>}
        </div>
        {places.length > 1 && <SettingsRow cls="im-to" title={<span id={"im-to-" + id}>Put them in</span>}
          ctl={<Segmented labelledBy={"im-to-" + id} value={place} onPick={putIn} options={places.map(([value, label]) => ({ value, label }))} />}
          after={<Grow open={place === "one"}><SlideTabs cls="compact" label="Project" value={target?.path || null} onChange={(p) => { setOne(p); setError(""); }} items={projects.map((p) => ({ id: p.path, label: p.name || p.path, title: p.path }))} /></Grow>} />}
        <div class="im-go" data-k="go">
          <p>{says}</p>
          <Press cls="pill main" disabled={!chosen.length || other} onPress={go}>{button(ticked.length, shown.length)}</Press>
        </div>
        {error && <p class="coffee-inline" role="alert" data-k="error">{error}</p>}
      </>}
    </MorphPane>
  );
}

function App({ s }: { s: Source }) {
  const { looks, job } = page.use(), k = looks[s.id], mine = job?.source === s.id ? job : null, says = hint(k, mine);
  const title = <>{s.id === "t3" ? <span class="ai-logo im-t3" aria-hidden="true">T3</span> : <AiLogo ai={s.id} size={18} />}{s.name}</>;
  const still = !!k?.list && !fresh(k.list).length && !mine;
  return <Fold id={"set-import-" + s.id} cls={"im-app" + (still ? " im-still" : "")} still={still} title={title} hint={says}><Chats id={s.id} /></Fold>;
}

function FromFile() {
  const { looks, job } = page.use(), k = looks[FILE], mine = job?.source === FILE ? job : null, list = k?.list;
  return (
    <Group title="From a file">
      <SettingsRow id="set-import-export" title="ChatGPT or Claude export"
        desc={list || mine?.running ? `${list?.file_name || "Your export"} · ${hint(k, mine)}` : "For chats on chatgpt.com and claude.ai. Export your data there, then choose the .zip you get."}
        ctl={<Press cls="pill" disabled={!!mine?.running} onPress={choose}>{k?.busy && !list ? "Looking…" : list ? "Choose another" : "Choose file"}</Press>}
        after={<Grow open={fresh(list).length > 0 || !!k?.error || !!mine} cls="im-file"><Chats id={FILE} /></Grow>} />
    </Group>
  );
}

const several = (all: string[]) => all.join(", ").replace(/, ([^,]*)$/, " and $1");

export function ImportChats({ onReady }: { onReady?: () => void }) {
  const { sources, why, job } = page.use(), running = !!job?.running, web = useStore((s) => !!s.status.web_mode);
  useEffect(() => { void begin(); return () => { if (!page.get().job?.running) put({ job: null }); }; }, []);
  useLayoutEffect(() => { if (sources) onReady?.(); }, [!!sources]);
  useEffect(() => {
    if (!running) return;
    // (asked again only after the answer: at the end it looks through the app's chats once more, and that can take a while)
    let t = 0, gone = false;
    const next = () => { t = setTimeout(async () => { await follow(); if (!gone) next(); }, 400) as unknown as number; };
    next();
    return () => { gone = true; clearTimeout(t); };
  }, [running]);
  if (why) return <Group id="set-import-chats" title="This computer"><SettingsRow title="Import chats" desc={why} /></Group>;
  if (!sources) return null;
  const here = sources.filter((s) => s.there), gone = sources.filter((s) => !s.there).map((s) => s.name);
  return <>
    <Group id="set-import-chats" title="This computer" bare>
      <div class="sg">
        {here.map((s) => <App key={s.id} s={s} />)}
        {!here.length && <SettingsRow title="No other AI apps found" desc={`fridae looks for ${several(gone)}.`} />}
      </div>
      {here.length > 0 && gone.length > 0 && <p class="st-note">Also reads {several(gone)} when {gone.length === 1 ? "it is" : "they are"} on this computer.</p>}
    </Group>
    {!web && <FromFile />}
  </>;
}
