/* Plans & Watches list + editor panel inside Director's right side panel. */
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { aiName } from "../ai";
import { bare, at } from "../remote/route";
import { Switch } from "../ui/Switch";
import { SchedulePicker } from "./SchedulePicker";
import {
  clearRoutineRuns,
  createRoutine,
  deleteRoutine,
  formatClockStamp,
  formatDuration,
  formatRelativeFuture,
  resetRoutineCircuit,
  runRoutineNow,
  stopRoutine,
  testPreCheck,
  toggleRoutine,
  updateRoutine,
  type PreCheckMode,
  type PreCheckTestResult,
  type Routine,
  type Schedule,
} from "./routines";

type ProjectRef = { path: string; name: string; machine?: string };

type Draft = {
  id: string | null;
  name: string;
  enabled: boolean;
  project: string;
  schedule: Schedule;
  prompt: string;
  skills: string[];
  ai: string;
  model: string;
  effort: string;
  full_auto: boolean;
  notify: boolean;
  grace_minutes: number;
  pre_check: string;
  pre_check_mode: PreCheckMode;
  watch_backoff: boolean;
  worktree: boolean;
  context_from: string[];
  max_consecutive_failures: number;
  max_run_minutes: number;
  notepad: Record<string, string>;
};

const EMPTY_DRAFT = (): Draft => ({
  id: null,
  name: "",
  enabled: true,
  project: "",
  schedule: { kind: "daily", hour: 9, minute: 0, days: [1, 2, 3, 4, 5] },
  prompt: "",
  skills: [],
  ai: "",
  model: "",
  effort: "",
  full_auto: false,
  notify: true,
  grace_minutes: 30,
  pre_check: "",
  pre_check_mode: "on_change",
  watch_backoff: false,
  worktree: false,
  context_from: [],
  max_consecutive_failures: 3,
  max_run_minutes: 15,
  notepad: {},
});

function draftFromRoutine(r: Routine): Draft {
  return {
    id: r.id,
    name: r.name,
    enabled: r.enabled,
    project: r.project || "",
    schedule: r.schedule,
    prompt: r.prompt,
    skills: [...(r.skills || [])],
    ai: r.ai || "",
    model: r.model || "",
    effort: r.effort || "",
    full_auto: !!r.full_auto,
    notify: r.notify !== false,
    grace_minutes: r.grace_minutes ?? 30,
    pre_check: r.pre_check || "",
    pre_check_mode: r.pre_check_mode === "on_nonzero" ? "on_nonzero" : "on_change",
    watch_backoff: !!r.watch_backoff,
    worktree: !!r.worktree,
    context_from: [...(r.context_from || [])],
    max_consecutive_failures: r.max_consecutive_failures ?? 3,
    max_run_minutes: r.max_run_minutes ?? 15,
    notepad: { ...(r.notepad || {}) },
  };
}

const statusLabel = (s?: string | null) =>
  s === "running" ? "Running"
  : s === "ok" ? "Done"
  : s === "skipped" ? "Skipped"
  : s === "quota_hold" ? "Paused on limit"
  : s === "circuit_open" ? "Circuit open"
  : s === "stopped" ? "Stopped"
  : s === "error" ? "Failed"
  : "Ready";

const statusClass = (r: Routine) =>
  r.running_chat_id || r.last_status === "running" ? "running"
  : r.circuit_open || r.last_status === "circuit_open" ? "is-err"
  : !r.enabled ? "paused"
  : r.last_status === "quota_hold" ? "hold"
  : r.last_status === "skipped" ? "skipped"
  : r.last_status === "error" ? "is-err"
  : r.last_status === "ok" ? "ok"
  : "idle";

const UTF8 = new TextEncoder();
const bytesOfNotepad = (np: Record<string, string>) =>
  Object.entries(np).reduce((acc, [k, v]) => acc + UTF8.encode(k).length + UTF8.encode(v).length, 0);

