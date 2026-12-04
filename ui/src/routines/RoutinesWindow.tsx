/* Surface 2: Director Hub (#rd) — Overview (Director hero + autonomous bots), Jobs, Plans & watches,
   Connections, and Skills & marketplace. Strictly discovers headless Linux servers only. */
import type { JSX } from "preact";
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { aiName } from "../ai";
import { host } from "../host";
import { store, useStore } from "../store";
import { Brand } from "../ui/Brand";
import { Chevron } from "../ui/icons";
import { Switch } from "../ui/Switch";
import { closeRoutines } from "../windows";
import { SchedulePicker } from "./SchedulePicker";
import { AgentsTab, TaskQueueTab } from "../agents/AgentsHub";
import { IntegrationsTab } from "../agents/IntegrationsTab";
import { MarketplaceTab } from "../agents/MarketplaceTab";
import {
  deriveAgentStatus,
  isTaskActive,
  loadServerAgents,
  loadTasks,
  syncMachineKnowledge,
  type ServerAgent,
  type ServerAgentLimits,
  type TaskItem,
} from "../agents/agents";
import {
  findDirectorAgent,
  openDirectorChat,
  sendToDirector,
  useHeadlessServers,
} from "../agents/servers";
import { at, bare } from "../remote/route";
import {
  clearRoutineRuns,
  createRoutine,
  deleteRoutine,
  formatClockStamp,
  formatDuration,
  formatRelativeFuture,
  loadRoutines,
  resetRoutineCircuit,
  runRoutineNow,
  setRoutinesMachine,
  stopRoutine,
  testPreCheck,
  toggleRoutine,
  updateRoutine,
  type PreCheckMode,
  type PreCheckTestResult,
  type Routine,
  type Schedule,
} from "./routines";

type Tab = "overview" | "jobs" | "plans" | "connections" | "skills" | "edit";

function normalizeTab(raw: string | null | undefined, hasServer: boolean): Tab {
  if (raw === "skills" || raw === "marketplace") return "skills";
  if (!hasServer) return "skills";
  if (!raw || raw === "overview" || raw === "agents") return "overview";
  if (raw === "jobs" || raw === "queue") return "jobs";
  if (raw === "plans" || raw === "all") return "plans";
  if (raw === "connections" || raw === "integrations") return "connections";
  if (raw === "edit") return "edit";
  return "overview";
}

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

const svg = (d: JSX.Element) => (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    {d}
  </svg>
);

const I = {
  director: svg(<><circle cx="8" cy="8" r="5.5" /><circle cx="8" cy="8" r="1.8" fill="currentColor" stroke="none" /></>),
  jobs: svg(<><rect x="2.2" y="2.5" width="11.6" height="11" rx="2" /><path d="M5.5 6h5M5.5 9h5M5.5 12h3" /></>),
  plans: svg(<><circle cx="8" cy="8" r="5.5" /><path d="M8 5v3.2l2.2 1.3" /></>),
  connections: svg(<path d="M6 2.5v3M10 2.5v3M4 5.5h8v2a4 4 0 0 1-8 0zM8 11.5v2" />),
  skills: svg(<><path d="M2.5 5.5 4 2.5h8l1.5 3M2.5 5.5h11v7.5a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1z" /><path d="M6 8.5h4" /></>),
  plus: svg(<path d="M8 3v10M3 8h10" />),
  play: svg(<path d="M5 3.5 12.5 8 5 12.5z" fill="currentColor" stroke="none" />),
  stop: svg(<rect x="4" y="4" width="8" height="8" rx="1.2" fill="currentColor" stroke="none" />),
  chat: svg(<path d="M2.5 4A1.5 1.5 0 0 1 4 2.5h8A1.5 1.5 0 0 1 13.5 4v5.5A1.5 1.5 0 0 1 12 11H7l-3 2.5V11a1.5 1.5 0 0 1-1.5-1.5z" />),
};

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

