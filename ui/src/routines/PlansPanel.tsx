/* Scheduled work for a single agent. Run/stop controls operate on one
   execution, while the switch only controls future automatic runs. */
import { useEffect, useState } from "preact/hooks";
import { aiName } from "../ai";
import { qualifyId } from "../agents/agents";
import { Banners, MetaItems, shortPathName, svgIcon, useMachineProjects, usePending } from "../agents/shared";
import { Group } from "../ui/Group";
import { Switch } from "../ui/Switch";
import { Chevron } from "../ui/icons";
import { AgentWorkRow } from "./AgentWorkRow";
import {
  clearRoutineRuns,
  deleteRoutine,
  formatClockStamp,
  formatDuration,
  formatRelativeFuture,
  resetRoutineCircuit,
  runRoutineNow,
  stopRoutine,
  toggleRoutine,
  type Routine,
} from "./routines";

const calendar = svgIcon(<>
  <rect x="1.5" y="3" width="13" height="11.5" rx="2" />
  <path d="M5 1v4M11 1v4M2 7h12" />
</>);

const STATUS_LABELS: Record<string, string> = {
  running: "Running", ok: "Done", skipped: "Skipped", missed: "Missed",
  quota_hold: "Paused on limit", circuit_open: "Circuit open", stopped: "Stopped", error: "Failed",
};
const statusLabel = (s?: string | null) => s ? STATUS_LABELS[s] || s : "Ready";

type Props = {
  machine: string;
  routines: Routine[];
  agentName: string;
  onOpenChat(chatId: string): void;
  onEdit(plan: Routine): void;
};

