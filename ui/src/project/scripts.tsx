/* A project's scripts and running servers (fridae.json / t3.json and local ones), and the pill in the chat bar that says
   which servers run. The panel that lists and edits them is ProjectScripts.tsx. */
import { useEffect } from "preact/hooks";
import { api } from "../api";
import { cell } from "../store";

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

export type Entry = {
  scripts: ProjectScript[];
  runs: ScriptRun[];
  configFile: string | null;
  loaded: boolean;
  error?: string;
};

const EMPTY: Entry = { scripts: [], runs: [], configFile: null, loaded: false };
const scriptsCell = cell<Record<string, Entry>>({});

export function patchEntry(project: string, patch: Partial<Entry>) {
  const all = scriptsCell.get();
  const cur = all[project] || EMPTY;
  scriptsCell.set({ ...all, [project]: { ...cur, ...patch } });
}

export async function refreshScripts(project: string) {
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

export function useProjectScripts(project: string): Entry {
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

export function RunningServersPill({ project, chatId, onOpen }: { project: string; chatId?: string; onOpen: () => void }) {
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
