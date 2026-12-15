import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { at, bare, machineOf } from "../remote/route";
import { Segmented } from "../ui/Segmented";
import "./chatJobs.css";

type Job = {
  id: string; chat_id: string; name: string; prompt: string; enabled: boolean;
  schedule: { kind: string; every_minutes?: number; expr?: string };
  schedule_label: string; next_run_at?: number; last_status?: string; last_error?: string;
  runs: { id: string; started_at: number; status: string; summary?: string; error?: string }[];
};

const when = (seconds: number) => new Date(seconds * 1000).toLocaleString(undefined,
  { month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });

export function ChatJobs({ p }: { p: any }) {
  const machine = machineOf(p?.id) || p?.machine || "";
  return p?.id && !p.draft ? <Jobs key={machine + "/" + p.id} p={p} machine={machine} />
    : <div class="chat-jobs">Send a message before scheduling jobs.</div>;
}

function Jobs({ p, machine }: { p: any; machine: string }) {
  const path = at(machine, "/api/routines");
  const owner = bare(p.id);
  const [allJobs, setJobs] = useState<Job[]>();
  const [scope, setScope] = useState("chat");
  const jobs = scope === "all" ? allJobs : allJobs?.filter(job => job.chat_id === owner);
  const [editing, edit] = useState<Job | "new" | null>(null);
  const [deleting, confirmDelete] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [loadError, setLoadError] = useState("");
  const revision = useRef(0);

  function apply(result: any) {
    if (!result?.ok || !Array.isArray(result.routines)) throw new Error(result?.error || "Couldn’t load jobs.");
    setJobs(result.routines);
    setLoadError("");
  }

  useEffect(() => {
    if (busy) return;
    const version = ++revision.current;
    let timer: number;
    async function refresh() {
      try {
        const result = await api(path);
        if (version === revision.current) apply(result);
      } catch (e) {
        if (version === revision.current) setLoadError(String(e));
      }
      if (version === revision.current) timer = window.setTimeout(refresh, 10000);
    }
    void refresh();
    return () => { revision.current++; clearTimeout(timer); };
  }, [busy, path, owner]);

  async function change(body: Record<string, unknown>) {
    if (busy) return;
    revision.current++;
    setBusy(true);
    setError("");
    try {
      const result = await api(path, body);
      if (!result?.ok) throw new Error(result?.error || "Couldn’t change this job.");
      if (Array.isArray(result.routines)) apply(result);
      edit(null);
      confirmDelete("");
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  function open(job: Job | "new" | null) {
    setError("");
    confirmDelete("");
    edit(job);
  }

  return <section class="chat-jobs" aria-label="Scheduled jobs">
    <div class="cj-actions"><strong>Scheduled jobs</strong>
      {!editing && <button type="button" disabled={busy || !jobs} onClick={() => open("new")}>Add job</button>}
    </div>
    {!editing && <Segmented label="Show jobs" value={scope} onPick={setScope} disabled={busy}
      options={[{value:"chat", label:"This chat"}, {value:"all", label:"All jobs"}]} />}
    {(error || loadError) && <div role="alert">{error || loadError}</div>}
    {editing ? <Editor job={editing === "new" ? null : editing} busy={busy} cancel={() => open(null)}
      save={fields => change(editing !== "new" ? fields : { ...fields, chat_id: owner, project: bare(typeof p.project === "string" ? p.project : p.project?.path || "") || null,
        ai: p.ai || null, model: p.model || null, full_auto: true })} />
      : !jobs ? !loadError && "Loading jobs…" : !jobs.length ? "No scheduled jobs." :
      jobs.map(job => {
        const running = job.last_status === "running";
        return <article key={job.id}>
          <strong>{job.name}</strong>
          <div>{job.schedule_label} · {job.enabled ? job.last_status || "Ready" : "Paused"}</div>
          {job.enabled && job.next_run_at && <div>Next run · {when(job.next_run_at)}</div>}
          {job.last_error && <div role="alert">{job.last_error}</div>}
          {deleting === job.id ? <div class="cj-actions">
            Delete this job and its history?
            <button type="button" disabled={busy} onClick={() => open(null)}>Cancel</button>
            <button type="button" class="cj-danger" disabled={busy} onClick={() => change({ action: "delete", id: job.id })}>Confirm delete</button>
          </div> : <div class="cj-actions">
            <button type="button" disabled={busy} onClick={() => change({ action: running ? "stop" : "run_now", id: job.id })}>{running ? "Stop" : "Run now"}</button>
            <button type="button" disabled={busy} onClick={() => change({ action: "toggle", id: job.id, enabled: !job.enabled })}>{job.enabled ? "Pause" : "Resume"}</button>
            <button type="button" disabled={busy} onClick={() => open(job)}>Edit</button>
            <button type="button" disabled={busy} onClick={() => { setError(""); confirmDelete(job.id); }}>Delete</button>
          </div>}
          {!!job.runs?.length && <details>
            <summary>Run history ({job.runs.length})</summary>
            <div class="cj-history">{job.runs.map(run => <div key={run.id}>
              <strong>{run.status}</strong> · {when(run.started_at)}
              <div>{run.error || run.summary}</div>
            </div>)}</div>
          </details>}
        </article>;
      })}
  </section>;
}

function Editor({ job, busy, save, cancel }: {
  job: Job | null; busy: boolean; save(fields: Record<string, unknown>): void; cancel(): void;
}) {
  const [name, setName] = useState(job?.name || "");
  const [prompt, setPrompt] = useState(job?.prompt || "");
  const [kind, setKind] = useState(job?.schedule.kind || "interval");
  const [minutes, setMinutes] = useState(String(job?.schedule.every_minutes || 60));
  const [cron, setCron] = useState(job?.schedule.expr || "0 9 * * 1-5");
  const valid = kind === "cron" ? cron.trim().split(/\s+/).length === 5
    : Number.isInteger(+minutes) && +minutes >= 1 && +minutes <= 43200;

  return <form onSubmit={e => {
    e.preventDefault();
    e.stopPropagation();
    if (!valid || !name.trim() || !prompt.trim()) return;
    const schedule = kind === "cron" ? { kind, expr: cron.trim() } :
      kind === "interval" ? { kind, every_minutes: +minutes } : job?.schedule;
    save({ action: job ? "update" : "create", id: job?.id, name: name.trim(), prompt: prompt.trim(), schedule });
  }}>
    <label>Job name<input required maxLength={120} disabled={busy} value={name} onInput={e => setName(e.currentTarget.value)} /></label>
    <label>Prompt<textarea required rows={3} disabled={busy} value={prompt} onInput={e => setPrompt(e.currentTarget.value)} /></label>
    <Segmented label="Schedule" value={kind} disabled={busy} onPick={setKind}
      options={[{ value: "interval", label: "Interval" }, { value: "cron", label: "Cron" }]} />
    {kind === "cron" ? <label>Cron expression
      <input disabled={busy} value={cron} onInput={e => setCron(e.currentTarget.value)} />
      Minute · Hour · Day · Month · Weekday
    </label> : kind === "interval" ? <label>Every (minutes)
      <input type="number" min={1} max={43200} required disabled={busy} value={minutes} onInput={e => setMinutes(e.currentTarget.value)} />
    </label> : job?.schedule_label}
    {!valid && <div role="alert">{kind === "cron" ? "Enter five cron fields." : "Use 1 to 43,200 whole minutes."}</div>}
    <div class="cj-actions">
      <button type="button" disabled={busy} onClick={cancel}>Cancel</button>
      <button type="submit" disabled={busy || !valid || !name.trim() || !prompt.trim()}>{job ? "Save changes" : "Create job"}</button>
    </div>
  </form>;
}
