/* Project scripts: repo scripts from fridae.json / t3.json, local scripts, running servers and their ports.
   Shown in the project strip, with a compact running-servers pill in the chat bar. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { cell } from "../store";
import "./projectScripts.css";

export type ProjectScript = {
  id: string;
  name: string;
  command: string;
  icon: string;
  runOnWorktreeCreate: boolean;
  async: boolean;
  stopOnSettle: boolean;
  runOnSettle: boolean;
  previewUrl?: string | null;
  source?: string | null;
};

export type ScriptRun = {
  run_id: string;
  script_id: string;
  name: string;
  icon: string;
  project: string;
  cwd: string;
  chat_id?: string | null;
  branch?: string | null;
  command: string;
  pid?: number | null;
  status: string;
  exit_code?: number | null;
  started_at: number;
  ended_at?: number | null;
  ports: number[];
  preview_url?: string | null;
  stop_on_settle: boolean;
  output: string[];
};

type Entry = {
  scripts: ProjectScript[];
  runs: ScriptRun[];
  configFile: string | null;
  loaded: boolean;
  error?: string;
};

const EMPTY: Entry = { scripts: [], runs: [], configFile: null, loaded: false };
const scriptsCell = cell<Record<string, Entry>>({});

function patchEntry(project: string, patch: Partial<Entry>) {
  const all = scriptsCell.get();
  const cur = all[project] || EMPTY;
  scriptsCell.set({ ...all, [project]: { ...cur, ...patch } });
}

async function refreshScripts(project: string) {
  if (!project) return;
  try {
    const r = await api("/api/project-scripts?project=" + encodeURIComponent(project));
    if (r && r.ok !== false) {
      patchEntry(project, {
        scripts: Array.isArray(r.scripts) ? r.scripts : [],
        runs: Array.isArray(r.runs) ? r.runs : [],
        configFile: r.config_file ?? null,
        loaded: true,
        error: undefined,
      });
    } else {
      patchEntry(project, { loaded: true, error: (r && r.error) || "Could not load project scripts." });
    }
  } catch {
    patchEntry(project, { loaded: true, error: "Could not reach fridae." });
  }
}

/** Live `project_scripts` events from the server: update the run at once, then refresh its details. */
export function onProjectScriptsEvent(e: any) {
  const project = e && e.project;
  if (!project) return;
  const all = scriptsCell.get();
  const cur = all[project];
  if (!cur) return;
  const runs = cur.runs.map((r) =>
    r.run_id === e.run_id
      ? { ...r, status: typeof e.status === "string" ? e.status : r.status, ports: Array.isArray(e.ports) ? e.ports : r.ports }
      : r,
  );
  scriptsCell.set({ ...all, [project]: { ...cur, runs } });
  void refreshScripts(project);
}

function useProjectScripts(project: string): Entry {
  const all = scriptsCell.use();
  const entry = project ? all[project] : undefined;
  useEffect(() => {
    if (!project) return;
    void refreshScripts(project);
    const onVis = () => {
      if (!document.hidden) void refreshScripts(project);
    };
    document.addEventListener("visibilitychange", onVis);
    return () => document.removeEventListener("visibilitychange", onVis);
  }, [project]);
  const running = !!entry?.runs.some((r) => r.status === "running");
  useEffect(() => {
    if (!project || !running) return;
    const t = window.setInterval(() => {
      if (!document.hidden) void refreshScripts(project);
    }, 3000);
    return () => window.clearInterval(t);
  }, [project, running]);
  return entry || EMPTY;
}

const ICONS = ["play", "test", "lint", "configure", "build", "debug"] as const;