export function RoutinesWindow() {
  const open = useStore((s) => s.routinesOpen);
  const requestedTab = useStore((s) => s.routinesTab);
  const snap = useStore((s) => s.routines);
  const projects = useStore((s) => s.projects);
  const ais = useStore((s) => s.ais);
  const curProj = useStore((s) => s.curProj);
  const webMode = useStore((s) => !!s.status?.web_mode);

  const { servers, primary, loading: serversLoading } = useHeadlessServers();
  const [selectedServerId, setSelectedServerId] = useState<string | null>(null);

  const activeServer = useMemo(() => {
    if (!servers.length) return null;
    if (selectedServerId !== null) {
      const found = servers.find((s) => s.id === selectedServerId);
      if (found) return found;
    }
    return primary;
  }, [servers, primary, selectedServerId]);

  const hasServer = !!activeServer;
  const machine = activeServer ? activeServer.id : "";

  const [tab, setTab] = useState<Tab>(() => normalizeTab(requestedTab, hasServer));
  const userPickedTabRef = useRef(false);
  const pickTab = (next: Tab) => {
    userPickedTabRef.current = true;
    if (next !== "jobs") setQueueForAgent(null);
    setTab(next);
  };

  const [serverAgents, setServerAgents] = useState<ServerAgent[]>([]);
  const [agentLimits, setAgentLimits] = useState<ServerAgentLimits | undefined>(undefined);
  const [tasks, setTasks] = useState<TaskItem[]>([]);
  const [hubLoading, setHubLoading] = useState(false);
  const [hubErr, setHubErr] = useState("");
  const [queueForAgent, setQueueForAgent] = useState<string | null>(null);
  const hubReqRef = useRef(0);
  const prevMachineRef = useRef<string | null>(null);

  const [syncBusy, setSyncBusy] = useState(false);
  const [syncNote, setSyncNote] = useState("");
  const [talkBusy, setTalkBusy] = useState(false);
  const [askText, setAskText] = useState("");
  const [askBusy, setAskBusy] = useState(false);
  const [askErr, setAskErr] = useState("");
  const [expandedRuns, setExpandedRuns] = useState<Record<string, boolean>>({});

  /* Plan/watch editor state */
  const [draft, setDraft] = useState<Draft>(EMPTY_DRAFT);
  const [availableSkills, setAvailableSkills] = useState<string[]>([]);
  const [skillInput, setSkillInput] = useState("");
  const [noteOpen, setNoteOpen] = useState(false);
  const [npKey, setNpKey] = useState("");
  const [npVal, setNpVal] = useState("");
  const [npErr, setNpErr] = useState("");
  const [err, setErr] = useState("");
  const [actionErr, setActionErr] = useState("");
  const [pendingIds, setPendingIds] = useState<Record<string, boolean>>({});
  const [busy, setBusy] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [pcTesting, setPcTesting] = useState(false);
  const [pcResult, setPcResult] = useState<PreCheckTestResult | null>(null);
  const pcReqRef = useRef(0);
  const [nowSecs, setNowSecs] = useState(() => Math.floor(Date.now() / 1000));

  /* Honor requestedTab on open and reset user-pick flag on close. */
  useEffect(() => {
    if (!open) {
      userPickedTabRef.current = false;
      setQueueForAgent(null);
      setAskErr("");
      return;
    }
    const next = normalizeTab(requestedTab, hasServer);
    if (requestedTab === "skills" || requestedTab === "marketplace") {
      userPickedTabRef.current = true;
    }
    setTab(next);
  }, [open, requestedTab]);

  /* When a headless server finishes probing while the modal is open, land on the requested/default tab. */
  useEffect(() => {
    if (!open) return;
    if (hasServer && !userPickedTabRef.current) {
      setTab(normalizeTab(requestedTab, true));
    }
  }, [open, hasServer, requestedTab]);

  const reloadHub = async (targetMachine = machine) => {
    const reqId = ++hubReqRef.current;
    setHubLoading(true);
    setHubErr("");
    try {
      const [agRes, tqRes] = await Promise.all([
        loadServerAgents(targetMachine),
        loadTasks(targetMachine),
        loadRoutines(targetMachine),
      ]);
      if (hubReqRef.current !== reqId) return;
      if (agRes.ok) {
        setServerAgents(agRes.agents);
        if (agRes.limits) setAgentLimits(agRes.limits);
      }
      if (tqRes.ok) setTasks(tqRes.tasks);
      if (agRes.ok === false || tqRes.ok === false) {
        setHubErr(agRes.error || tqRes.error || "Could not reach server.");
      }
    } finally {
      if (hubReqRef.current === reqId) setHubLoading(false);
    }
  };

  const selectServer = (nextId: string) => {
    if (nextId === machine) return;
    hubReqRef.current += 1;
    prevMachineRef.current = nextId;
    setSelectedServerId(nextId);
    store.set({ routines: null });
    setServerAgents([]);
    setTasks([]);
    setQueueForAgent(null);
    setHubErr("");
    setAskErr("");
    setSyncNote("");
    setExpandedRuns({});
    if (tab === "edit") setTab("plans");
  };

  useEffect(() => {
    if (!open) return;
    setErr("");
    setActionErr("");
    setSyncNote("");
    setConfirmDelete(false);

    if (!hasServer) {
      hubReqRef.current += 1;
      prevMachineRef.current = null;
      setRoutinesMachine("");
      store.set({ routines: null });
      setServerAgents([]);
      setTasks([]);
      setHubErr("");
      const target = document.querySelector("#rt-list button.on") as HTMLElement | null;
      host.panelOpened(target);
      return;
    }

    if (prevMachineRef.current !== machine) {
      prevMachineRef.current = machine;
      hubReqRef.current += 1;
      store.set({ routines: null });
      setServerAgents([]);
      setTasks([]);
      setQueueForAgent(null);
      setHubErr("");
      setExpandedRuns({});
      if (tab === "edit") setTab("plans");
    }

    setRoutinesMachine(machine);
    void reloadHub(machine);
    const target = document.querySelector("#rt-list button.on") as HTMLElement | null;
    host.panelOpened(target);

    const onRefresh = () => { void reloadHub(machine); };
    window.addEventListener("fridae-agents-refresh", onRefresh);
    const id = setInterval(() => setNowSecs(Math.floor(Date.now() / 1000)), 15_000);
    return () => {
      hubReqRef.current += 1;
      window.removeEventListener("fridae-agents-refresh", onRefresh);
      clearInterval(id);
    };
  }, [open, hasServer, machine]);

  useEffect(() => {
    if (!open) return;
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape") return;
      const el = ev.target instanceof Element ? ev.target : null;
      if (confirmDelete) {
        ev.preventDefault();
        ev.stopPropagation();
        setConfirmDelete(false);
        return;
      }
      if (el && el.closest("#rd input, #rd textarea, #rd select")) {
        ev.preventDefault();
        ev.stopPropagation();
        (el as HTMLElement).blur();
      }
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [open, confirmDelete]);

  useEffect(() => {
    if (!open || !hasServer || tab !== "edit") return;
    let alive = true;
    const qs = draft.project ? `?path=${encodeURIComponent(bare(draft.project))}` : "";
    api(at(machine, "/api/skill-list" + qs)).then((r: any) => {
      if (!alive || !r || !Array.isArray(r.skills)) return;
      const names = r.skills.map((x: any) => (typeof x === "string" ? x : x && (x.id || x.name))).filter(Boolean);
      setAvailableSkills(names);
    }, () => {});
    return () => { alive = false; };
  }, [open, hasServer, tab, draft.project, machine]);

  const routines = hasServer && snap ? snap.routines : [];
  const editedRoutine = useMemo(() => (draft.id ? routines.find((r) => r.id === draft.id) || null : null), [routines, draft.id]);
  const machineProjects = useMemo(
    () => projects.filter((p) => (machine ? p.machine === machine : !p.machine)),
    [projects, machine]
  );

  if (!open) return null;

  const effectiveTab: Tab = hasServer ? tab : "skills";

  const projName = (path?: string | null) => {
    if (!path) return "All workspace";
    const found = projects.find((p) => p.path === path);
    return found ? found.name : path.split(/[\\/]/).pop() || path;
  };

  const defaultProj =
    curProj && projects.some((p) => p.path === curProj && (machine ? p.machine === machine : !p.machine))
      ? curProj
      : "";

  const openNew = () => {
    pcReqRef.current += 1;
    setDraft({ ...EMPTY_DRAFT(), project: defaultProj });
    setNoteOpen(false);
    setConfirmDelete(false);
    setPcTesting(false);
    setPcResult(null);
    setSkillInput("");
    setNpKey("");
    setNpVal("");
    setErr("");
    setNpErr("");
    pickTab("edit");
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
    pickTab("edit");
  };

  const openChat = (chatId?: string | null) => {
    if (!chatId) return;
    closeRoutines();
    host.openChatById(chatId);
  };

  const handleTalkToDirector = async () => {
    if (!hasServer || talkBusy) return;
    setTalkBusy(true);
    setAskErr("");
    try {
      const res = await openDirectorChat(machine);
      if (!res.ok) setAskErr(res.error || "Could not open Director chat.");
    } finally {
      setTalkBusy(false);
    }
  };

  const handleTellDirector = async (e: Event) => {
    e.preventDefault();
    const msg = askText.trim();
    if (!hasServer || !msg || askBusy) return;
    setAskBusy(true);
    setAskErr("");
    try {
      const res = await sendToDirector(machine, msg);
      if (res.ok) {
        setAskText("");
      } else {
        setAskErr(res.error || "Could not send message to Director.");
      }
    } finally {
      setAskBusy(false);
    }
  };

  const saveDraft = async (e: Event) => {
    e.preventDefault();
    if (!draft.name.trim()) { setErr("Give this plan or watch a name."); return; }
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
      if (res && res.ok) setTab("plans");
      else setErr((res && res.error) || "Could not save plan.");
    } finally {
      setBusy(false);
    }
  };

  const addSkillTag = (raw: string) => {
    const clean = raw.trim().replace(/^\/+/, "");
    if (!clean || draft.skills.includes(clean)) return;
    setDraft({ ...draft, skills: [...draft.skills, clean] });
  };

  const toggleSkill = (name: string) => {
    if (draft.skills.includes(name)) setDraft({ ...draft, skills: draft.skills.filter((s) => s !== name) });
    else setDraft({ ...draft, skills: [...draft.skills, name] });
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

  const handleNotepadAdd = () => {
    const k = npKey.trim();
    if (!k) { setNpErr("Enter a key name."); return; }
    if (k.length > 80 || k.includes("\n") || k.includes("\r")) { setNpErr("Key must be 1 to 80 single-line characters."); return; }
    const enc = new TextEncoder();
    if (enc.encode(npVal).length > 16 * 1024) { setNpErr("Each notepad value can hold at most 16 KB."); return; }
    const next = { ...draft.notepad, [k]: npVal };
    if (Object.keys(next).length > 64) { setNpErr("Notepad allows at most 64 keys."); return; }
    const total = Object.entries(next).reduce((acc, [key, val]) => acc + enc.encode(key).length + enc.encode(val).length, 0);
    if (total > 64 * 1024) { setNpErr("Notepad exceeds the 64 KB limit."); return; }
    setDraft({ ...draft, notepad: next });
    setNpKey("");
    setNpVal("");
    setNpErr("");
  };

  const handleNotepadDel = (k: string) => {
    const next = { ...draft.notepad };
    delete next[k];
    setDraft({ ...draft, notepad: next });
    setNpErr("");
  };

  const toggleUpstream = (upId: string) => {
    if (draft.context_from.includes(upId)) {
      setDraft({ ...draft, context_from: draft.context_from.filter((x) => x !== upId) });
    } else if (draft.context_from.length < 8) {
      setDraft({ ...draft, context_from: [...draft.context_from, upId] });
    }
  };

  const runPreCheckTest = async () => {
    const cmd = draft.pre_check.trim();
    if (!cmd) return;
    const req = ++pcReqRef.current;
    setPcTesting(true);
    setPcResult(null);
    try {
      const res = await testPreCheck(cmd, draft.project || null, machine);
      if (pcReqRef.current === req) setPcResult(res);
    } finally {
      if (pcReqRef.current === req) setPcTesting(false);
    }
  };

  const doSync = async () => {
    if (!machine || syncBusy) return;
    setSyncBusy(true);
    setSyncNote("");
    try {
      const r = await syncMachineKnowledge(machine);
      setSyncNote(r.ok ? `Synced (${r.pulled || 0} pulled, ${r.pushed || 0} pushed)` : (r.error || "Sync failed"));
    } finally {
      setSyncBusy(false);
    }
  };

  const director = findDirectorAgent(serverAgents);
  const directorStatus = director ? deriveAgentStatus(director, tasks) : "idle";
  const openQueueCount = tasks.filter((t) => t.state === "queued" || isTaskActive(t.state) || t.state === "blocked").length;
  const runningJobsCount = tasks.filter((t) => isTaskActive(t.state)).length;
  const activePlansCount = routines.filter((r) => r.enabled).length;
  const botCount = director
    ? serverAgents.filter((a) => a.id !== director.id).length
    : serverAgents.length;

  const heroDotClass =
    directorStatus === "circuit_open" ? "is-err"
    : directorStatus === "working" || runningJobsCount > 0 ? "busy"
    : "ok";

  const directorModelLabel = director
    ? `${director.ai ? aiName(director.ai) : "Default AI"}${director.model ? ` · ${director.model}` : ""}`
    : "Default AI";

  const heroSummary = [
    directorModelLabel,
    botCount > 0 ? `${botCount} autonomous bot${botCount === 1 ? "" : "s"}` : "Ready to spawn bots",
    openQueueCount > 0 ? `${openQueueCount} open job${openQueueCount === 1 ? "" : "s"}` : null,
    activePlansCount > 0 ? `${activePlansCount} active plan${activePlansCount === 1 ? "" : "s"}` : null,
  ].filter(Boolean).join(" · ");

  const crumbRoot = activeServer && activeServer.id ? activeServer.name : "Director";
  const crumbLabel =
    effectiveTab === "overview" ? "Overview"
    : effectiveTab === "jobs" ? "Jobs"
    : effectiveTab === "plans" ? "Plans & watches"
    : effectiveTab === "connections" ? "Connections"
    : effectiveTab === "skills" ? "Skills & marketplace"
    : draft.id ? (draft.name || "Edit plan") : "New plan";

  const skillOptions = [...new Set([...availableSkills, ...draft.skills])].sort((a, b) => a.localeCompare(b));
  const noteBytes = bytesOfNotepad(draft.notepad);

  return (
    <>
      <nav class="st-nav rt-nav" aria-label="Director navigation">
        <div class="side-head" data-drag><Brand /></div>
        <div class="st-nav-in" id="rt-list">
          {/* Single headless server: clean static server pill */}
          {servers.length === 1 && activeServer && (
            <div class="dir-srv-pill" title={`Connected to ${activeServer.name}`}>
              <span class="rt-dot ok" aria-hidden="true"></span>
              <span class="dir-srv-name">{activeServer.name}</span>
              <span class="dir-srv-tag">24/7 Linux</span>
            </div>
          )}

          {/* Multiple headless servers: clean switcher list (headless Linux servers ONLY) */}
          {servers.length > 1 && (
            <div class="st-group rt-mach-group">
              <h3 id="rt-g-mach">Servers</h3>
              <ul class="st-menu" role="group" aria-labelledby="rt-g-mach">
                {servers.map((srv) => (
                  <li key={srv.id || "local"}>
                    <button
                      class={machine === srv.id ? "on" : ""}
                      id={"rt-mach-" + (srv.id || "local")}
                      onClick={() => selectServer(srv.id)}
                    >
                      <span class="rt-dot ok" aria-hidden="true"></span>
                      <span>{srv.name}</span>
                      <small class="rt-nav-n">24/7</small>
                    </button>
                  </li>
                ))}
              </ul>
            </div>
          )}

          <ul class="st-menu">
            {hasServer && (
              <>
                <li>
                  <button
                    id="rt-tab-overview"
                    class={effectiveTab === "overview" ? "on" : ""}
                    aria-current={effectiveTab === "overview" ? "page" : undefined}
                    onClick={() => pickTab("overview")}
                  >
                    {I.director}
                    <span>Overview</span>
                    {serverAgents.length ? <small class="rt-nav-n">{serverAgents.length}</small> : null}
                  </button>
                </li>
                <li>
                  <button
                    id="rt-tab-jobs"
                    class={effectiveTab === "jobs" ? "on" : ""}
                    aria-current={effectiveTab === "jobs" ? "page" : undefined}
                    onClick={() => pickTab("jobs")}
                  >
                    {I.jobs}
                    <span>Jobs</span>
                    {openQueueCount ? <small class="rt-nav-n">{openQueueCount}</small> : null}
                  </button>
                </li>
                <li>
                  <button
                    id="rt-tab-plans"
                    class={effectiveTab === "plans" || effectiveTab === "edit" ? "on" : ""}
                    aria-current={effectiveTab === "plans" || effectiveTab === "edit" ? "page" : undefined}
                    onClick={() => pickTab("plans")}
                  >
                    {I.plans}
                    <span>Plans &amp; watches</span>
                    {routines.length ? <small class="rt-nav-n">{routines.length}</small> : null}
                  </button>
                </li>
                <li>
                  <button
                    id="rt-tab-connections"
                    class={effectiveTab === "connections" ? "on" : ""}
                    aria-current={effectiveTab === "connections" ? "page" : undefined}
                    onClick={() => pickTab("connections")}
                  >
                    {I.connections}
                    <span>Connections</span>
                  </button>
                </li>
              </>
            )}
            <li>
              <button
                id="rt-tab-skills"
                class={effectiveTab === "skills" ? "on" : ""}
                aria-current={effectiveTab === "skills" ? "page" : undefined}
                onClick={() => pickTab("skills")}
              >
                {I.skills}
                <span>Skills &amp; marketplace</span>
              </button>
            </li>
          </ul>

          {!hasServer && (
            <p class="ag-nav-note">
              {serversLoading
                ? "Checking paired Linux servers…"
                : "Director, autonomous bots, jobs, plans, and connections run on a paired headless Linux server (fridae-headless). Pair one in Settings › Other computers."}
            </p>
          )}
        </div>
      </nav>

      <div class="st-main">
        <header class="st-head" data-drag>
          <nav aria-label="Director breadcrumb">
            <ol class="st-crumb">
              <li>{crumbRoot}</li>
              <li aria-hidden="true" class="st-sep">{Chevron}</li>
              <li aria-current="page">{crumbLabel}</li>
            </ol>
          </nav>
          {syncNote && <span class="st-head-note">{syncNote}</span>}
          <span class="grow"></span>
          {!webMode && hasServer && machine && (
            <button type="button" class="pill sm" id="rt-sync-btn" disabled={syncBusy} onClick={doSync}>
              {syncBusy ? "Syncing…" : "Sync knowledge"}
            </button>
          )}
          {hasServer && (
            <button type="button" class="pill sm main" id="rt-talk-btn" disabled={talkBusy} onClick={() => void handleTalkToDirector()}>
              {I.chat}<span>{talkBusy ? "Opening…" : "Talk to Director"}</span>
            </button>
          )}
        </header>

        <div class="su-body">
          <div class="st-page wide rt-page" key={effectiveTab + ":" + machine + ":" + (draft.id || "")}>
            {hubErr && <div class="rt-err-banner" role="alert">{hubErr}</div>}

            {hasServer && effectiveTab === "overview" && (
              <div class="dir-overview">
                <section class="dir-hero">
                  <div class="dir-hero-top">
                    <div class="dir-hero-info">
                      <div class="dir-hero-title">
                        <span class={"dir-hero-dot " + heroDotClass} aria-hidden="true"></span>
                        <h1>Director on {activeServer!.name}</h1>
                        <span class="rt-chip-meta is-mono">24/7</span>
                      </div>
                      <p class="dir-hero-sub">{heroSummary}</p>
                    </div>
                    <button
                      type="button"
                      class="pill main"
                      disabled={talkBusy}
                      onClick={() => void handleTalkToDirector()}
                    >
                      {I.chat}<span>{talkBusy ? "Opening…" : "Talk to Director"}</span>
                    </button>
                  </div>

                  <form class="dir-ask" onSubmit={handleTellDirector}>
                    <input
                      type="text"
                      class="field dir-ask-in"
                      aria-label="Tell Director"
                      placeholder="Tell Director to spawn a bot, queue a job, add a watch, or remember a tidbit..."
                      value={askText}
                      disabled={askBusy}
                      onInput={(e) => setAskText((e.target as HTMLInputElement).value)}
                    />
                    <button type="submit" class="pill sm main" disabled={askBusy || !askText.trim()}>
                      {askBusy ? "Sending…" : "Send"}
                    </button>
                  </form>
                  {askErr && <p class="rt-card-err" role="alert">{askErr}</p>}
                </section>

                <AgentsTab
                  directorView
                  machine={machine}
                  agents={serverAgents}
                  tasks={tasks}
                  loading={hubLoading}
                  limits={agentLimits}
                  onReload={() => reloadHub(machine)}
                  onOpenChat={openChat}
                  onQuickQueueForAgent={(aid) => {
                    setQueueForAgent(aid);
                    pickTab("jobs");
                  }}
                />
              </div>
            )}

            {hasServer && effectiveTab === "jobs" && (
              <TaskQueueTab
                machine={machine}
                agents={serverAgents}
                tasks={tasks}
                loading={hubLoading}
                defaultAgentId={queueForAgent}
                onReload={() => reloadHub(machine)}
                onOpenChat={openChat}
              />
            )}

            {hasServer && effectiveTab === "plans" && (
              <div class="dir-plans">
                <div class="dir-sec-head">
                  <div class="st-title">
                    <h1>Plans &amp; Watches</h1>
                    <p>Recurring checks and watches managed by Director and its bots. Tell Director in chat to add, change, or pause any of these.</p>
                  </div>
                  <button type="button" class="pill sm quiet" id="rt-new-btn" onClick={openNew}>
                    {I.plus}<span>Add manually</span>
                  </button>
                </div>

                {actionErr && <div class="rt-err-banner" role="alert">{actionErr}</div>}

                {routines.length === 0 ? (
                  <section class="rt-empty compact">
                    <p>
                      No scheduled plans or watches yet. Tell Director something like{" "}
                      &ldquo;every weekday at 9am check my PRs and ping Discord&rdquo; &mdash; or add one manually.
                    </p>
                  </section>
                ) : (
                  <div class="rt-list">
                    {routines.map((r) => {
                      const running = !!(r.running_chat_id || r.last_status === "running");
                      const st = statusClass(r);
                      const effMin = r.effective_interval_minutes || null;
                      const baseMin = r.schedule.kind === "interval" ? r.schedule.every_minutes : null;
                      const backedOff = !!(r.watch_backoff && (r.backoff_step || 0) > 0 && effMin && baseMin && effMin > baseMin);
                      const failThresh = r.max_consecutive_failures ?? 3;
                      const fails = r.consecutive_failures || 0;
                      const runs = r.runs || [];
                      const runsOpen = !!expandedRuns[r.id];
                      const nextTxt = r.circuit_open ? "Paused by circuit breaker"
                        : !r.enabled ? "Paused"
                        : r.last_status === "quota_hold" ? `Held until limit resets (${formatRelativeFuture(r.next_run_at, nowSecs) || "soon"})`
                        : r.next_run_at ? `Next ${formatRelativeFuture(r.next_run_at, nowSecs)} · ${formatClockStamp(r.next_run_at)}`
                        : "Manual only";

                      return (
                        <article class={"rt-card" + (r.enabled ? "" : " off")} key={r.id}>
                          <div class="rt-card-top">
                            <div class="rt-card-title">
                              <span class={"rt-dot " + st} aria-hidden="true"></span>
                              <h3>{r.name}</h3>
                              <span class={"rt-badge " + st}>{statusLabel(running ? "running" : r.circuit_open ? "circuit_open" : r.last_status)}</span>
                              {r.full_auto && <span class="rt-chip-meta">Full auto</span>}
                              {r.pre_check && <span class="rt-chip-meta" title={r.pre_check}>Pre-check</span>}
                              {backedOff && <span class="rt-chip-meta is-warn" title={`Watch backoff active (tier ${r.backoff_step}/3)`}>Backoff {effMin}m</span>}
                              {r.worktree && <span class="rt-chip-meta" title={r.worktree_branch || "Isolated git worktree"}>Worktree</span>}
                              {(r.context_from?.length || 0) > 0 && <span class="rt-chip-meta">Chained ({r.context_from!.length})</span>}
                              {!r.circuit_open && fails > 0 && failThresh > 0 && (
                                <span class="rt-chip-meta is-warn">Failures {fails}/{failThresh}</span>
                              )}
                              {r.circuit_open && (
                                <span class="rt-chip-meta is-bad">Tripped ({fails}/{failThresh || fails})</span>
                              )}
                            </div>
                            <div class="rt-card-controls">
                              {r.circuit_open && !running && (
                                <button type="button" class="pill sm main" disabled={!!pendingIds[r.id]} onClick={() => void runAction(r.id, () => resetRoutineCircuit(r.id, machine))}>Reset &amp; resume</button>
                              )}
                              {running ? (
                                <button type="button" class="pill sm" disabled={!!pendingIds[r.id]} onClick={() => void runAction(r.id, () => stopRoutine(r.id, machine))}>{I.stop}<span>Stop</span></button>
                              ) : (
                                <button type="button" class="pill sm" disabled={!!pendingIds[r.id]} onClick={() => void runAction(r.id, () => runRoutineNow(r.id, machine))}>{I.play}<span>Run now</span></button>
                              )}
                              {r.last_chat_id && (
                                <button type="button" class="pill sm" onClick={() => openChat(r.last_chat_id)}>{I.chat}<span>Last chat</span></button>
                              )}
                              <button type="button" class="pill sm" onClick={() => openEdit(r)}>Edit</button>
                              <Switch on={r.enabled} disabled={!!pendingIds[r.id]} label={`Enable ${r.name}`} onChange={(on) => runAction(r.id, () => toggleRoutine(r.id, on, machine))} />
                            </div>
                          </div>

                          <p class="rt-card-prompt">{r.prompt}</p>

                          <div class="rt-card-meta">
                            <span class="rt-meta-sched">{r.schedule_label || r.schedule.kind}</span>
                            <span class="rt-sep-dot" aria-hidden="true">·</span>
                            <span>{nextTxt}</span>
                            <span class="rt-sep-dot" aria-hidden="true">·</span>
                            <span>{projName(r.project)}</span>
                            {r.ai && (<><span class="rt-sep-dot" aria-hidden="true">·</span><span>{aiName(r.ai)}{r.model ? ` (${r.model})` : ""}</span></>)}
                            {r.skills.length > 0 && (<><span class="rt-sep-dot" aria-hidden="true">·</span><span>{r.skills.length} skill{r.skills.length === 1 ? "" : "s"}</span></>)}
                            {Object.keys(r.notepad || {}).length > 0 && (<><span class="rt-sep-dot" aria-hidden="true">·</span><span>{Object.keys(r.notepad).length} notepad note{Object.keys(r.notepad).length === 1 ? "" : "s"}</span></>)}
                            {runs.length > 0 && (
                              <>
                                <span class="rt-sep-dot" aria-hidden="true">·</span>
                                <button
                                  type="button"
                                  class="rt-link-btn"
                                  aria-expanded={runsOpen ? "true" : "false"}
                                  onClick={() => setExpandedRuns((prev) => ({ ...prev, [r.id]: !prev[r.id] }))}
                                >
                                  {runsOpen ? "Hide recent runs" : `Recent runs (${runs.length})`}
                                </button>
                              </>
                            )}
                          </div>

                          {r.last_error && (
                            <p class={"rt-card-err" + (r.last_status === "quota_hold" ? " is-hold" : "")}>{r.last_error}</p>
                          )}

                          {runsOpen && runs.length > 0 && (
                            <div class="rt-card-runs">
                              <div class="rt-card-runs-head">
                                <span>Recent runs</span>
                                <button
                                  type="button"
                                  class="rt-link-btn"
                                  onClick={() => void runAction(r.id, () => clearRoutineRuns(r.id, machine))}
                                >
                                  Clear
                                </button>
                              </div>
                              {runs.slice(0, 8).map((run) => {
                                const cls =
                                  run.status === "running" ? "running"
                                  : run.status === "skipped" ? "skipped"
                                  : run.status === "quota_hold" ? "hold"
                                  : run.status === "stopped" ? "paused"
                                  : run.status === "error" ? "is-err"
                                  : "ok";
                                const dur = formatDuration(run.started_at, run.finished_at);
                                return (
                                  <div class="rt-run-row" key={run.id + ":" + run.started_at}>
                                    <div class="rt-run-main">
                                      <div class="rt-run-head">
                                        <span class={"rt-dot " + cls} aria-hidden="true"></span>
                                        <span class={"rt-badge " + cls}>{statusLabel(run.status)}</span>
                                        {run.worktree_branch && <span class="rt-chip-meta is-mono">{run.worktree_branch}</span>}
                                        <span class="rt-run-time">
                                          {formatClockStamp(run.started_at)}{dur ? ` · ${dur}` : ""} · {run.trigger === "manual" ? "Manual" : "Scheduled"}
                                        </span>
                                      </div>
                                      {(run.error || run.summary) && (
                                        <p class={"rt-run-snippet" + (run.status === "quota_hold" ? " is-hold" : run.error ? " is-err" : "")}>
                                          {run.error || run.summary}
                                        </p>
                                      )}
                                    </div>
                                    {run.chat_id && (
                                      <button type="button" class="pill sm" onClick={() => openChat(run.chat_id)}>
                                        {I.chat}<span>Open chat</span>
                                      </button>
                                    )}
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
            )}

            {hasServer && effectiveTab === "connections" && (
              <IntegrationsTab machine={machine} agents={serverAgents} />
            )}

            {effectiveTab === "skills" && (
              <MarketplaceTab
                machine={machine}
                agents={hasServer ? serverAgents : []}
                onSkillsChanged={() => { if (hasServer) void reloadHub(machine); }}
              />
            )}

            {hasServer && effectiveTab === "edit" && (
              <form class="rt-form" onSubmit={saveDraft}>
                <div class="st-title">
                  <h1>{draft.id ? "Edit plan" : "New plan or watch"}</h1>
                  <p>Configure when this recurring check runs, which project and skills it loads, and what persistent notes it keeps across runs.</p>
                </div>

                {err && <div class="rt-err-banner" role="alert">{err}</div>}

                <section class="st-sec">
                  <div class="st-sec-head"><h2>Basics</h2></div>
                  <div class="sg rt-fields">
                    <div class="rt-field">
                      <label for="rt-name">Name</label>
                      <input id="rt-name" type="text" class="field" placeholder="Morning Project Briefing" value={draft.name} onInput={(e) => setDraft({ ...draft, name: (e.target as HTMLInputElement).value })} />
                    </div>
                    <div class="rt-field">
                      <label for="rt-proj">Project folder</label>
                      <select id="rt-proj" class="r-sel" value={draft.project} onChange={(e) => setDraft({ ...draft, project: (e.target as HTMLSelectElement).value })}>
                        <option value="">Default workspace (no specific project)</option>
                        {draft.project && !machineProjects.some((p) => p.path === draft.project) && (
                          <option value={draft.project}>{projName(draft.project)}</option>
                        )}
                        {machineProjects.map((p) => <option key={p.path} value={p.path}>{p.name}</option>)}
                      </select>
                    </div>
                    <div class="rt-field">
                      <label for="rt-prompt">Instructions</label>
                      <textarea id="rt-prompt" class="field rt-textarea" rows={5} placeholder="Describe the recurring check, briefing, or watch..." value={draft.prompt} onInput={(e) => setDraft({ ...draft, prompt: (e.target as HTMLTextAreaElement).value })} />
                    </div>
                  </div>
                </section>

                <section class="st-sec">
                  <div class="st-sec-head"><h2>Schedule</h2></div>
                  <div class="sg rt-fields">
                    <SchedulePicker value={draft.schedule} onChange={(schedule) => setDraft({ ...draft, schedule })} />
                    <div class="rt-field rt-row-split">
                      <div>
                        <label for="rt-grace">Missed schedule catch-up</label>
                        <p class="rt-hint">How long after a missed slot the server should still run this plan after a restart.</p>
                      </div>
                      <select id="rt-grace" class="r-sel rt-select-sm" value={String(draft.grace_minutes)} onChange={(e) => setDraft({ ...draft, grace_minutes: parseInt((e.target as HTMLSelectElement).value, 10) || 0 })}>
                        <option value="0">Never catch up</option>
                        <option value="15">Within 15 minutes</option>
                        <option value="30">Within 30 minutes</option>
                        <option value="60">Within 1 hour</option>
                        <option value="120">Within 2 hours</option>
                        <option value="1440">Within 24 hours</option>
                      </select>
                    </div>
                  </div>
                </section>

                <section class="st-sec">
                  <div class="st-sec-head"><h2>AI, Skills &amp; Safety</h2></div>
                  <div class="sg">
                    <div class="sr">
                      <div class="sr-in">
                        <div class="sr-text"><h3><label for="rt-ai">AI &amp; model pin</label></h3><p>Leave unset to follow the server default AI, or pin a specific model and thinking effort.</p></div>
                        <div class="sr-ctl rt-ai-ctl">
                          <select id="rt-ai" class="r-sel rt-select-sm" value={draft.ai} onChange={(e) => setDraft({ ...draft, ai: (e.target as HTMLSelectElement).value })}>
                            <option value="">Follow default AI</option>
                            {ais.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
                          </select>
                          <input type="text" class="field rt-model-in" placeholder="Model (optional)" aria-label="Optional model override" value={draft.model} onInput={(e) => setDraft({ ...draft, model: (e.target as HTMLInputElement).value })} />
                          <select class="r-sel rt-select-xs" aria-label="Reasoning effort" value={draft.effort} onChange={(e) => setDraft({ ...draft, effort: (e.target as HTMLSelectElement).value })}>
                            <option value="">Default effort</option>
                            <option value="low">Low</option>
                            <option value="medium">Medium</option>
                            <option value="high">High</option>
                          </select>
                        </div>
                      </div>
                    </div>

                    <div class="sr">
                      <div class="rt-field">
                        <div class="rt-field-head">
                          <h3>Attached skills</h3>
                          <span class="rt-hint">Skills attached here stay protected from automatic idle cleanup.</span>
                        </div>
                        {skillOptions.length > 0 && (
                          <div class="rt-chips">
                            {skillOptions.slice(0, 24).map((name) => {
                              const on = draft.skills.includes(name);
                              return <button type="button" key={name} class={"rt-chip" + (on ? " on" : "")} aria-pressed={on ? "true" : "false"} onClick={() => toggleSkill(name)}>/{name}</button>;
                            })}
                          </div>
                        )}
                        <div class="rt-add-inline">
                          <input
                            type="text"
                            class="field"
                            aria-label="Attach skill by name"
                            placeholder="Attach skill by name (e.g. workflow)…"
                            value={skillInput}
                            onInput={(e) => setSkillInput((e.target as HTMLInputElement).value)}
                            onKeyDown={(e) => {
                              if (e.key === "Enter") { e.preventDefault(); addSkillTag(skillInput); setSkillInput(""); }
                            }}
                          />
                          <button type="button" class="pill sm" onClick={() => { addSkillTag(skillInput); setSkillInput(""); }}>Attach</button>
                        </div>
                      </div>
                    </div>

                    <div class="sr">
                      <div class="sr-in">
                        <div class="sr-text"><h3><label for="rt-full">Full auto</label></h3><p>Let this plan run commands and tool calls unattended without waiting for approval.</p></div>
                        <div class="sr-ctl"><Switch id="rt-full" on={draft.full_auto} onChange={(on) => setDraft({ ...draft, full_auto: on })} /></div>
                      </div>
                    </div>

                    <div class="sr">
                      <div class="sr-in">
                        <div class="sr-text"><h3><label for="rt-notify">Notifications</label></h3><p>Show a notification when this plan finishes or fails.</p></div>
                        <div class="sr-ctl"><Switch id="rt-notify" on={draft.notify} onChange={(on) => setDraft({ ...draft, notify: on })} /></div>
                      </div>
                    </div>
                  </div>
                </section>

                <section class="st-sec">
                  <div class="st-sec-head"><h2>Watch Gate, Isolation &amp; Guardrails</h2></div>
                  <div class="sg">
                    <div class="sr">
                      <div class="rt-field">
                        <div class="rt-field-head">
                          <h3><label for="rt-precheck">Zero-token pre-check command</label></h3>
                          <span class="rt-hint">Runs locally before waking an AI. When unchanged or clean, scheduled ticks skip with zero tokens.</span>
                        </div>
                        <div class="rt-add-inline">
                          <input
                            id="rt-precheck"
                            type="text"
                            class="field rt-mono-in"
                            placeholder="e.g. git status --short && git rev-parse --short HEAD"
                            maxLength={512}
                            value={draft.pre_check}
                            onInput={(e) => { pcReqRef.current += 1; setPcTesting(false); setDraft({ ...draft, pre_check: (e.target as HTMLInputElement).value }); setPcResult(null); }}
                          />
                          <button type="button" class="pill sm" disabled={pcTesting || !draft.pre_check.trim()} onClick={runPreCheckTest}>{pcTesting ? "Testing…" : "Test"}</button>
                        </div>
                        {pcResult && (
                          <div class={"rt-pc-res" + (!pcResult.ok || pcResult.timed_out || (pcResult.exit_code ?? 0) !== 0 ? " is-err" : "")} role="status">
                            {pcResult.ok ? (
                              <>
                                <div class="rt-pc-head">
                                  <b>{pcResult.timed_out ? "Timed out (30s)" : `Exit ${pcResult.exit_code}`}</b>
                                  {pcResult.digest && <span>Digest: {pcResult.digest.slice(0, 12)}</span>}
                                  {typeof pcResult.duration_ms === "number" && <span>{pcResult.duration_ms}ms</span>}
                                </div>
                                {pcResult.output && <pre class="rt-pc-out">{pcResult.output}</pre>}
                              </>
                            ) : (
                              <span class="rt-card-err">{pcResult.error || "Pre-check test failed."}</span>
                            )}
                          </div>
                        )}
                      </div>
                    </div>

                    <div class="sr">
                      <div class="sr-in">
                        <div class="sr-text"><h3><label for="rt-pcmode">Pre-check trigger mode</label></h3><p>Wake the AI whenever the command output digest changes, or only when the command exits non-zero.</p></div>
                        <div class="sr-ctl">
                          <select id="rt-pcmode" class="r-sel rt-select-sm" value={draft.pre_check_mode} onChange={(e) => setDraft({ ...draft, pre_check_mode: ((e.target as HTMLSelectElement).value === "on_nonzero" ? "on_nonzero" : "on_change") })}>
                            <option value="on_change">Wake on output change</option>
                            <option value="on_nonzero">Wake on non-zero exit</option>
                          </select>
                        </div>
                      </div>
                    </div>

                    {draft.schedule.kind === "interval" && (
                      <div class="sr">
                        <div class="sr-in">
                          <div class="sr-text"><h3><label for="rt-backoff">Exponential watch backoff</label></h3><p>Automatically step back interval checks (1× → 2× → 5× → 15×) when pre-checks stay unchanged, resetting on the first change.</p></div>
                          <div class="sr-ctl"><Switch id="rt-backoff" on={draft.watch_backoff} onChange={(on) => setDraft({ ...draft, watch_backoff: on })} /></div>
                        </div>
                      </div>
                    )}

                    <div class="sr">
                      <div class="sr-in">
                        <div class="sr-text"><h3><label for="rt-worktree">Isolated git worktree</label></h3><p>{draft.project ? "Run this plan on its own branch so edits never touch your active working tree." : "Pick a git project folder above to isolate edits in a dedicated worktree."}</p></div>
                        <div class="sr-ctl"><Switch id="rt-worktree" disabled={!draft.project} on={!!draft.project && draft.worktree} onChange={(on) => setDraft({ ...draft, worktree: on })} /></div>
                      </div>
                    </div>

                    {routines.some((r) => r.id !== draft.id) && (
                      <div class="sr">
                        <div class="rt-field">
                          <div class="rt-field-head">
                            <h3>Chain context from upstream plans</h3>
                            <span class="rt-hint">Inject latest summary and Notepad entries from selected plans at wake-up.</span>
                          </div>
                          <div class="rt-chips">
                            {routines.filter((r) => r.id !== draft.id).map((up) => {
                              const on = draft.context_from.includes(up.id);
                              const maxed = !on && draft.context_from.length >= 8;
                              return (
                                <button type="button" key={up.id} disabled={maxed} class={"rt-chip" + (on ? " on" : "")} aria-pressed={on ? "true" : "false"} onClick={() => toggleUpstream(up.id)}>
                                  {up.name}
                                </button>
                              );
                            })}
                          </div>
                        </div>
                      </div>
                    )}

                    <div class="sr">
                      <div class="sr-in">
                        <div class="sr-text"><h3><label for="rt-cb">Failure circuit breaker</label></h3><p>Pause the plan and snapshot error state into its Notepad after repeated consecutive failures.</p></div>
                        <div class="sr-ctl">
                          <select id="rt-cb" class="r-sel rt-select-sm" value={String(draft.max_consecutive_failures)} onChange={(e) => setDraft({ ...draft, max_consecutive_failures: parseInt((e.target as HTMLSelectElement).value, 10) || 0 })}>
                            <option value="0">Off</option>
                            <option value="2">Pause after 2 failures</option>
                            <option value="3">Pause after 3 failures</option>
                            <option value="5">Pause after 5 failures</option>
                            <option value="10">Pause after 10 failures</option>
                            {!CB_PRESETS.includes(draft.max_consecutive_failures) && (
                              <option value={String(draft.max_consecutive_failures)}>Pause after {draft.max_consecutive_failures} failures</option>
                            )}
                          </select>
                        </div>
                      </div>
                    </div>

                    <div class="sr">
                      <div class="sr-in">
                        <div class="sr-text"><h3><label for="rt-budget">Run time budget</label></h3><p>Soft checkpoint ceiling per run alongside the 10-minute inactivity watchdog.</p></div>
                        <div class="sr-ctl">
                          <select id="rt-budget" class="r-sel rt-select-sm" value={String(draft.max_run_minutes)} onChange={(e) => setDraft({ ...draft, max_run_minutes: parseInt((e.target as HTMLSelectElement).value, 10) || 0 })}>
                            <option value="0">Inactivity only (10m)</option>
                            <option value="5">5 minutes</option>
                            <option value="10">10 minutes</option>
                            <option value="15">15 minutes</option>
                            <option value="30">30 minutes</option>
                            <option value="60">60 minutes</option>
                            {!BUDGET_PRESETS.includes(draft.max_run_minutes) && (
                              <option value={String(draft.max_run_minutes)}>{draft.max_run_minutes} minutes</option>
                            )}
                          </select>
                        </div>
                      </div>
                    </div>
                  </div>
                </section>

                <section class="st-sec">
                  <div class="st-sec-head">
                    <h2>Notepad ({Object.keys(draft.notepad).length} keys · {Math.ceil(noteBytes / 1024)} / 64 KB)</h2>
                    <button type="button" class="rt-link-btn" aria-expanded={noteOpen ? "true" : "false"} onClick={() => setNoteOpen(!noteOpen)}>{noteOpen ? "Hide" : "Show"}</button>
                  </div>
                  {noteOpen && (
                    <div class="sg rt-fields">
                      <p class="rt-hint">Key-value scratchpad injected into every wake-up so plans remember cursors, last seen PRs, or checkpoints across runs.</p>
                      {Object.entries(draft.notepad).length > 0 && (
                        <div class="rt-np-list">
                          {Object.entries(draft.notepad).map(([k, v]) => (
                            <div class="rt-np-row" key={k}>
                              <code class="rt-np-key">{k}</code>
                              <span class="rt-np-val">{v}</span>
                              <button type="button" class="rt-link-btn danger" aria-label={`Remove notepad entry ${k}`} onClick={() => handleNotepadDel(k)}>Remove</button>
                            </div>
                          ))}
                        </div>
                      )}
                      {npErr && <p class="rt-card-err">{npErr}</p>}
                      <div class="rt-np-add">
                        <input
                          type="text"
                          class="field rt-mono-in"
                          aria-label="Notepad key"
                          placeholder="Key (e.g. last_sha)"
                          value={npKey}
                          onInput={(e) => setNpKey((e.target as HTMLInputElement).value)}
                          onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); handleNotepadAdd(); } }}
                        />
                        <input
                          type="text"
                          class="field"
                          aria-label="Notepad value"
                          placeholder="Value"
                          value={npVal}
                          onInput={(e) => setNpVal((e.target as HTMLInputElement).value)}
                          onKeyDown={(e) => { if (e.key === "Enter") { e.preventDefault(); handleNotepadAdd(); } }}
                        />
                        <button type="button" class="pill sm" onClick={handleNotepadAdd}>Add</button>
                      </div>
                    </div>
                  )}
                </section>

                <div class="rt-form-foot">
                  {draft.id && !confirmDelete && (
                    <button type="button" class="pill danger" onClick={() => setConfirmDelete(true)}>Delete</button>
                  )}
                  {draft.id && confirmDelete && (
                    <div class="rt-confirm-del">
                      <span>Delete this plan?</span>
                      <button type="button" class="pill danger" disabled={busy} onClick={async () => {
                        setBusy(true);
                        try {
                          const res = await deleteRoutine(draft.id!, machine);
                          if (res && res.ok) setTab("plans");
                          else { setErr((res && res.error) || "Could not delete plan."); setConfirmDelete(false); }
                        } finally { setBusy(false); }
                      }}>Confirm delete</button>
                      <button type="button" class="pill sm" onClick={() => setConfirmDelete(false)}>Keep</button>
                    </div>
                  )}
                  <span class="grow"></span>
                  <button type="button" class="pill" onClick={() => setTab("plans")}>Cancel</button>
                  <button type="submit" class="pill main" disabled={busy}>{busy ? "Saving…" : draft.id ? "Save changes" : "Create plan"}</button>
                </div>

                {editedRoutine && editedRoutine.runs.length > 0 && (
                  <section class="st-sec">
                    <div class="st-sec-head"><h2>Recent runs for {editedRoutine.name}</h2></div>
                    <div class="sg rt-runs">
                      {editedRoutine.runs.slice(0, 8).map((run) => (
                        <div class="rt-run-row" key={run.id}>
                          <div class="rt-run-main">
                            <div class="rt-run-head">
                              <span class={"rt-dot " + (run.status === "ok" ? "ok" : run.status === "running" ? "running" : run.status === "skipped" ? "skipped" : run.status === "quota_hold" ? "hold" : run.status === "stopped" ? "paused" : "is-err")} aria-hidden="true"></span>
                              <span class="rt-run-time">{formatClockStamp(run.started_at)} · {statusLabel(run.status)}</span>
                              {run.worktree_branch && <span class="rt-chip-meta is-mono">{run.worktree_branch}</span>}
                            </div>
                            {(run.error || run.summary) && <p class="rt-run-snippet">{run.error || run.summary}</p>}
                          </div>
                          {run.chat_id && (
                            <button type="button" class="pill sm" onClick={() => openChat(run.chat_id)}>{I.chat}<span>Open chat</span></button>
                          )}
                        </div>
                      ))}
                    </div>
                  </section>
                )}
              </form>
            )}
          </div>
        </div>
      </div>
    </>
  );
}
