/* The machine chip in the message box, left of the AI chip: which computer the chat runs on, and a menu of the user's
   computers (this one by its name, each paired computer with a dot for online, Pair a computer…, which opens Settings › Other computers). Before the first
   message a pick starts the chat there; after it, a pick switches the computer it runs on (./move.ts): the same chat,
   its project's files copied there, at once or when the reply it is writing is over. Then the chip names both
   ("Laptop → Desktop") until it has switched, and picking where it is takes a waiting switch back. An expert's chat
   stays with the chat that started it: its chip only names the computer. */
import { useStore, type Machine } from "../store";
import { C, closePops, togglePop } from "../chat/compose";
import { H } from "../chat/host";
import { boxMachine, choose } from "./remote";
import { TROUBLE_LINE, nameOf, troubleOf } from "./route";
import { copiedOf, moveChat, movingTo, stageOf } from "./move";
import { chipNote, dropChipNote, sayChip } from "./notice";
import { openPair } from "./Pair";
import "./remote.css";

const MONITOR = <svg class="mc-icon" width="13" height="13" viewBox="0 0 13 13" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="1.5" y="2" width="10" height="7" rx="1.2" /><path d="M4.5 11.5h4M6.5 9v2.5" /></svg>;
const TICK = <span class="tick"><svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M1.5 5.5l2.5 2.5 4.5-5.5" /></svg></span>;

const ARROW = <svg class="mc-to" width="11" height="11" viewBox="0 0 11 11" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 5.5h7M6.5 3l2.5 2.5L6.5 8" /></svg>;

/* what a switch on its way says, on the row of the computer it goes to */
const STAGE_LINE: Record<string, string> = { wait: "Switches here when this reply is over", copy: "Copying the project's files here…", go: "Switching here…" };
/* a size as the copy's line says it: "820 KB", "4.2 MB", "430 MB", "1.3 GB" */
const size = (n: number) => n < 1e6 ? Math.max(1, Math.round(n / 1e3)) + " KB" : n < 1e9 ? (n < 1e7 ? (n / 1e6).toFixed(1) : String(Math.round(n / 1e6))) + " MB" : (n / 1e9).toFixed(1) + " GB";

/* what the chip and its menu both work out about the chat's computer */
function useMachine(p: any) {
  const machines = useStore((s) => s.machines);
  useStore((s) => s.here);   /* this computer's name, when it is renamed */
  const m = boxMachine(), name = nameOf(m), started = !!(p && p.started);
  const to = started ? movingTo(p.id) : null, stage = started ? stageOf(p.id) : null;
  /* while the files copy: how far, on the chip ("28%") and in its menu and tooltip ("120 MB of 430 MB") */
  const copied = started ? copiedOf(p.id) : null, pct = copied && copied[1] ? Math.min(100, Math.floor((copied[0] * 100) / copied[1])) : null;
  const far = stage === "copy" && copied && copied[1] ? size(copied[0]) + " of " + size(copied[1]) : "";
  const stageLine = far ? "Copying files: " + far : STAGE_LINE[stage || "wait"];
  return { machines, m, name, started, to, stage, pct, far, stageLine };
}

/* The chip; its menu grows out of the message box (MachineMenu, in the box's Sprout) */
export function MachineChip({ p }: { p: any }) {
  const { name, started, to, stage, pct, far } = useMachine(p), open = C.pop === "machine";
  if (started && H.isHelper(p)) return <span class="chip mc fixed" id="machine" title={"This chat runs on " + name}>{MONITOR}<span>{name}</span></span>;
  const title = to !== null ? (far ? "Copying the project's files to " + nameOf(to) + ": " + far : STAGE_LINE[stage || "wait"].replace("here", "to " + nameOf(to))).replace(/(\w)$/, "$1.") : "Runs on " + name + ". Press to run this chat on another of your computers.";
  return (
    <span class="pick">
      <button class={"chip mc" + (to !== null ? " moving" : "")} id="machine" aria-haspopup="menu" aria-expanded={open ? "true" : "false"} aria-controls="machine-menu" title={title}
        onClick={(ev) => { ev.stopPropagation(); togglePop("machine"); }}>
        {MONITOR}<span>{name}</span>{to !== null && <>{ARROW}<span>{nameOf(to)}</span>{pct !== null && <span class="mc-pct">{pct + "%"}</span>}</>}
      </button>
    </span>
  );
}

/* The menu of the user's computers */
export function MachineMenu({ p }: { p: any }) {
  const { machines, m, started, to, stageLine } = useMachine(p);
  const note = chipNote();
  /* A pick leaves the menu open: how the switch goes shows on the computer's row, and what goes wrong (it can't be
     reached, it couldn't take the chat) morphs in on top of the list (remote/notice.ts). Only a press outside the box or
     on another of its buttons puts it away. A machine that needs pairing again (it no longer knows this computer, or
     its identity changed) is not picked: the press opens pairing for it. */
  const pick = (id: string) => {
    const x = machines.find((y) => y.id === id);
    if (x && (x.trouble === "unpaired" || x.trouble === "changed")) { closePops(); openPair(x); return; }
    dropChipNote();
    if (x && troubleOf(id) === "offline") { sayChip(nameOf(id) + " isn't reachable. Make sure Fridae is open there and both computers are on the same network."); return; }
    if (started) { moveChat(p.id, id); return; }
    choose(id);
  };
  const row = (id: string, label: string, x?: Machine) => {
    const t = x ? troubleOf(id) : "", line = t === "unpaired" || t === "changed" ? TROUBLE_LINE[t] : id === to ? stageLine : "";
    return (
      <button class="opt" role="menuitemradio" data-m={id} aria-checked={id === m ? "true" : "false"} onClick={() => pick(id)}>
        {TICK}<span class="mc-row"><span class="mc-t"><b>{label}</b>{line && <small>{line}</small>}</span>{x && <span class={"dot" + (x.online ? " ok" : "")} title={x.online ? "Online" : TROUBLE_LINE[t] || "Offline"} />}</span>
      </button>
    );
  };
  return (
    <div class="menu" id="machine-menu" role="menu" aria-label="Which computer it runs on">
      {note && <div class="mc-note" role="status" key={note.n}><p>{note.text}</p>{note.act && <button class="linkish" onClick={() => { const a = note.act!; closePops(); a.run(); }}>{note.act.label}</button>}</div>}
      {started && <p class="mc-q">{p.project && p.project.path ? "Run this chat on another computer. Its project's files are copied there first." : "Run this chat on another computer."}</p>}
      {row("", nameOf(""))}
      {machines.map((x) => row(x.id, x.name, x))}
      <hr />
      <button class="opt" id="pair-open" role="menuitem" onClick={() => { closePops(); openPair(); }}><span class="tick" /><span><b>Pair a computer…</b></span></button>
    </div>
  );
}
