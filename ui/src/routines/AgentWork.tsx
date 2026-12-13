/* The Jobs/Plans body is keyed by server and agent. A pending save or edit
   from one agent must not replace another agent's list or draft. */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { TaskQueueTab } from "../agents/AgentsHub";
import { isTaskTerminal, postTask, priorityLabel, type ServerAgent, type TaskItem, type TaskPriority } from "../agents/agents";
import { Banners, FormField, postApiJson, shortPathName, useMachineProjects } from "../agents/shared";
import { bare } from "../remote/route";
import { Group } from "../ui/Group";
import { PlansPanel } from "./PlansPanel";
import { plansForAgent, scheduleDraft, tasksForAgent, toSchedule, type ScheduleDraft } from "./agentWorkModel";
import { formatClockStamp, saveRoutine, type Routine, type Schedule } from "./routines";
import "./agentWork.css";

export { tasksForAgent, plansForAgent };

type Props = {
  machine: string;
  agent: ServerAgent;
  tasks: TaskItem[];
  routines: Routine[];
  includeUnassigned?: boolean;
  tab: "jobs" | "plans";
  creating: boolean;
  onCreated(): void;
  loading?: boolean;
  onReload(): void | Promise<void>;
  onOpenChat(chatId: string): void;
};

export function AgentWork(p: Props) {
  return <div class="aw-content">
    <WorkList key={JSON.stringify([p.machine, p.agent.id, p.tab, p.creating])} {...p} />
  </div>;
}

function WorkList(p: Props) {
  const [editing, setEditing] = useState<Routine | null>(null);
  const jobs = tasksForAgent(p.tasks, p.agent.id, p.includeUnassigned);
  const plans = plansForAgent(p.routines, p.agent.id, p.includeUnassigned);
  if (p.creating || editing) {
    return <WorkForm {...p} tasks={jobs} editing={editing} close={editing ? () => setEditing(null) : p.onCreated} />;
  }
  return p.tab === "jobs"
    ? <TaskQueueTab machine={p.machine} agents={[p.agent]} tasks={jobs} allTasks={p.tasks}
        scopedAgentId={p.agent.id} scopedAgentName={p.agent.name}
        loading={p.loading} onReload={p.onReload} onOpenChat={p.onOpenChat} />
    : <PlansPanel machine={p.machine} routines={plans} agentName={p.agent.name}
        onEdit={setEditing} onOpenChat={p.onOpenChat} />;
}

