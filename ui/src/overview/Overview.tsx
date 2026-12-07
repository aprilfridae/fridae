/* Overview screen: 3D Chats graph, 3D Knowledge map, or What Fridae knows view, plus pull-down status bar. */
import { useEffect, useMemo, useRef } from "preact/hooks";
import { api } from "../api";
import { store, useStore, type State } from "../store";
import { runActive } from "../review/model";
import { skillsWaiting } from "../settings/skills-data";
import { projState } from "../sidebar/model";
import { groupProjects } from "../sidebar/ProjectBar";
import { openSetup } from "../windows";
import { attach, tick, watch } from "./graph";
import { ovMode } from "./mode";
import { Knowledge, NoteFind, noteFind, noteFindClose, useNoteMap } from "./Knowledge";
import { AboutYou } from "../settings/AboutYou";
import { useHeadlessServers } from "../agents/servers";
import { PullBar } from "../chat/PullBar";
import { H } from "../chat/host";
import { host } from "../host";
import "./overview.css";

const plural = (n: number, one: string, many: string) => n + (n === 1 ? one : many);

function totals(s: State) {
  if (s.nav.view !== "all") return "";
  const groups = groupProjects(s.projects, s.machines);
  const st = groups.map((g) => {
    let n = 0, working = false, activeRun = false;
    for (const p of g.paths) { const ps = projState(s, p); n += ps.n; if (ps.working) working = true; if (runActive((s.review[p] as any)?.run)) activeRun = true; }
    return { n, working, activeRun };
  });
  const going = st.filter((x) => x.n || x.working || x.activeRun).length, working = s.chats.filter((p) => p.busy).length, wait = st.reduce((n, x) => n + x.n, 0);
  return [!groups.length ? "No projects yet" : going ? plural(going, " project at work", " projects at work") : "Nothing going",
    working ? plural(working, " agent working", " agents working") : "", wait ? plural(wait, " thing waits for you", " things wait for you") : ""].filter(Boolean).join(" · ");
}

function projects(s: State) {
  if (s.nav.view !== "all") return [];
  return groupProjects(s.projects, s.machines).map((g) => {
    let busy = 0, n = 0, run = "", why = "", openPath = g.primary.path, anyGoing = false, foundActive = false;
    for (const path of g.paths) {
      const st = projState(s, path), r: any = s.review[path] || {}, pBusy = s.chats.filter((p) => p.busy && p.project === path).length;
      busy += pBusy; n += st.n;
      const going = runActive(r.run), rs = going && H.runState ? H.runState(r, r.run) : null;
      if (going) anyGoing = true;
      if ((going || pBusy > 0) && !foundActive) { foundActive = true; openPath = path; }
      if (!run && rs) { [run, why] = rs; }
    }
    return { key: g.key, path: openPath, name: g.name, busy, n, run, why, live: !!(busy || n || anyGoing) };
  }).sort((a, b) => +b.live - +a.live);
}

function OvBar() {
  const nf = noteFind.use().open && ovMode.use() === "knowledge" && useNoteMap();
  const text = useStore(totals), working = useStore((s) => s.nav.view === "all" && s.chats.some((p) => p.busy)), n = skillsWaiting.use(), last = useRef("");
  const view = useStore((s) => s.nav.view), proj = useStore((s) => s.projects), machines = useStore((s) => s.machines), chats = useStore((s) => s.chats), rev = useStore((s) => s.review);
  const list = useMemo(() => projects(store.get()), [view, proj, machines, chats, rev]);
  if (text) last.current = text;
  const stop = () => { for (const p of store.get().chats) if (p.busy) api("/api/stop", { agent: p.id }); };
  return (
    <PullBar keep="ovout" what="what is going" bar="ovbar" cls="ov-fold" drawer={nf ? { w: 660, h: "fit", most: 560, fill: true, dim: true, dismiss: noteFindClose, body: <NoteFind /> } : null}>
      <div class="ob-head">
        <p class="sub"><span id="ap-totals">{text || last.current}</span><span id="ap-sk" hidden={!n}> · <button class="linkish" id="ap-sk-go" title="Open Settings, Skills" onClick={() => openSetup("skills")}>{plural(n, " decision waits", " decisions wait")}</button></span></p>
        <button class="pill sm" id="ap-stop-all" hidden={!working} onClick={stop}>Stop everything</button>
      </div>
      {list.length > 0 && <ul class="fold-pills" aria-label="Every project">
        {list.map((x) => <li key={x.key}><button class={"fp" + (x.live ? " live" : "")} title={"Open " + x.name + (x.why ? ". " + x.why : "")} onClick={() => host.showProject(x.path)}>{x.name}</button></li>)}
      </ul>}
    </PullBar>
  );
}

