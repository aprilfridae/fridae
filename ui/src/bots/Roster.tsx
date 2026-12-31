/* The Bots page's list, in the sidebar's place: the master, then the server's Bots, then the leads of projects that are elsewhere.
   Each has its crew under it. */
import { useEffect, useRef, useState } from "preact/hooks";
import { store, useStore } from "../store";
import { bots, canBots } from "../settings/bots";
import { due, managerOf, managers, managersReady, projectName, type Manager } from "../manager/model";
import { newBot } from "../manager/NewBot";
import { kindFor, makeBot } from "../manager/place";
import { heading, servers } from "../manager/servers";
import { host } from "../host";
import { machineOf, nameOf } from "../remote/route";
import { draftMarks } from "../chat/draftMarks";
import { Stars } from "../chat/Twinkle";
import { BotFace } from "../ui/BotFace";
import { stroke } from "../ui/icons";
import { ProjectBadgeMark } from "../ui/projectIcon";
import { useNavSlide } from "../ui/slide";
import { redraw } from "../sidebar/fold";
import { rowsOf, type Row } from "../sidebar/model";
import { closeMenu, openRowMenu } from "../sidebar/ProjectMenu";
import { groupProjects } from "../sidebar/ProjectBar";
import { ALL_PROJECTS } from "../sidebar/scope";
import { drawRow } from "../sidebar/List";
import { halt } from "../util";
import { loadMaster, master, masterLine, openMaster, teams } from "./page";
import "./bots.css";

const Plus = stroke(12, 12, 1.5, "M6 2.5v7M2.5 6h7");

function Master() {
  const x = master.use(), chat = useStore((s) => s.chats.find((c) => c.id === x.chat)), on = useStore((s) => s.nav.view === "chat" && !!x.chat && s.nav.chat === x.chat);
  if (x.there === false) return null;
  const off = x.there === null && !!x.m, line = off ? { words: "Its server can't be reached", needs: false } : masterLine(x, chat);
  return (
    <button type="button" class={"s-row t3-card bot bt-master" + (on ? " on" : "")} aria-current={on ? "page" : undefined} title="It knows every project, and passes your work to whoever it belongs to." onClick={() => void openMaster()}>
      <BotFace size={40} mood={line.needs ? "needs" : chat?.busy ? "busy" : "calm"} />
      <div class="t3-top"><span class="t3-title">Master Bot</span><span class="t3-meta">{chat?.asking && !on ? <span class="t3-needs">Needs you</span> : chat?.busy ? <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span> : null}</span></div>
      <div class="t3-bot"><span class="t3-proj-name">{line.words}</span></div>
    </button>
  );
}

/** A project that is only chats: its Bot or lead was deleted, or the user makes them by hand. */
function Alone({ path, name, badge }: { path: string; name: string; badge: any }) {
  const [busy, setBusy] = useState(false), kind = kindFor(path);
  const add = async () => {
    if (busy) return;
    setBusy(true);
    const r = await makeBot(path, { action: "on" });
    setBusy(false);
    if (r.chat) host.openChatById(r.chat); else host.sayTop(r.error || `The ${kind} could not be added.`);
  };
  return <li><ProjectBadgeMark badge={badge} size="sm" /><span title={name}>{name}</span><button type="button" disabled={busy} aria-label={`Add a ${kind} for ${name}`} onClick={() => void add()}>{busy ? "Adding…" : "Add " + kind}</button></li>;
}

