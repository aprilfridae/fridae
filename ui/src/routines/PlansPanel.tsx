/* Plans & Watches list inside Director's fold-away side drawer (view-only; ask Director to create or change plans). */
import { useEffect, useState } from "preact/hooks";
import { aiName } from "../ai";
import { MetaItems, usePending } from "../agents/shared";
import { Switch } from "../ui/Switch";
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

type ProjectRef = { path: string; name: string; machine?: string };

const STATUS_LABELS: Record<string, string> = {
  running: "Running",
  ok: "Done",
  skipped: "Skipped",
  missed: "Missed",
  quota_hold: "Paused on limit",
  circuit_open: "Circuit open",
  stopped: "Stopped",
  error: "Failed",
};

const statusLabel = (s?: string | null) => (s && STATUS_LABELS[s]) || "Ready";

const statusClass = (r: Routine) =>
  r.running_chat_id || r.last_status === "running" ? "running"
  : r.circuit_open || r.last_status === "circuit_open" ? "is-err"
  : !r.enabled ? "paused"
  : r.last_status === "quota_hold" ? "hold"
  : r.last_status === "skipped" || r.last_status === "missed" ? "skipped"
  : r.last_status === "error" ? "is-err"
  : r.last_status === "ok" ? "ok"
  : "idle";