const CB_PRESETS = [0, 2, 3, 5, 10];
const BUDGET_PRESETS = [0, 5, 10, 15, 30, 60];

export function PlansPanel({
  machine,
  routines,
  projects,
  ais,
  curProj,
  onOpenChat,
}: {
  machine: string;
  routines: Routine[];
  projects: ProjectRef[];
  ais: readonly (readonly [string, string, ...unknown[]])[];
  curProj: string;
  onOpenChat: (chatId?: string | null) => void;
}) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState<Draft>(EMPTY_DRAFT);
  const [availableSkills, setAvailableSkills] = useState<string[]>([]);
  const [skillInput, setSkillInput] = useState("");
  const [npKey, setNpKey] = useState("");
  const [npVal, setNpVal] = useState("");
  const [noteOpen, setNoteOpen] = useState(false);
  const [expandedRuns, setExpandedRuns] = useState<Record<string, boolean>>({});
  const [pendingIds, setPendingIds] = useState<Record<string, boolean>>({});
  const [pcTesting, setPcTesting] = useState(false);
  const [pcResult, setPcResult] = useState<PreCheckTestResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [err, setErr] = useState("");
  const [actionErr, setActionErr] = useState("");
  const [npErr, setNpErr] = useState("");
  const [nowSecs, setNowSecs] = useState(() => Date.now() / 1000);
  const pcReqRef = useRef(0);

  useEffect(() => {
    const id = setInterval(() => setNowSecs(Date.now() / 1000), 30000);
    return () => clearInterval(id);
  }, []);

  useEffect(() => {
    if (!editing) return;
    let alive = true;
    const qs = draft.project ? `?path=${encodeURIComponent(bare(draft.project))}` : "";
    api(at(machine, "/api/skill-list" + qs)).then((r: any) => {
      if (!alive || !r || !Array.isArray(r.skills)) return;
      setAvailableSkills(r.skills.map((x: any) => (typeof x === "string" ? x : x && (x.id || x.name))).filter(Boolean));
    }, () => {});
    return () => { alive = false; };
  }, [editing, draft.project, machine]);

  const machineProjects = useMemo(
    () => projects.filter((p) => (machine ? p.machine === machine : !p.machine)),
    [projects, machine]
  );

  const projName = (path?: string | null) => {
    if (!path) return "All workspace";
    const found = projects.find((p) => p.path === path);
    return found ? found.name : path.split(/[\\/]/).pop() || path;
  };

  const openNew = () => {
    pcReqRef.current += 1;
    const def = curProj && machineProjects.some((p) => p.path === curProj) ? curProj : "";
    setDraft({ ...EMPTY_DRAFT(), project: def });
    setNoteOpen(false);
    setConfirmDelete(false);
    setPcTesting(false);
    setPcResult(null);
    setSkillInput("");
    setNpKey("");
    setNpVal("");
    setErr("");
    setNpErr("");
    setEditing(true);
  };

  const openEdit = (r: Routine) => {
    pcReqRef.current += 1;
    setDraft(draftFromRoutine(r));
    setNoteOpen(Object.keys(r.notepad || {}).length > 0);
    setConfirmDelete(false);
    setPcTesting(false);
    setPcResult(null);
    setSkillInput("");
    setNpKey("");
    setNpVal("");
    setErr("");
    setNpErr("");
    setEditing(true);
  };

  const runAction = async (id: string, fn: () => Promise<{ ok?: boolean; error?: string } | null>) => {
    setPendingIds((p) => ({ ...p, [id]: true }));
    setActionErr("");
    try {
      const r = await fn();
      if (r && r.ok === false) setActionErr(r.error || "Action failed.");
    } catch {
      setActionErr("Could not reach the server.");
    } finally {
      setPendingIds((p) => { const next = { ...p }; delete next[id]; return next; });
    }
  };

  const saveDraft = async (e: Event) => {
    e.preventDefault();
    if (!draft.name.trim()) { setErr("Give this plan a name."); return; }
    if (!draft.prompt.trim()) { setErr("Write what this plan should do."); return; }
    setBusy(true);
    setErr("");
    try {
      const payload: Record<string, unknown> = {
        name: draft.name.trim(),
        enabled: draft.enabled,
        project: draft.project || null,
        schedule: draft.schedule,
        prompt: draft.prompt.trim(),
        skills: draft.skills,
        ai: draft.ai || null,
        model: draft.model.trim() || null,
        effort: draft.effort || null,
        full_auto: draft.full_auto,
        notify: draft.notify,
        grace_minutes: draft.grace_minutes,
        pre_check: draft.pre_check.trim() || null,
        pre_check_mode: draft.pre_check_mode,
        watch_backoff: draft.schedule.kind === "interval" && draft.watch_backoff,
        worktree: !!draft.project && draft.worktree,
        context_from: draft.context_from,
        max_consecutive_failures: draft.max_consecutive_failures,
        max_run_minutes: draft.max_run_minutes,
        notepad: draft.notepad,
      };
      const res = draft.id
        ? await updateRoutine(draft.id, payload, machine)
        : await createRoutine(payload, machine);
      if (res && res.ok) setEditing(false);
      else setErr((res && res.error) || "Could not save plan.");
    } finally {
      setBusy(false);
    }
  };

  const handleNotepadAdd = () => {
    const k = npKey.trim();
    if (!k) { setNpErr("Enter a key name."); return; }
    if (k.length > 80 || k.includes("\n") || k.includes("\r")) { setNpErr("Key must be 1 to 80 single-line characters."); return; }
    if (UTF8.encode(npVal).length > 16 * 1024) { setNpErr("Each notepad value can hold at most 16 KB."); return; }
    const next = { ...draft.notepad, [k]: npVal };
    if (Object.keys(next).length > 64) { setNpErr("Notepad allows at most 64 keys."); return; }
    if (bytesOfNotepad(next) > 64 * 1024) { setNpErr("Notepad exceeds the 64 KB limit."); return; }
    setDraft({ ...draft, notepad: next });
    setNpKey("");
    setNpVal("");
    setNpErr("");
  };

  if (editing) {
    const skillOptions = [...new Set([...availableSkills, ...draft.skills])].sort((a, b) => a.localeCompare(b));
    const noteBytes = bytesOfNotepad(draft.notepad);
    const addSkill = (raw: string) => {
      const clean = raw.trim().replace(/^\/+/, "");
      if (clean && !draft.skills.includes(clean)) setDraft({ ...draft, skills: [...draft.skills, clean] });
    };
    return (
      <form class="rt-form rt-form-compact" onSubmit={saveDraft}>
        <div class="dir-sub-head">
          <h3>{draft.id ? "Edit plan" : "New plan"}</h3>
          <button type="button" class="pill sm" onClick={() => setEditing(false)}>Back</button>
        </div>
        {err && <div class="rt-err-banner" role="alert">{err}</div>}
        <div class="sg rt-fields">
          <div class="rt-field">
            <label for="rt-name">Name</label>
            <input id="rt-name" type="text" class="field" placeholder="Morning Briefing" value={draft.name} onInput={(e) => setDraft({ ...draft, name: (e.target as HTMLInputElement).value })} />
          </div>
          <div class="rt-field">
            <label for="rt-proj">Project folder</label>
            <select id="rt-proj" class="r-sel" value={draft.project} onChange={(e) => setDraft({ ...draft, project: (e.target as HTMLSelectElement).value })}>
              <option value="">All workspace</option>
              {machineProjects.map((p) => <option key={p.path} value={p.path}>{p.name}</option>)}
            </select>
          </div>
          <div class="rt-field">
            <label for="rt-prompt">Instructions</label>
            <textarea id="rt-prompt" class="field rt-textarea" rows={4} placeholder="What should Director run on schedule?" value={draft.prompt} onInput={(e) => setDraft({ ...draft, prompt: (e.target as HTMLTextAreaElement).value })} />
          </div>
          <SchedulePicker value={draft.schedule} onChange={(schedule) => setDraft({ ...draft, schedule })} />
        </div>

        <details class="st-adv">
          <summary>Advanced schedule &amp; guardrails</summary>
          <div class="sg rt-fields">
            <div class="rt-field">
              <label for="rt-ai">AI &amp; model override</label>
              <div class="sr-ctl rt-ai-ctl">
                <select id="rt-ai" class="r-sel rt-select-sm" value={draft.ai} onChange={(e) => setDraft({ ...draft, ai: (e.target as HTMLSelectElement).value })}>
                  <option value="">Follow default AI</option>
                  {ais.map(([id, label]) => <option key={String(id)} value={String(id)}>{label}</option>)}
                </select>
                <input type="text" class="field rt-model-in" placeholder="Model" value={draft.model} onInput={(e) => setDraft({ ...draft, model: (e.target as HTMLInputElement).value })} />
              </div>
            </div>
            <div class="rt-field">
              <label for="rt-precheck">Zero-token pre-check command</label>
              <div class="rt-add-inline">
                <input id="rt-precheck" type="text" class="field rt-mono-in" maxLength={512} value={draft.pre_check} onInput={(e) => { pcReqRef.current += 1; setPcTesting(false); setDraft({ ...draft, pre_check: (e.target as HTMLInputElement).value }); setPcResult(null); }} />
                <button type="button" class="pill sm" disabled={pcTesting || !draft.pre_check.trim()} onClick={async () => {
                  const cmd = draft.pre_check.trim(); if (!cmd) return;
                  const req = ++pcReqRef.current; setPcTesting(true); setPcResult(null);
                  try { const res = await testPreCheck(cmd, draft.project || null, machine); if (pcReqRef.current === req) setPcResult(res); } finally { if (pcReqRef.current === req) setPcTesting(false); }
                }}>{pcTesting ? "Testing…" : "Test"}</button>
              </div>
              {pcResult && <div class={"rt-pc-res" + (!pcResult.ok ? " is-err" : "")}>{pcResult.ok ? `Exit ${pcResult.exit_code}` : (pcResult.error || "Failed")}</div>}
            </div>
            <div class="rt-field rt-row-split">
              <label for="rt-full">Full auto</label>
              <Switch id="rt-full" on={draft.full_auto} onChange={(on) => setDraft({ ...draft, full_auto: on })} />
            </div>
            <div class="rt-field rt-row-split">
              <label for="rt-worktree">Isolated git worktree</label>
              <Switch id="rt-worktree" disabled={!draft.project} on={!!draft.project && draft.worktree} onChange={(on) => setDraft({ ...draft, worktree: on })} />
            </div>
            <div class="rt-field rt-row-split">
              <label for="rt-cb">Circuit breaker</label>
              <select id="rt-cb" class="r-sel rt-select-sm" value={String(draft.max_consecutive_failures)} onChange={(e) => setDraft({ ...draft, max_consecutive_failures: parseInt((e.target as HTMLSelectElement).value, 10) || 0 })}>
                <option value="0">Off</option>
                <option value="3">3 failures</option>
                <option value="5">5 failures</option>
                {!CB_PRESETS.includes(draft.max_consecutive_failures) && <option value={String(draft.max_consecutive_failures)}>{draft.max_consecutive_failures} failures</option>}
              </select>
            </div>
            <div class="rt-field rt-row-split">
              <label for="rt-budget">Run budget</label>
              <select id="rt-budget" class="r-sel rt-select-sm" value={String(draft.max_run_minutes)} onChange={(e) => setDraft({ ...draft, max_run_minutes: parseInt((e.target as HTMLSelectElement).value, 10) || 0 })}>
                <option value="0">10m idle</option>
                {BUDGET_PRESETS.filter((n) => n > 0).map((n) => <option key={n} value={String(n)}>{n} min</option>)}
              </select>
            </div>
            <div class="rt-field">
              <div class="rt-field-head">
                <label>Skills &amp; Notepad ({Math.ceil(noteBytes / 1024)} KB)</label>
                <button type="button" class="rt-link-btn" onClick={() => setNoteOpen(!noteOpen)}>{noteOpen ? "Hide notepad" : "Edit notepad"}</button>
              </div>
              {skillOptions.length > 0 && (
                <div class="rt-chips">
                  {skillOptions.slice(0, 12).map((name) => {
                    const on = draft.skills.includes(name);
                    return <button type="button" key={name} class={"rt-chip" + (on ? " on" : "")} onClick={() => setDraft({ ...draft, skills: on ? draft.skills.filter((s) => s !== name) : [...draft.skills, name] })}>/{name}</button>;
                  })}
                </div>
              )}
              <div class="rt-add-inline">
                <input type="text" class="field" placeholder="Attach skill…" value={skillInput} onInput={(e) => setSkillInput((e.target as HTMLInputElement).value)} onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); addSkill(skillInput); setSkillInput(""); } }} />
                <button type="button" class="pill sm" onClick={() => { addSkill(skillInput); setSkillInput(""); }}>Attach</button>
              </div>
              {noteOpen && (
                <div class="rt-np-list">
                  {Object.entries(draft.notepad).map(([k, v]) => (
                    <div class="rt-np-row" key={k}>
                      <code class="rt-np-key">{k}</code>
                      <span class="rt-np-val">{v}</span>
                      <button type="button" class="rt-link-btn danger" onClick={() => { const n = { ...draft.notepad }; delete n[k]; setDraft({ ...draft, notepad: n }); }}>Remove</button>
                    </div>
                  ))}
                  {npErr && <p class="rt-card-err">{npErr}</p>}
                  <div class="rt-np-add">
                    <input type="text" class="field rt-mono-in" placeholder="Key" value={npKey} onInput={(e) => setNpKey((e.target as HTMLInputElement).value)} />
                    <input type="text" class="field" placeholder="Value" value={npVal} onInput={(e) => setNpVal((e.target as HTMLInputElement).value)} />
                    <button type="button" class="pill sm" onClick={handleNotepadAdd}>Add</button>
                  </div>
                </div>
              )}
            </div>
          </div>
        </details>

        <div class="rt-form-foot">
          {draft.id && !confirmDelete && <button type="button" class="pill danger sm" onClick={() => setConfirmDelete(true)}>Delete</button>}
          {draft.id && confirmDelete && (
            <div class="rt-confirm-del">
              <button type="button" class="pill danger sm" disabled={busy} onClick={async () => {
                setBusy(true);
                try {
                  const res = await deleteRoutine(draft.id!, machine);
                  if (res && res.ok) setEditing(false);
                  else setErr((res && res.error) || "Could not delete plan.");
                } finally { setBusy(false); }
              }}>Confirm</button>
              <button type="button" class="pill sm" onClick={() => setConfirmDelete(false)}>Keep</button>
            </div>
          )}
          <span class="grow"></span>
          <button type="button" class="pill sm" onClick={() => setEditing(false)}>Cancel</button>
          <button type="submit" class="pill sm main" disabled={busy}>{busy ? "Saving…" : draft.id ? "Save" : "Create"}</button>
        </div>
      </form>
    );
  }

  return (
    <div class="dir-plans">
      <div class="dir-sub-head">
        <span class="dir-sub-note">Recurring schedules &amp; watches run inside Director&apos;s conversation.</span>
        <button type="button" class="pill sm main" id="rt-new-btn" onClick={openNew}>+ New plan</button>
      </div>
      {actionErr && <div class="rt-err-banner" role="alert">{actionErr}</div>}

      {routines.length === 0 ? (
        <section class="rt-empty compact">
          <p>No scheduled plans yet. Ask Director on the left or click &ldquo;+ New plan&rdquo;.</p>
        </section>
      ) : (
        <div class="rt-list">
          {routines.map((r) => {
            const running = !!(r.running_chat_id || r.last_status === "running");
            const st = statusClass(r);
            const runs = r.runs || [];
            const runsOpen = !!expandedRuns[r.id];
            const nextTxt = r.circuit_open ? "Circuit tripped"
              : !r.enabled ? "Paused"
              : r.next_run_at ? `${formatRelativeFuture(r.next_run_at, nowSecs)} · ${formatClockStamp(r.next_run_at)}`
              : "Manual only";

            return (
              <article class={"rt-card compact" + (r.enabled ? "" : " off")} key={r.id}>
                <div class="rt-card-top">
                  <div class="rt-card-title">
                    <span class={"rt-dot " + st} aria-hidden="true"></span>
                    <h3>{r.name}</h3>
                    <span class={"rt-badge " + st}>{statusLabel(running ? "running" : r.circuit_open ? "circuit_open" : r.last_status)}</span>
                    {r.worktree && <span class="rt-chip-meta">Worktree</span>}
                  </div>
                  <div class="rt-card-controls">
                    {r.circuit_open && !running && (
                      <button type="button" class="pill sm main" disabled={!!pendingIds[r.id]} onClick={() => void runAction(r.id, () => resetRoutineCircuit(r.id, machine))}>Reset</button>
                    )}
                    {running ? (
                      <button type="button" class="pill sm" disabled={!!pendingIds[r.id]} onClick={() => void runAction(r.id, () => stopRoutine(r.id, machine))}>Stop</button>
                    ) : (
                      <button type="button" class="pill sm" disabled={!!pendingIds[r.id]} onClick={() => void runAction(r.id, () => runRoutineNow(r.id, machine))}>Run</button>
                    )}
                    <button type="button" class="pill sm" onClick={() => openEdit(r)}>Edit</button>
                    <Switch on={r.enabled} disabled={!!pendingIds[r.id]} label={`Enable ${r.name}`} onChange={(on) => runAction(r.id, () => toggleRoutine(r.id, on, machine))} />
                  </div>
                </div>
                <p class="rt-card-prompt">{r.prompt}</p>
                <div class="rt-card-meta">
                  <span>{r.schedule_label || r.schedule.kind}</span>
                  <span>·</span>
                  <span>{nextTxt}</span>
                  <span>·</span>
                  <span>{projName(r.project)}</span>
                  {r.ai && <><span>·</span><span>{aiName(r.ai)}</span></>}
                  {runs.length > 0 && (
                    <>
                      <span>·</span>
                      <button type="button" class="rt-link-btn" onClick={() => setExpandedRuns((p) => ({ ...p, [r.id]: !p[r.id] }))}>
                        {runsOpen ? "Hide runs" : `${runs.length} run${runs.length === 1 ? "" : "s"}`}
                      </button>
                    </>
                  )}
                </div>
                {r.last_error && <p class="rt-card-err">{r.last_error}</p>}
                {runsOpen && runs.length > 0 && (
                  <div class="rt-card-runs">
                    <div class="rt-card-runs-head">
                      <span>Recent runs</span>
                      <button type="button" class="rt-link-btn" onClick={() => void runAction(r.id, () => clearRoutineRuns(r.id, machine))}>Clear</button>
                    </div>
                    {runs.slice(0, 6).map((run) => (
                      <div class="rt-run-row" key={run.id + ":" + run.started_at}>
                        <div class="rt-run-main">
                          <div class="rt-run-head">
                            <span class="rt-run-time">{formatClockStamp(run.started_at)} · {statusLabel(run.status)}{formatDuration(run.started_at, run.finished_at) ? ` · ${formatDuration(run.started_at, run.finished_at)}` : ""}</span>
                          </div>
                          {(run.error || run.summary) && <p class="rt-run-snippet">{run.error || run.summary}</p>}
                        </div>
                        {run.chat_id && (
                          <button type="button" class="pill sm" onClick={() => onOpenChat(run.chat_id)}>Open</button>
                        )}
                      </div>
                    ))}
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