function ScriptIcon({ icon, size = 14 }: { icon: string; size?: number }) {
  const props = {
    width: size,
    height: size,
    viewBox: "0 0 24 24",
    fill: "none",
    stroke: "currentColor",
    "stroke-width": 1.6,
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
    "aria-hidden": "true",
  } as any;
  switch (icon) {
    case "test":
      return (
        <svg {...props}>
          <path d="M9 3h6M10 3v6l-5.2 8.3A2 2 0 0 0 6.5 21h11a2 2 0 0 0 1.7-3.7L14 9V3" />
          <path d="M7.5 15h9" />
        </svg>
      );
    case "lint":
      return (
        <svg {...props}>
          <path d="m4 12.5 5 5L20 6.5" />
        </svg>
      );
    case "configure":
      return (
        <svg {...props}>
          <path d="M5 3v5m0 4v9M12 3v10m0 4v4M19 3v3m0 4v11" />
          <circle cx="5" cy="10" r="2" />
          <circle cx="12" cy="15" r="2" />
          <circle cx="19" cy="8" r="2" />
        </svg>
      );
    case "build":
      return (
        <svg {...props}>
          <path d="M21 8 12 3 3 8l9 5 9-5Z" />
          <path d="M3 8v8l9 5 9-5V8" />
          <path d="M12 13v8" />
        </svg>
      );
    case "debug":
      return (
        <svg {...props}>
          <rect x="8" y="6" width="8" height="12" rx="4" />
          <path d="M8 10H4M8 14H4M8 18l-3 2M16 10h4M16 14h4M16 18l3 2M9 5 7 3M15 5l2-2M12 6v12" />
        </svg>
      );
    case "play":
    default:
      return (
        <svg {...props}>
          <path d="M8 5.5v13l10.5-6.5Z" />
        </svg>
      );
  }
}

function RunStatus({ status }: { status: string }) {
  if (status === "running")
    return (
      <span class="pds-st" aria-label="Running" title="Running">
        <span class="pds-pulse" />
      </span>
    );
  if (status === "ok")
    return (
      <span class="pds-st ok" aria-label="Finished" title="Finished">
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="m5 12.5 4.5 4.5L19 7" />
        </svg>
      </span>
    );
  if (status === "failed")
    return (
      <span class="pds-st failed" aria-label="Failed" title="Failed">
        <span class="pds-dot bad" />
      </span>
    );
  return (
    <span class="pds-st" aria-label="Stopped" title="Stopped">
      <span class="pds-dot" />
    </span>
  );
}

type FormState = {
  id: string;
  name: string;
  command: string;
  icon: string;
  runOnWorktreeCreate: boolean;
  wait: boolean;
  stopOnSettle: boolean;
  runOnSettle: boolean;
  previewUrl: string;
};

const BLANK: FormState = {
  id: "",
  name: "",
  command: "",
  icon: "play",
  runOnWorktreeCreate: false,
  wait: false,
  stopOnSettle: false,
  runOnSettle: false,
  previewUrl: "",
};