export function Roster() {
  const nav = useStore("nav"), chats = useStore("chats"), projects = useStore("projects"), saved = useStore("saved"), machines = useStore("machines"), ais = useStore("ais"), here = useStore("here");
  const defaultAi = useStore((s) => s.status.ai?.default || "claude"), all = managers.use(), clock = due.use(), drafts = draftMarks.use(), lists = bots.use(), ready = managersReady.use(), x = master.use();
  const list = useRef<HTMLElement>(null), pill = useRef<HTMLDivElement>(null);
  redraw.use();
  const up = machines.map((m) => m.id + +!!m.online + m.server).join();
  useEffect(() => { void loadMaster(); }, [up]);
  const covered = useStore((s) => s.settings.open || s.usageOpen);
  useNavSlide(list, pill, ".s-row.on", undefined, { open: !covered });
  useEffect(() => { list.current?.querySelector(".s-row.on")?.scrollIntoView({ block: "nearest" }); }, [nav.chat]);

  /* each Bot's rows as the sidebar has them: its card, what it does by the clock, its experts */
  const { review, reviewDone, teams: swarms } = store.get(), by = new Map<string, Row[]>();
  let of = "";
  for (const r of rowsOf({ nav, chats, projects, review, reviewDone, saved, teams: swarms, ais, machines, here, defaultAi, scope: ALL_PROJECTS, drafts, managers: all, due: clock, only: "bots" })) {
    if (r.t === "card") by.set((of = r.id), []);
    by.get(of)?.push(r);
  }
  const rows = (m: Manager) => (by.get(m.chat) || []).map(drawRow);
  const parts = teams(all, x.m, projectName);
  const alone = groupProjects(projects, machines).filter((g) => !g.paths.some((p) => managerOf(p)) && ready[machineOf(g.primary.path)] && canBots(lists));

  const keys = (e: KeyboardEvent) => {
    const row = (e.target as Element).closest<HTMLElement>("[data-k]");
    if ((e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) && row) { if (openRowMenu(row.dataset.k!, row)) halt(e); return; }
    if ((e.key !== "ArrowDown" && e.key !== "ArrowUp") || e.altKey || e.ctrlKey || e.metaKey) return;
    const stops = [...list.current!.querySelectorAll<HTMLElement>("button:not(:disabled)")].filter((b) => !b.closest("[inert]")), i = stops.indexOf(document.activeElement as HTMLElement);
    if (i >= 0) { halt(e); stops[i + (e.key === "ArrowDown" ? 1 : -1)]?.focus(); }
  };
  return (
    <nav class="side-list bt-list" aria-label="Bots" ref={list} onKeyDown={keys} onScroll={() => closeMenu(false)}
      onContextMenu={(e) => { const row = (e.target as Element).closest<HTMLElement>("[data-k]"); if (row) { e.preventDefault(); openRowMenu(row.dataset.k!, { x: e.clientX, y: e.clientY }); } }}>
      <div class="slide-hi side-hi" ref={pill} aria-hidden="true" />
      <Master />
      {parts.map((p) => (
        <section key={p.m} class="bt-part" aria-label={heading(p.bots ? "Bot" : "lead", 2) + (parts.length > 1 ? " on " + nameOf(p.m) : "")}>
          <h2>{heading(p.bots ? "Bot" : "lead", 2)}{parts.length > 1 && <span>{nameOf(p.m)}</span>}</h2>
          {p.teams.map((t) => (
            <div key={t.project} class="bt-team" role="group" aria-label={projectName(t.project)}>
              {t.lead && <div class="bt-lead">{rows(t.lead)}<button type="button" class="bt-more" aria-label={`Add to ${t.lead.name || projectName(t.project)}'s crew`} title="Add to its crew" onClick={() => newBot(t.project)}>{Plus}</button></div>}
              {t.crew.length > 0 && <div class={"bt-crew" + (t.lead ? "" : " alone")}>{t.crew.map(rows)}</div>}
            </div>
          ))}
        </section>
      ))}
      {alone.length > 0 && (
        <section class="bt-part" aria-label="Projects that are just chats">
          <h2>{parts.length ? "Just chats" : "Your projects"}</h2>
          {!parts.length && <p>{servers().length ? "A Bot runs one project's chats for you, on the server and with a computer of its own." : "A lead runs one project's chats for you."} Add one where you want it.</p>}
          <ul class="bt-alone">{alone.map((g) => <Alone key={g.key} path={g.primary.path} name={g.name} badge={g.badge} />)}</ul>
        </section>
      )}
    </nav>
  );
}