function Key({ mode }: { mode: string }) {
  const ref = useRef<HTMLDetailsElement>(null);
  useEffect(() => {
    const esc = (ev: KeyboardEvent) => { const k = ref.current; if (k && ev.key === "Escape" && k.open) { const inside = k.contains(document.activeElement); k.open = false; if (inside) k.querySelector("summary")!.focus(); } };
    const away = (ev: MouseEvent) => { const k = ref.current; if (k && k.open && !k.contains(ev.target as Node)) k.open = false; };
    document.addEventListener("keydown", esc); document.addEventListener("mousedown", away);
    return () => { document.removeEventListener("keydown", esc); document.removeEventListener("mousedown", away); };
  }, []);
  const what = mode === "knowledge" ? "What the map shows" : "What the graph shows";
  return (
    <details class="o-key" id="o-key" ref={ref}><summary aria-label={what} title={what}>?</summary>
      {mode === "knowledge"
        ? <p id="o-key-text">Each point is a note: a guide, one of your notes or a game's. A line joins two notes that link to each other.<br />The colour is the note's group; the more links a note has, the bigger it is.<br />A small ring: a note or skill Fridae made. Half bright: a skill nobody has used lately.<br />Point at a note to see its name and its neighbours. Click it to read it.<br />Drag to turn, scroll to zoom, double-click to fit.</p>
        : <p id="o-key-text">Big dot: a project. Dot: a chat, in its project's colour. Small pale dot: an expert, tied to its Lead.<br />Bright and pulsing: working. Dim: saved.<br />A faint expert is parked; a ring means its work is being checked.<br />Click a project or a chat to open it.<br />Drag to turn, scroll to zoom, double-click to fit.</p>}
    </details>
  );
}

function Graph() {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const letGo = attach(box.current!);
    const pick = () => { const s = store.get(); return [s.chats, s.steps, s.saved, s.projects, s.review, s.teams, s.nav.chat, s.scale]; };
    let shownNow = store.get().nav.view === "all", had = pick();
    const off = store.subscribe(() => {
      const s = store.get(), now = pick(), nxt = s.nav.view === "all";
      if (nxt !== shownNow) { shownNow = nxt; had = now; watch(); }
      else if (shownNow && now.some((v, i) => v !== had[i])) { had = now; tick(); }
    });
    return () => { off(); letGo(); };
  }, []);
  return <div class="g3" id="o-canvas" ref={box} role="img" aria-label="Graph of every project, its chats and the experts at work" aria-describedby="o-key-text"></div>;
}

export function Overview() {
  const mode = ovMode.use(), { primary } = useHeadlessServers();
  if (mode === "about") return (
    <div class="ov"><div class="ov-about-wrap" id="ov-about-view"><div class="ov-about-inner">
      <header class="ov-about-head"><div><h1>What Fridae knows</h1><p class="sub">Personal context shared across your chats and agents.</p></div></header>
      <div class="ov-about-col"><AboutYou machine={primary ? primary.id : ""} /></div>
    </div></div></div>
  );
  return (
    <div class="ov"><div class="o-graph">
      {mode === "knowledge" ? <Knowledge key="k" /> : <Graph key="g" />}
      <Key mode={mode} /><OvBar />
    </div></div>
  );
}