export function ProjectScripts({ project, chatId }: { project: string; chatId?: string }) {
  const entry = useProjectScripts(project);
  const [open, setOpen] = useState(false);
  const [logs, setLogs] = useState<Record<string, boolean>>({});
  const [busy, setBusy] = useState("");
  const [err, setErr] = useState("");
  const [form, setForm] = useState<FormState>(BLANK);
  const [editId, setEditId] = useState<string | null>(null);

  useEffect(() => {
    setOpen(false);
    setErr("");
    setForm(BLANK);
    setEditId(null);
    setLogs({});
  }, [project]);

  const runningIds = new Set(entry.runs.filter((r) => r.status === "running").map((r) => r.script_id));

  const post = async (payload: any) => {
    try {
      return await api("/api/project-scripts", payload);
    } catch {
      return { ok: false, error: "Could not reach fridae." };
    }
  };

  const applyReply = (r: any) => {
    if (r && r.ok && Array.isArray(r.scripts)) {
      patchEntry(project, {
        scripts: r.scripts,
        runs: Array.isArray(r.runs) ? r.runs : entry.runs,
        configFile: r.config_file ?? null,
        loaded: true,
        error: undefined,
      });
    }
  };

  const runScript = async (s: ProjectScript) => {
    if (busy) return;
    setErr("");
    setBusy("run");
    try {
      const r = await post({ action: "run", project, scriptId: s.id, ...(chatId ? { chat: chatId } : {}) });
      if (!r || !r.ok) {
        setErr((r && r.error) || "Could not start the script.");
        return;
      }
      await refreshScripts(project);
    } finally {
      setBusy("");
    }
  };

  const stopRun = async (id: string) => {
    setErr("");
    const r = await post({ action: "stop", runId: id });
    if (!r || !r.ok) setErr((r && r.error) || "Could not stop the script.");
    await refreshScripts(project);
  };

  const clearRun = async (id: string) => {
    setErr("");
    await post({ action: "clear", runId: id });
    setLogs((cur) => {
      if (!(id in cur)) return cur;
      const next = { ...cur };
      delete next[id];
      return next;
    });
    await refreshScripts(project);
  };

  const resetForm = () => {
    setForm(BLANK);
    setEditId(null);
  };

  const startEdit = (s: ProjectScript) => {
    setEditId(s.id);
    setForm({
      id: s.id,
      name: s.name,
      command: s.command,
      icon: ICONS.includes(s.icon as any) ? s.icon : "play",
      runOnWorktreeCreate: !!s.runOnWorktreeCreate,
      wait: s.async === false,
      stopOnSettle: !!s.stopOnSettle,
      runOnSettle: !!s.runOnSettle,
      previewUrl: s.previewUrl || "",
    });
    setOpen(true);
  };

  const removeScript = async (s: ProjectScript) => {
    setErr("");
    setBusy("remove");
    try {
      const r = await post({ action: "save", project, remove: true, id: s.id });
      if (!r || !r.ok) {
        setErr((r && r.error) || "Could not delete the script.");
        return;
      }
      applyReply(r);
      if (editId === s.id) resetForm();
    } finally {
      setBusy("");
    }
  };

  const saveScript = async (ev: Event) => {
    ev.preventDefault();
    if (busy || !form.name.trim() || !form.command.trim()) return;
    setErr("");
    setBusy("save");
    try {
      const r = await post({
        action: "save",
        project,
        script: {
          id: editId || form.id || "",
          name: form.name.trim(),
          command: form.command.trim(),
          icon: form.icon,
          runOnWorktreeCreate: form.runOnWorktreeCreate,
          async: !form.wait,
          stopOnSettle: form.stopOnSettle,
          runOnSettle: form.runOnSettle,
          previewUrl: form.previewUrl.trim() || null,
        },
      });
      if (!r || !r.ok) {
        setErr((r && r.error) || "Could not save the script.");
        return;
      }
      applyReply(r);
      resetForm();
    } finally {
      setBusy("");
    }
  };

  const setField = (patch: Partial<FormState>) => setForm((cur) => ({ ...cur, ...patch }));

  if (!project) return null;

  return (
    <div class="pds" id="pd-scripts">
      <div class="pds-bar">
        <span class="pds-label">Project scripts</span>
        <div class="pds-list">
          {entry.loaded && entry.scripts.length === 0 && <span class="pds-empty">No scripts yet</span>}
          {entry.scripts.map((s) => {
            const live = runningIds.has(s.id);
            return (
              <button
                type="button"
                key={s.id}
                class={"pd-btn sm pds-run-btn" + (live ? " live" : "")}
                title={s.command}
                disabled={!!busy || live}
                onClick={() => void runScript(s)}
              >
                <ScriptIcon icon={s.icon} />
                <span>{s.name}</span>
                {live && <span class="pds-live-dot" aria-hidden="true" />}
              </button>
            );
          })}
        </div>
        <button
          type="button"
          class="pd-btn sm quiet pds-edit-btn"
          id="pds-edit"
          aria-expanded={open}
          onClick={() => {
            setOpen(!open);
            setErr("");
            if (open) resetForm();
          }}
        >
          {open ? "Done" : entry.scripts.length ? "Edit" : "+ Scripts"}
        </button>
      </div>

      {err && (
        <p class="pds-err" role="alert">
          {err}
        </p>
      )}

      <div
        class={"pd-grow pds-grow" + (open ? " open" : "")}
        id="pd-scripts-editor"
        inert={!open}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.stopPropagation();
            setOpen(false);
          }
        }}
      >
        <div class="pd-in">
          <div class="pd-grow-inner pds-editor">
            <div class="pds-ed-head">
              <span class="pds-ed-title">Project scripts</span>
              <span class="pds-ed-hint">{entry.configFile ? "Repo config: " + entry.configFile : "No fridae.json or t3.json in this project"}</span>
              <button type="button" class="pd-btn sm quiet" onClick={() => setOpen(false)}>
                Done
              </button>
            </div>

            {entry.scripts.length > 0 ? (
              <div class="pds-ed-list">
                {entry.scripts.map((s) => (
                  <div class="pds-ed-row" key={s.id}>
                    <span class="pds-ed-ico">
                      <ScriptIcon icon={s.icon} />
                    </span>
                    <div class="pds-ed-info">
                      <div class="pds-ed-name">
                        <b>{s.name}</b>
                        <code>{s.command}</code>
                      </div>
                    </div>
                    <span class={"pds-source" + (s.source === "local" ? " local" : "")}>{s.source || "repo"}</span>
                    {s.source === "local" && (
                      <div class="pds-ed-acts">
                        <button type="button" class="pd-btn sm quiet" onClick={() => startEdit(s)}>
                          Edit
                        </button>
                        <button type="button" class="pd-btn sm quiet pds-danger" disabled={busy === "remove"} onClick={() => void removeScript(s)}>
                          Delete
                        </button>
                      </div>
                    )}
                  </div>
                ))}
              </div>
            ) : (
              <p class="pds-ed-empty">Add a script here, or put one in fridae.json / t3.json to share it with the repo.</p>
            )}

            <form class="pds-form" onSubmit={saveScript}>
              <div class="pds-form-head">
                <span>{editId ? "Edit script" : "Add script"}</span>
                {editId && (
                  <button type="button" class="pd-btn sm quiet" onClick={resetForm}>
                    Cancel edit
                  </button>
                )}
              </div>
              <div class="pds-fields">
                <label class="pds-field">
                  <span>Name</span>
                  <input
                    class="pd-input"
                    value={form.name}
                    maxLength={60}
                    required
                    placeholder="Dev server"
                    onInput={(e) => setField({ name: (e.currentTarget as HTMLInputElement).value })}
                  />
                </label>
                <label class="pds-field">
                  <span>Command</span>
                  <input
                    class="pd-input pds-mono"
                    value={form.command}
                    maxLength={2000}
                    required
                    placeholder="npm run dev"
                    onInput={(e) => setField({ command: (e.currentTarget as HTMLInputElement).value })}
                  />
                </label>
                <label class="pds-field pds-field-sm">
                  <span>Icon</span>
                  <select class="pd-input" value={form.icon} onChange={(e) => setField({ icon: (e.currentTarget as HTMLSelectElement).value })}>
                    {ICONS.map((i) => (
                      <option value={i}>{i}</option>
                    ))}
                  </select>
                </label>
                <label class="pds-field">
                  <span>
                    Preview URL <em>optional</em>
                  </span>
                  <input
                    class="pd-input pds-mono"
                    type="url"
                    value={form.previewUrl}
                    placeholder="http://localhost:3000"
                    onInput={(e) => setField({ previewUrl: (e.currentTarget as HTMLInputElement).value })}
                  />
                </label>
              </div>
              <div class="pds-toggles">
                <label class="pds-toggle">
                  <input
                    type="checkbox"
                    checked={form.runOnWorktreeCreate}
                    onChange={(e) => setField({ runOnWorktreeCreate: (e.currentTarget as HTMLInputElement).checked })}
                  />
                  <span>Run on new worktree</span>
                </label>
                <label class={"pds-toggle" + (form.runOnWorktreeCreate ? "" : " dim")} title="Wait for this script to finish before the AI starts">
                  <input
                    type="checkbox"
                    checked={form.wait}
                    disabled={!form.runOnWorktreeCreate}
                    onChange={(e) => setField({ wait: (e.currentTarget as HTMLInputElement).checked })}
                  />
                  <span>Wait before AI starts</span>
                </label>
                <label class="pds-toggle">
                  <input
                    type="checkbox"
                    checked={form.stopOnSettle}
                    onChange={(e) => setField({ stopOnSettle: (e.currentTarget as HTMLInputElement).checked })}
                  />
                  <span>Stop on settle</span>
                </label>
                <label class="pds-toggle">
                  <input
                    type="checkbox"
                    checked={form.runOnSettle}
                    onChange={(e) => setField({ runOnSettle: (e.currentTarget as HTMLInputElement).checked })}
                  />
                  <span>Run on settle</span>
                </label>
              </div>
              <div class="pds-form-foot">
                <button type="submit" class="pd-btn primary sm" disabled={!!busy || !form.name.trim() || !form.command.trim()}>
                  {busy === "save" ? "Saving…" : editId ? "Update script" : "Save script"}
                </button>
              </div>
            </form>
          </div>
        </div>
      </div>

      {entry.runs.length > 0 && (
        <div class="pds-runs" id="pds-runs">
          <div class="pds-runs-head">Servers &amp; runs</div>
          {entry.runs.map((r) => {
            const openLogs = !!logs[r.run_id];
            const running = r.status === "running";
            const output = (r.output || []).join("\n");
            return (
              <div class={"pds-run" + (running ? " running" : "")} key={r.run_id}>
                <div class="pds-run-main">
                  <RunStatus status={r.status} />
                  <span class="pds-run-name" title={r.command}>
                    {r.name}
                  </span>
                  {r.branch && (
                    <span class="pds-branch" title={r.branch}>
                      {r.branch}
                    </span>
                  )}
                  {r.ports.map((port) => (
                    <a class="pds-port" key={port} href={"http://localhost:" + port} target="_blank" rel="noopener noreferrer" title={"Open http://localhost:" + port}>
                      :{port}
                    </a>
                  ))}
                  {r.preview_url && (
                    <a class="pd-btn sm quiet pds-open" href={r.preview_url} target="_blank" rel="noopener noreferrer" title={r.preview_url}>
                      Open
                    </a>
                  )}
                  <div class="pds-run-acts">
                    <button
                      type="button"
                      class="pd-btn sm quiet"
                      aria-expanded={openLogs}
                      disabled={!output}
                      onClick={() => setLogs((cur) => ({ ...cur, [r.run_id]: !cur[r.run_id] }))}
                    >
                      Logs
                    </button>
                    {running ? (
                      <button type="button" class="pd-btn sm quiet pds-danger" onClick={() => void stopRun(r.run_id)}>
                        Stop
                      </button>
                    ) : (
                      <button type="button" class="pd-btn sm quiet" onClick={() => void clearRun(r.run_id)}>
                        Clear
                      </button>
                    )}
                  </div>
                </div>
                <div class={"pds-logs-grow" + (openLogs ? " open" : "")} inert={!openLogs}>
                  <div>
                    <pre class="pds-logs">{output || "No output."}</pre>
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

/** Compact pill in the chat bar while a project script is running; hidden when none are. */
export function RunningServersPill({ project, chatId, onOpen }: { project: string; chatId?: string; onOpen?: () => void }) {
  const entry = useProjectScripts(project);
  const running = entry.runs.filter((r) => r.status === "running");
  if (!project || running.length === 0) return null;
  const first = running[0];
  const port = first.ports && first.ports.length ? first.ports[0] : null;
  const label = running.length === 1 ? first.name + (port ? " :" + port : "") : running.length + " running";
  const title = running.map((r) => r.name + (r.ports && r.ports.length ? " :" + r.ports.join(", :") : "")).join("\n");
  return (
    <button type="button" class="pds-pill" id="pds-pill" data-chat={chatId || ""} title={title} aria-label={title} onClick={onOpen}>
      <span class="pds-pulse" aria-hidden="true" />
      <span class="pds-pill-name">{label}</span>
    </button>
  );
}
