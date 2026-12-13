/* Machine chip and dropdown menu in the composer for picking or switching the computer a chat runs on. */
import { useStore, type Machine } from "../store";
import { C, closePops, togglePop } from "../chat/compose";
import { H } from "../chat/host";
import { boxMachine, choose, draftCopyState, draftTargetFor } from "./remote";
import { TROUBLE_LINE, isHome, nameOf, troubleOf } from "./route";
import { copiedOf, moveChat, movingTo, stageOf } from "./move";
import { chipNote, dropChipNote, sayChip } from "./notice";
import { openPair } from "./Pair";
import "./remote.css";

const MONITOR = <svg class="mc-icon" width="13" height="13" viewBox="0 0 13 13" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="1.5" y="2" width="10" height="7" rx="1.2" /><path d="M4.5 11.5h4M6.5 9v2.5" /></svg>;
const TICK = <span class="tick"><svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M1.5 5.5l2.5 2.5 4.5-5.5" /></svg></span>;
const ARROW = <svg class="mc-to" width="11" height="11" viewBox="0 0 11 11" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 5.5h7M6.5 3l2.5 2.5L6.5 8" /></svg>;

const STAGE_LINE: Record<string, string> = { wait: "Switches here when this reply is over", check: "Checking this computer…", copy: "Copying the project's files here…", go: "Starting here…" };
const size = (n: number) => n < 1e6 ? Math.max(1, Math.round(n / 1e3)) + " KB" : n < 1e9 ? (n < 1e7 ? (n / 1e6).toFixed(1) : String(Math.round(n / 1e6))) + " MB" : (n / 1e9).toFixed(1) + " GB";

function useMachine(p: any) {
  const machines = useStore((s) => s.machines);
  const projects = useStore((s) => s.projects);
  useStore((s) => s.here);
  const m = boxMachine(), started = !!p?.started;
  const dc = !started ? draftCopyState() : null;
  const dt = !started ? draftTargetFor() : null;
  const name = dc ? nameOf(dc.from) : nameOf(m);
  const to = started ? movingTo(p.id) : dc ? dc.to : null;
  const stage = started ? stageOf(p.id) : dc ? dc.stage : null;
  const copied = started ? copiedOf(p.id) : dc?.copied || null;
  const pct = copied?.[1] ? Math.min(100, Math.floor((copied[0] * 100) / copied[1])) : null;
  const far = stage === "copy" && copied?.[1] ? `${size(copied[0])} of ${size(copied[1])}` : "";
  const stageLine = far ? "Copying files: " + far : STAGE_LINE[stage || "wait"];
  const draftProj = !started && H.draftOn && H.curProj && !isHome(H.curProj)
    ? projects.find((x: any) => x.path === H.curProj)?.name || dt?.projectName || H.prName(H.curProj)
    : "";
  return { machines, m, name, started, to, stage, pct, far, stageLine, dt, dc, draftProj };
}

export function MachineChip({ p, serverName, onServer }: { p: any; serverName?: string; onServer?: () => void }) {
  const { name, started, to, stage, pct, far, dt } = useMachine(p), open = C.pop === "machine";
  // Server agents keep their identity, tools and jobs on their owning machine.
  if (serverName) return onServer
    ? <span class="pick"><button type="button" class="chip mc" id="machine" title={"Switch agent server · " + serverName} onClick={() => { closePops(); onServer(); }}>{MONITOR}<span>{serverName}</span></button></span>
    : <span class="chip mc fixed" id="machine" title={"This agent runs on " + serverName}>{MONITOR}<span>{serverName}</span></span>;
  if (started && H.isHelper(p)) return <span class="chip mc fixed" id="machine" title={"This chat runs on " + name}>{MONITOR}<span>{name}</span></span>;
  const title = to !== null
    ? (far ? `Copying the project's files to ${nameOf(to)}: ${far}` : STAGE_LINE[stage || "wait"].replace("here", "to " + nameOf(to))).replace(/(\w)$/, "$1.")
    : dt
      ? `Runs on ${name} (copies ${dt.projectName} from ${nameOf(dt.from)} when you send). Press to change computer.`
      : `Runs on ${name}. Press to run this chat on another of your computers.`;
  return (
    <span class="pick">
      <button class={"chip mc" + (to !== null ? " moving" : "")} id="machine" aria-haspopup="menu" aria-expanded={open ? "true" : "false"} aria-controls="machine-menu" title={title}
        onClick={(ev) => { ev.stopPropagation(); togglePop("machine"); }}>
        {MONITOR}<span>{name}</span>{to !== null && <>{ARROW}<span>{nameOf(to)}</span>{pct !== null && <span class="mc-pct">{pct + "%"}</span>}</>}
      </button>
    </span>
  );
}

export function MachineMenu({ p }: { p: any }) {
  const { machines, m, started, to, stageLine, dt, dc, draftProj } = useMachine(p);
  const note = chipNote();
  const pick = (id: string) => {
    if (dc) return;
    const x = machines.find((y) => y.id === id);
    if (x && (x.trouble === "unpaired" || x.trouble === "changed")) { closePops(); openPair(x); return; }
    dropChipNote();
    if (x && troubleOf(id) === "offline") { sayChip(`${nameOf(id)} isn't reachable. Make sure fridae is open there and both computers are on the same network.`); return; }
    if (started) moveChat(p.id, id);
    else choose(id);
  };
  const row = (id: string, label: string, x?: Machine) => {
    const t = x ? troubleOf(id) : "";
    const line = t === "unpaired" || t === "changed" ? TROUBLE_LINE[t]
      : id === to ? stageLine
      : !started && dt && id === dt.to ? `Copies from ${nameOf(dt.from)} when you send`
      : "";
    return (
      <button class="opt" role="menuitemradio" data-m={id} aria-checked={id === m ? "true" : "false"} onClick={() => pick(id)}>
        {TICK}<span class="mc-row"><span class="mc-t"><b>{label}</b>{line && <small>{line}</small>}</span>{x && <span class={"dot" + (x.online ? " ok" : "")} title={x.online ? "Online" : TROUBLE_LINE[t] || "Offline"} />}</span>
      </button>
    );
  };
  return (
    <div class="menu" id="machine-menu" role="menu" aria-label="Which computer it runs on">
      {note && <div class="mc-note" role="status" key={note.n}><p>{note.text}</p>{note.act && <button class="linkish" onClick={() => { const a = note.act!; closePops(); a.run(); }}>{note.act.label}</button>}</div>}
      {started && <p class="mc-q">{p.project?.path ? "Run this chat on another computer. Its project's files are copied there first." : "Run this chat on another computer."}</p>}
      {!started && draftProj && <p class="mc-q">{`Start this chat in ${draftProj} on another computer. If it isn't there yet, its files are copied when you send.`}</p>}
      {row("", nameOf(""))}
      {machines.map((x) => row(x.id, x.name, x))}
      <hr />
      <button class="opt" id="pair-open" role="menuitem" onClick={() => { closePops(); openPair(); }}><span class="tick" /><span><b>Pair a computer…</b></span></button>
    </div>
  );
}