export function PlansPanel({
  machine, routines, projects, agentName, onOpenChat,
}: {
  machine: string;
  routines: Routine[];
  projects: ProjectRef[];
  agentName?: string | null;
  onOpenChat: (chatId?: string | null) => void;
}) {
  const { pending, run: runPending } = usePending();
  const [expandedRuns, setExpandedRuns] = useState<Record<string, boolean>>({});
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [actionErr, setActionErr] = useState("");
  const [nowSecs, setNowSecs] = useState(() => Date.now() / 1000);

  useEffect(() => {
    const id = setInterval(() => setNowSecs(Date.now() / 1000), 30000);
    return () => clearInterval(id);
  }, []);

  const projName = (path?: string | null) => {
    if (!path) return "All workspace";
    const found = projects.find((p) => p.path === path);
    return found ? found.name : path.split(/[\\/]/).pop() || path;
  };

  const runAction = (id: string, fn: () => Promise<{ ok?: boolean; error?: string } | null>) =>
    runPending(id, async () => {
      setActionErr("");
      try {
        const r = await fn();
        if (r && r.ok === false) setActionErr(r.error || "Action failed.");
        else if (confirmDeleteId === id) setConfirmDeleteId(null);
      } catch {
        setActionErr("Could not reach the server.");
      }
    });

  return (
    <div class="dir-plans">
      {actionErr && <div class="rt-err-banner" role="alert">{actionErr}</div>}

      {routines.length === 0 ? (
        <p class="dir-side-empty">{agentName ? `No plans for ${agentName}.` : "No plans. Ask Director."}</p>
      ) : (
        <div class="rt-list">
          {routines.map((r) => {
            const running = !!(r.running_chat_id || r.last_status === "running");
            const st = statusClass(r);
            const runs = r.runs || [];
            const runsOpen = !!expandedRuns[r.id];
            const busy = !!pending[r.id];
            const confirming = confirmDeleteId === r.id;
            const nextTxt = r.circuit_open ? "Circuit tripped"
              : !r.enabled ? "Paused"
              : r.next_run_at ? `${formatRelativeFuture(r.next_run_at, nowSecs)} · ${formatClockStamp(r.next_run_at)}`
              : "Manual only";

            const activeRun = running ? runs.find((x) => x.status === "running") : null;
            const stageCount = r.stages?.length || 0;
            const stageChip = stageCount > 0
              ? (activeRun?.stage_index
                ? `Stage ${activeRun.stage_index}/${stageCount}${activeRun.stage_name ? ` · ${activeRun.stage_name}` : ""}`
                : `${stageCount} stages`)
              : null;

            return (
              <article class={"rt-card compact" + (r.enabled ? "" : " off")} key={r.id}>
                <div class="rt-card-top">
                  <div class="rt-card-title">
                    <span class={"rt-dot " + st} aria-hidden="true"></span>
                    <h3>{r.name}</h3>
                    <span class={"rt-badge " + st}>{statusLabel(running ? "running" : r.circuit_open ? "circuit_open" : r.last_status)}</span>
                    {stageChip && <span class="rt-chip-meta">{stageChip}</span>}
                    {r.no_agent && <span class="rt-chip-meta">Script</span>}
                    {r.worktree && <span class="rt-chip-meta">Worktree</span>}
                  </div>
                  <div class="rt-card-controls">
                    {r.circuit_open && !running && (
                      <button type="button" class="pill sm main" disabled={busy} onClick={() => void runAction(r.id, () => resetRoutineCircuit(r.id, machine))}>Reset</button>
                    )}
                    <button type="button" class="pill sm" disabled={busy}
                      onClick={() => void runAction(r.id, () => (running ? stopRoutine : runRoutineNow)(r.id, machine))}>
                      {running ? "Stop" : "Run"}
                    </button>
                    {confirming ? (
                      <>
                        <button type="button" class="pill danger sm" disabled={busy} onClick={() => void runAction(r.id, () => deleteRoutine(r.id, machine))}>Confirm</button>
                        <button type="button" class="pill sm" disabled={busy} onClick={() => setConfirmDeleteId(null)}>Keep</button>
                      </>
                    ) : (
                      <button type="button" class="pill sm" disabled={busy} onClick={() => setConfirmDeleteId(r.id)}>Delete</button>
                    )}
                    <Switch on={r.enabled} disabled={busy} label={`Enable ${r.name}`} onChange={(on) => runAction(r.id, () => toggleRoutine(r.id, on, machine))} />
                  </div>
                </div>
                <p class="rt-card-prompt">{r.prompt}</p>
                <div class="rt-card-meta">
                  <MetaItems
                    items={[
                      <span>{r.schedule_label || r.schedule.kind}</span>,
                      <span>{nextTxt}</span>,
                      <span>{projName(r.project)}</span>,
                      r.repeat ? <span>{`${r.repeat_completed || 0}/${r.repeat} runs`}</span> : null,
                      r.ai && <span>{aiName(r.ai)}</span>,
                      runs.length > 0 && (
                        <button type="button" class="rt-link-btn" onClick={() => setExpandedRuns((p) => ({ ...p, [r.id]: !p[r.id] }))}>
                          {runsOpen ? "Hide runs" : `${runs.length} run${runs.length === 1 ? "" : "s"}`}
                        </button>
                      ),
                    ]}
                  />
                </div>
                {r.last_error && <p class="rt-card-err">{r.last_error}</p>}
                {runsOpen && runs.length > 0 && (
                  <div class="rt-card-runs">
                    <div class="rt-card-runs-head">
                      <span>Recent runs</span>
                      <button type="button" class="rt-link-btn" onClick={() => void runAction(r.id, () => clearRoutineRuns(r.id, machine))}>Clear</button>
                    </div>
                    {runs.slice(0, 6).map((run) => {
                      const dur = formatDuration(run.started_at, run.finished_at);
                      return (
                        <div class="rt-run-row" key={run.id + ":" + run.started_at}>
                          <div class="rt-run-main">
                            <div class="rt-run-head">
                              <span class="rt-run-time">{formatClockStamp(run.started_at)} · {statusLabel(run.status)}{dur ? ` · ${dur}` : ""}</span>
                            </div>
                            {(run.error || run.summary) && <p class="rt-run-snippet">{run.error || run.summary}</p>}
                          </div>
                          {run.chat_id && <button type="button" class="pill sm" onClick={() => onOpenChat(run.chat_id)}>Open</button>}
                        </div>
                      );
                    })}
                  </div>
                )}
              </article>
            );
          })}
        </div>
      )}
    </div>
  );
}