export function PlansPanel({ machine, routines, agentName, onOpenChat, onEdit }: Props) {
  const projects = useMachineProjects(machine);
  const { pending, run: runPending } = usePending();
  const [expanded, setExpanded] = useState("");
  const [history, setHistory] = useState(false);
  const [confirm, setConfirm] = useState<"delete" | "clear" | null>(null);
  const [actionErr, setActionErr] = useState("");
  const [now, setNow] = useState(() => Date.now() / 1000);
  useEffect(() => {
    const id = setInterval(() => setNow(Date.now() / 1000), 30000);
    return () => clearInterval(id);
  }, []);

  const runAction = (id: string, fn: () => Promise<{ ok?: boolean; error?: string } | null>) =>
    runPending(id, async () => {
      setActionErr("");
      setConfirm(null);
      try {
        const r = await fn();
        if (!r?.ok) setActionErr(r?.error || "Could not update the plan.");
      } catch {
        setActionErr("Could not reach the server.");
      }
    });

  if (!routines.length) return <p class="aw-empty">No plans for {agentName} yet.</p>;

  return <>
    <Banners err={actionErr} />
    <Group title="Schedules">
      {routines.map(r => {
        const runs = r.runs || [];
        const running = !!r.running_chat_id || r.last_status === "running";
        const busy = !!pending[r.id];
        const open = expanded === r.id;
        const schedule = r.schedule_label || r.schedule.kind;
        const status = running ? "Running" : r.circuit_open ? "Needs reset" : !r.enabled ? "Disabled" : schedule;
        const next = r.circuit_open ? "Automatic runs paused after repeated failures"
          : !r.enabled ? "Schedule disabled"
          : r.next_run_at ? "Next · " + formatClockStamp(r.next_run_at) + " · " + formatRelativeFuture(r.next_run_at, now)
          : r.schedule.kind === "manual" ? "Manual only" : "No upcoming run";
        const active = running ? runs.find(x => x.status === "running") : null;
        const stages = r.stages?.length || 0;
        const stage = active?.stage_index
          ? "Stage " + active.stage_index + "/" + stages + (active.stage_name ? " · " + active.stage_name : "")
          : stages + " stages";

        return (
          <AgentWorkRow key={r.id} title={r.name} icon={calendar} hint={status} open={open}
            toggle={() => { setExpanded(open ? "" : r.id); setConfirm(null); setHistory(false); }}
            control={<label class="aw-switch">
              <Switch on={r.enabled} disabled={busy} onChange={on => runAction(r.id, () => toggleRoutine(r.id, on, machine))} />
              <span>Enable {r.name}</span>
            </label>}>
            <p>{r.prompt}</p>
            <p>{next}</p>
            <div class="aw-meta">
              <MetaItems items={[
                status !== schedule && <span>{schedule}</span>,
                r.project && <span title={r.project}>{shortPathName(r.project, projects)}</span>,
                r.ai && <span>{aiName(r.ai)}</span>,
                r.last_status && <span>{statusLabel(r.last_status)}</span>,
                r.repeat ? <span>{r.repeat_completed || 0}/{r.repeat} runs</span> : null,
                stages > 0 && <span>{stage}</span>,
                r.no_agent && <span>Script</span>,
                r.worktree && <span>Worktree</span>,
              ]} />
            </div>
            {r.last_error && <p class="rt-card-err">{r.last_error}</p>}
            <div class="aw-actions">
              {r.circuit_open && !running && <button type="button" class="pill sm" disabled={busy}
                onClick={() => runAction(r.id, () => resetRoutineCircuit(r.id, machine))}>Reset</button>}
              <button type="button" class="pill sm" disabled={busy}
                onClick={() => runAction(r.id, () => (running ? stopRoutine : runRoutineNow)(r.id, machine))}>
                {running ? "Stop run" : "Run now"}
              </button>
              <button type="button" class="aw-history-btn" aria-expanded={history}
                onClick={() => { setHistory(!history); setConfirm(null); }}>History {Chevron}</button>
              {r.running_chat_id && <button type="button" class="pill sm" onClick={() => onOpenChat(qualifyId(machine, r.running_chat_id))}>Open chat</button>}
              <span class="grow" />
              <button type="button" class="pill sm" disabled={busy} onClick={() => onEdit(r)}>Edit</button>
              <button type="button" class="pill sm danger" disabled={busy} onClick={() => setConfirm("delete")}>Delete</button>
            </div>
            {confirm === "delete" && <div class="aw-actions">
              <span>{running ? "Stop this run and delete the plan?" : "Delete this plan and its history?"}</span>
              <button type="button" class="pill sm danger" disabled={busy} onClick={() => runAction(r.id, () => deleteRoutine(r.id, machine))}>Delete plan</button>
              <button type="button" class="pill sm" onClick={() => setConfirm(null)}>Keep</button>
            </div>}
            {history && <div class="aw-history">
              {!runs.length ? <p>No runs yet.</p> : <>
                <div class="aw-actions">
                  <strong>Recent runs</strong><span class="grow" />
                  {confirm === "clear" ? <>
                    <button type="button" class="pill sm danger" disabled={busy} onClick={() => runAction(r.id, () => clearRoutineRuns(r.id, machine))}>Confirm clear</button>
                    <button type="button" class="pill sm" onClick={() => setConfirm(null)}>Keep</button>
                  </> : <button type="button" class="pill sm" disabled={busy || running} onClick={() => setConfirm("clear")}>Clear history</button>}
                </div>
                {runs.map(run => {
                  const duration = formatDuration(run.started_at, run.finished_at);
                  return <div class="aw-run" key={run.id + ":" + run.started_at}>
                    <div>
                      <span>{formatClockStamp(run.started_at)} · {statusLabel(run.status)}{duration && " · " + duration}</span>
                      {(run.error || run.summary) && <p>{run.error || run.summary}</p>}
                      {run.stage_results?.map((s, i) => <p key={i}>{s.name} · {statusLabel(s.status)}{s.error && " · " + s.error}</p>)}
                    </div>
                    {run.chat_id && <button type="button" class="pill sm" onClick={() => onOpenChat(qualifyId(machine, run.chat_id))}>Open chat</button>}
                  </div>;
                })}
              </>}
            </div>}
          </AgentWorkRow>
        );
      })}
    </Group>
  </>;
}