function WorkForm(p: Props & { editing: Routine | null; close(): void }) {
  const { editing, machine, agent } = p;
  const plan = p.tab === "plans";
  const name = plan ? "plan" : "job";
  const projects = useMachineProjects(machine);
  const [title, setTitle] = useState(editing?.name || "");
  const [prompt, setPrompt] = useState(editing?.prompt || "");
  const [project, setProject] = useState(() => editing?.project ? bare(editing.project) : "");
  const [priority, setPriority] = useState<TaskPriority>("normal");
  const [dependencies, setDependencies] = useState<string[]>([]);
  const [draft, setDraft] = useState(() => scheduleDraft(editing?.schedule));
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const titleField = useRef<HTMLInputElement>(null);
  const mounted = useRef(true);
  useLayoutEffect(() => {
    titleField.current?.focus();
    return () => { mounted.current = false; };
  }, []);

  const candidates = p.tasks.filter(t => !isTaskTerminal(t.state) || dependencies.includes(t.id));
  const submit = async (e: Event) => {
    e.preventDefault();
    if (busy) return;
    if (!title.trim() || !prompt.trim()) return setError("Give the " + name + " a name and instructions.");
    const schedule = toSchedule(draft);
    if (plan && !schedule) return setError(draft.kind === "once" ? "Choose a date and time in the future." : "Check the schedule.");
    const data = { prompt: prompt.trim(), project: project || null, agent_id: agent.id };
    setBusy(true);
    setError("");
    try {
      const result = plan
        ? await saveRoutine({ ...data, name: title.trim(), schedule }, editing?.id, machine)
        : await postTask(machine, { ...data, action: "enqueue", title: title.trim(), priority, depends_on: dependencies });
      if (!mounted.current) return;
      if (!result?.ok) return setError(result?.error || "Could not save the " + name + ".");
      p.close();
      if (!plan) void p.onReload();
    } catch {
      setError("Could not reach the server.");
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  return (
    <Group title={(editing ? "Edit " : "New ") + name + " for " + agent.name}>
      <form class="aw-form" onSubmit={submit}>
        <FormField label={plan ? "Plan name" : "Job name"} id="aw-name">
          <input id="aw-name" ref={titleField} class="field" required maxLength={plan ? 120 : 140} value={title}
            onInput={e => setTitle(e.currentTarget.value)} />
        </FormField>
        <FormField label="Instructions" id="aw-prompt">
          <textarea id="aw-prompt" class="field" rows={3} required maxLength={plan ? 32768 : 16000}
            value={prompt} onInput={e => setPrompt(e.currentTarget.value)} />
        </FormField>
        <div class="aw-fields">
          <FormField label="Project" id="aw-project">
            <select id="aw-project" class="r-sel" value={project} onChange={e => setProject(e.currentTarget.value)}>
              <option value="">No project</option>
              {project && !projects.some(x => x.path === project) && <option value={project}>{shortPathName(project, projects)}</option>}
              {projects.map(x => <option key={x.path} value={x.path} title={x.path}>{x.name}</option>)}
            </select>
          </FormField>
          {!plan && <FormField label="Priority" id="aw-priority">
            <select id="aw-priority" class="r-sel" value={priority} onChange={e => setPriority(e.currentTarget.value as TaskPriority)}>
              {(["urgent", "high", "normal", "low"] as const).map(k => <option key={k} value={k}>{priorityLabel(k)}</option>)}
            </select>
          </FormField>}
          {plan && <ScheduleFields machine={machine} draft={draft} onChange={setDraft} />}
        </div>
        {!plan && candidates.length > 0 && (
          <details class="aw-deps">
            <summary>Wait for other jobs{dependencies.length ? " · " + dependencies.length + " selected" : ""}</summary>
            <div>
              {candidates.map(t => <label key={t.id} class="check-row">
                <input type="checkbox" checked={dependencies.includes(t.id)}
                  disabled={dependencies.length >= 16 && !dependencies.includes(t.id)}
                  onChange={e => setDependencies(e.currentTarget.checked ? [...dependencies, t.id] : dependencies.filter(id => id !== t.id))} />
                {t.title}
              </label>)}
            </div>
          </details>
        )}
        <Banners err={error} />
        <div class="aw-actions">
          <button class="pill main" type="submit" disabled={busy}>{busy ? "Saving…" : editing ? "Save changes" : plan ? "Create plan" : "Queue job"}</button>
          <button class="pill" type="button" disabled={busy} onClick={p.close}>Cancel</button>
        </div>
      </form>
    </Group>
  );
}

const days = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

function ScheduleFields({ machine, draft: d, onChange }: {
  machine: string; draft: ScheduleDraft; onChange(d: ScheduleDraft): void;
}) {
  const patch = (changes: Partial<ScheduleDraft>) => onChange({ ...d, ...changes });
  const [preview, setPreview] = useState("");
  const schedule = toSchedule(d);
  useEffect(() => {
    setPreview("");
    if (!schedule || schedule.kind === "manual") return;
    let active = true;
    const id = setTimeout(async () => {
      const r = await postApiJson(machine, "/api/routines", { action: "preview_schedule", schedule });
      if (active) setPreview(r.ok && r.next_run_at ? "Next run · " + formatClockStamp(r.next_run_at) + " (your time)" : r.error || "");
    }, 200);
    return () => { active = false; clearTimeout(id); };
  }, [machine, JSON.stringify(schedule)]);

  return <>
    <FormField label="Schedule" id="aw-kind">
      <select id="aw-kind" class="r-sel" value={d.kind} onChange={e => {
        const kind = e.currentTarget.value as Schedule["kind"];
        const days = kind === "daily" ? [] : kind === "weekly" && !d.days.length ? [1] : d.days;
        patch({ kind, days });
      }}>
        <option value="daily">Daily</option>
        <option value="weekly">Weekly</option>
        <option value="interval">Interval</option>
        <option value="once">Once</option>
        <option value="cron">Cron</option>
        <option value="manual">Manual</option>
      </select>
    </FormField>
    {(d.kind === "daily" || d.kind === "weekly") && <FormField label="Server time" id="aw-time">
      <input type="time" class="field" required id="aw-time" value={d.time} onInput={e => patch({ time: e.currentTarget.value })} />
    </FormField>}
    {d.kind === "interval" && <FormField label="Every (minutes)" id="aw-minutes">
      <input type="number" class="field" required min={1} max={43200} id="aw-minutes" value={d.minutes} onInput={e => patch({ minutes: e.currentTarget.value })} />
    </FormField>}
    {d.kind === "once" && <FormField label="Date and time (local)" id="aw-once">
      <input type="datetime-local" class="field" required step={1} id="aw-once" value={d.once} onInput={e => patch({ once: e.currentTarget.value })} />
    </FormField>}
    {d.kind === "cron" && <FormField label="Cron (server time)" id="aw-cron">
      <input class="field" required placeholder="0 9 * * 1-5" id="aw-cron" value={d.expr} onInput={e => patch({ expr: e.currentTarget.value })} />
    </FormField>}
    {(d.kind === "weekly" || (d.kind === "daily" && d.days.length > 0)) &&
      <div class="aw-days" role="group" aria-label="Days of the week">
        {days.map((day, i) => {
          const selected = d.days.includes(i);
          return <button key={day} type="button" class={"pill sm" + (selected ? " on" : "")}
            aria-label={day} aria-pressed={selected} onClick={() => {
              const next = selected ? d.days.filter(x => x !== i) : [...d.days, i].sort((a, b) => a - b);
              if (next.length) patch({ days: next });
            }}>{day.slice(0, 3)}</button>;
        })}
      </div>}
    {preview && <p class="aw-preview" role="status">{preview}</p>}
  </>;
}
