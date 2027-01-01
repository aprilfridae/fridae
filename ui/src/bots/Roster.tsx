/* The Bots page's list, in the sidebar's place: the Chief of Staff, then every project's Bots, its first before the others. */
import { useEffect, useRef, useState } from "preact/hooks";
import { store, useStore } from "../store";
import { bots, mayBot } from "../settings/bots";
import { askManager, due, managerOf, managers, managersReady, projectName, type Manager } from "../manager/model";
import { newBot } from "../manager/NewBot";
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
import { openSetup } from "../windows";
import { CHIEF, chiefLine, engines, home, openChief, teams } from "./page";
import "./bots.css";

const Plug = stroke(14, 16, 1.5, "M6 2v3M10 2v3M4 5h8v2.500a4 4 0 0 1-8 0zM8 11.500V14");
const Plus = stroke(12, 12, 1.5, "M6 2.5v7M2.5 6h7");

function Chief() {
  const e = home(engines.use()), chat = useStore((s) => s.chats.find((c) => c.id === e?.chief)), on = useStore((s) => s.nav.view === "chat" && !!e?.chief && s.nav.chat === e.chief);
  if (!e) return null;
  const line = chiefLine(e, chat);
  return (
    <button type="button" class={"s-row t3-card bot bt-chief" + (on ? " on" : "")} aria-current={on ? "page" : undefined} title="Say what you want done. It hands the work to the Bots it belongs to, and comes back with one answer." onClick={() => void openChief()}>
      <BotFace size={40} mood={line.needs ? "needs" : chat?.busy ? "busy" : e.on ? "calm" : "asleep"} />
      <div class="t3-top"><span class="t3-title">{CHIEF}</span><span class="t3-meta">{chat?.asking && !on ? <span class="t3-needs">Needs you</span> : chat?.busy ? <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span> : null}</span></div>
      <div class="t3-bot"><span class="t3-proj-name">{line.words}</span></div>
    </button>
  );
}

/** A project without a Bot: it was deleted, or the user makes them by hand. */
function Alone({ path, name, badge }: { path: string; name: string; badge: any }) {
  const [busy, setBusy] = useState(false);
  const add = async () => {
    if (busy) return;
    setBusy(true);
    const r: any = await askManager(path, { action: "on" }), chat = managerOf(path)?.chat;
    setBusy(false);
    if (chat) host.openChatById(chat); else host.sayTop(r?.error || "The Bot could not be added.");
  };
  return <li><ProjectBadgeMark badge={badge} size="sm" /><span title={name}>{name}</span><button type="button" disabled={busy} aria-label={`Add a Bot for ${name}`} onClick={() => void add()}>{busy ? "Adding…" : "Add Bot"}</button></li>;
}

export function Roster() {
  const nav = useStore("nav"), chats = useStore("chats"), projects = useStore("projects"), saved = useStore("saved"), machines = useStore("machines"), ais = useStore("ais"), here = useStore("here");
  const defaultAi = useStore((s) => s.status.ai?.default || "claude"), all = managers.use(), clock = due.use(), drafts = draftMarks.use(), lists = bots.use(), ready = managersReady.use(), e = home(engines.use());
  const list = useRef<HTMLElement>(null), pill = useRef<HTMLDivElement>(null);
  redraw.use();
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
  const parts = teams(all, e?.m || "", projectName);
  const alone = groupProjects(projects, machines).filter((g) => !g.paths.some((p) => managerOf(p)) && ready[machineOf(g.primary.path)] && mayBot(g.primary.path, lists));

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
      <Chief />
      {parts.map((p) => (
        <section key={p.m} class="bt-part" aria-label={parts.length > 1 ? "Bots on " + nameOf(p.m) : "Bots"}>
          <h2>Bots{parts.length > 1 && <span>{nameOf(p.m)}</span>}</h2>
          {p.teams.map((t) => (
            <div key={t.project} class="bt-team" role="group" aria-label={projectName(t.project)}>
              <div class="bt-lead">{rows(t.bots[0])}{mayBot(t.project, lists) && <button type="button" class="bt-more" aria-label={`Another Bot for ${projectName(t.project)}`} title="Another Bot for this project" onClick={() => newBot(t.project)}>{Plus}</button>}</div>
              {t.bots.length > 1 && <div class="bt-crew">{t.bots.slice(1).map(rows)}</div>}
            </div>
          ))}
        </section>
      ))}
      {alone.length > 0 && (
        <section class="bt-part" aria-label="Projects without a Bot">
          <h2>{parts.length ? "No Bot yet" : "Your projects"}</h2>
          {!parts.length && <p>A Bot works on one project for you, on the server, also while you are away. Add one where you want it.</p>}
          <ul class="bt-alone">{alone.map((g) => <Alone key={g.key} path={g.primary.path} name={g.name} badge={g.badge} />)}</ul>
        </section>
      )}
      {e && <button type="button" class="bt-apps" title="What your Bots can use: mail, calendar and the like" onClick={() => openSetup("apps")}>{Plug}Connected apps</button>}
    </nav>
  );
}
