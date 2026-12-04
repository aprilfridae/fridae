/* Agent Panel (#rd): Pure Agents sidebar on the left (Director pinned at top + specialist agents
   expanding directly into their own chats) + selected agent chat + fold-away Jobs | Plans side drawer. */
import type { JSX, ComponentType } from "preact";
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { api, reqId } from "../api";
import { aiName } from "../ai";
import { host } from "../host";
import { H } from "../chat/host";
import { tlOf, useTick, type Timeline as Tl } from "../chat/chatStore";
import { RowBody } from "../chat/Rows";
import { useAgain, useStore } from "../store";
import { closeRoutines, openSetup } from "../windows";
import { Brand } from "../ui/Brand";
import { X } from "../ui/icons";
import { SideDrawer } from "../ui/SideDrawer";
import { AgentsTab, TaskQueueTab } from "../agents/AgentsHub";
import type { IntegrationsTabProps } from "../agents/IntegrationsTab";
import type { MarketplaceTabProps } from "../agents/MarketplaceTab";
import {
  activeTaskCountForAgent,
  agentStatusClass,
  agentStatusLabel,
  deriveAgentStatus,
  isTaskActive,
  loadServerAgents,
  loadTasks,
  postServerAgent,
  qualifyId,
  type AgentChatSummary,
  type ServerAgent,
  type ServerAgentLimits,
  type TaskItem,
} from "../agents/agents";
import {
  createAgentChat,
  ensureDirectorChat,
  findDirectorAgent,
  registerDirectorChatId,
  sendToDirector,
  useHeadlessServers,
} from "../agents/servers";
import {
  resolveAgentAiModel,
  serverAis,
  serverModelsFor,
  useServerAiCatalog,
} from "../agents/serverModels";
import { at, bare } from "../remote/route";
import { loadRoutines, setRoutinesMachine } from "./routines";
import { PlansPanel } from "./PlansPanel";
import { closePalette } from "../palette/state";

function LazyChunk<P extends Record<string, any>>({
  load,
  props,
}: {
  load: () => Promise<ComponentType<P>>;
  props: P;
}) {
  const [Comp, setComp] = useState<ComponentType<P> | null>(null);
  useEffect(() => {
    let alive = true;
    void load().then((c) => { if (alive) setComp(() => c); });
    return () => { alive = false; };
  }, [load]);
  return Comp ? <Comp {...props} /> : <p class="rt-hint">Loading…</p>;
}

type SideTab = "jobs" | "plans";
type Drawer = "connections" | "skills" | "agent-new" | "agent-edit" | null;

function routeInitialView(raw: string | null | undefined, hasServer: boolean): { side: SideTab; drawer: Drawer } {
  if (raw === "skills" || raw === "marketplace") return { side: "jobs", drawer: "skills" };
  if (raw === "connections" || raw === "integrations") return { side: "jobs", drawer: hasServer ? "connections" : null };
  if (raw === "plans" || raw === "all") return { side: "plans", drawer: null };
  return { side: "jobs", drawer: null };
}

const svg = (d: JSX.Element) => (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    {d}
  </svg>
);

const I = {
  director: svg(<><circle cx="8" cy="8" r="5.5" /><circle cx="8" cy="8" r="1.8" fill="currentColor" stroke="none" /></>),
  chat: svg(<path d="M2.5 4A1.5 1.5 0 0 1 4 2.5h8A1.5 1.5 0 0 1 13.5 4v5.5A1.5 1.5 0 0 1 12 11H7l-3 2.5V11a1.5 1.5 0 0 1-1.5-1.5z" />),
  more: svg(<><circle cx="3.5" cy="8" r="1.15" fill="currentColor" stroke="none" /><circle cx="8" cy="8" r="1.15" fill="currentColor" stroke="none" /><circle cx="12.5" cy="8" r="1.15" fill="currentColor" stroke="none" /></>),
  plus: svg(<path d="M8 3.5v9M3.5 8h9" />),
  chev: <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.2 2l3.4 3-3.4 3" /></svg>,
};

function agentChatsList(agent: ServerAgent, machine: string): { chatId: string; rawId: string; label: string; busy: boolean }[] {
  const list: AgentChatSummary[] = Array.isArray(agent.chats) ? agent.chats : [];
  if (list.length > 0) {
    return list.map((c) => {
      const rawId = bare(c.id);
      return {
        chatId: qualifyId(machine, rawId),
        rawId,
        label: c.name || "Untitled chat",
        busy: !!c.busy,
      };
    });
  }
  const fallbackRaw = bare(agent.standing_chat_id || agent.chat_id || agent.last_chat_id || "");
  if (!fallbackRaw) return [];
  return [{ chatId: qualifyId(machine, fallbackRaw), rawId: fallbackRaw, label: `${agent.name} chat`, busy: false }];
}

export function RoutinesWindow() {
  useTick();
  const again = useAgain();
  const open = useStore((s) => s.routinesOpen);
  const requestedTab = useStore((s) => s.routinesTab);
  const snap = useStore((s) => s.routines);
  const projects = useStore((s) => s.projects);
  const chats = useStore((s) => s.chats);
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

  const [sideTab, setSideTab] = useState<SideTab>(() => routeInitialView(requestedTab, hasServer).side);
  const [drawer, setDrawer] = useState<Drawer>(() => routeInitialView(requestedTab, hasServer).drawer);
  const [menuOpen, setMenuOpen] = useState(false);

  const [serverAgents, setServerAgents] = useState<ServerAgent[]>([]);
  const [agentLimits, setAgentLimits] = useState<ServerAgentLimits | undefined>(undefined);
  const [tasks, setTasks] = useState<TaskItem[]>([]);
  const [hubLoading, setHubLoading] = useState(false);
  const [hubErr, setHubErr] = useState("");
  const [actionBusy, setActionBusy] = useState(false);
  const hubReqRef = useRef(0);

  const [selectedAgentId, setSelectedAgentId] = useState<string | null>(null);
  const [selectedChatId, setSelectedChatId] = useState<string | null>(null);
  const [expandedAgents, setExpandedAgents] = useState<Record<string, boolean>>({});
  const [dirChatId, setDirChatId] = useState<string | null>(null);
  const [chatBootErr, setChatBootErr] = useState("");
  const [askText, setAskText] = useState("");
  const [askBusy, setAskBusy] = useState(false);
  const [askErr, setAskErr] = useState("");
  const streamRef = useRef<HTMLDivElement>(null);
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const moreWrapRef = useRef<HTMLDivElement>(null);
  const moreBtnRef = useRef<HTMLButtonElement>(null);
  const moreMenuRef = useRef<HTMLDivElement>(null);

  const fitComposer = () => {
    const el = composerRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, 160) + "px";
  };

  useEffect(() => {
    if (!open) {
      setMenuOpen(false);
      return;
    }
    const routed = routeInitialView(requestedTab, hasServer);
    setSideTab(routed.side);
    setDrawer(routed.drawer);
  }, [open, requestedTab, hasServer]);

  /* Close overflow menu on outside click, blur, or resize */
  useEffect(() => {
    if (!menuOpen) return;
    const onDown = (ev: MouseEvent) => {
      if (moreWrapRef.current && !moreWrapRef.current.contains(ev.target as Node)) setMenuOpen(false);
    };
    const shut = () => setMenuOpen(false);
    document.addEventListener("mousedown", onDown);
    window.addEventListener("blur", shut);
    window.addEventListener("resize", shut);
    requestAnimationFrame(() => {
      const first = moreMenuRef.current?.querySelector<HTMLButtonElement>("button:not([disabled])");
      first?.focus({ preventScroll: true });
    });
    return () => {
      document.removeEventListener("mousedown", onDown);
      window.removeEventListener("blur", shut);
      window.removeEventListener("resize", shut);
    };
  }, [menuOpen]);

  const reloadHub = async (targetMachine: string, quiet = false) => {
    const req = ++hubReqRef.current;
    if (!quiet) setHubLoading(true);
    try {
      const [agRes, tRes] = await Promise.all([
        loadServerAgents(targetMachine),
        loadTasks(targetMachine),
      ]);
      if (hubReqRef.current !== req) return;
      if (agRes.ok) {
        setServerAgents(agRes.agents);
        if (agRes.limits) setAgentLimits(agRes.limits);
        const dir = findDirectorAgent(agRes.agents);
        const rawDirChat = dir?.standing_chat_id || dir?.chat_id || dir?.last_chat_id || "";
        if (rawDirChat) {
          const qDir = qualifyId(targetMachine, rawDirChat);
          registerDirectorChatId(targetMachine, qDir);
          setDirChatId((prev) => prev || qDir);
        }
      }
      if (tRes.ok) setTasks(tRes.tasks);
      setHubErr(!agRes.ok && agRes.error ? agRes.error : !tRes.ok && tRes.error ? tRes.error : "");
    } finally {
      if (hubReqRef.current === req && !quiet) setHubLoading(false);
    }
  };

  const ensureChatHydrated = async (chatId: string) => {
    const existing = H.agents.get(chatId);
    if (existing && (existing.started || existing.busy || (existing.tl && existing.tl.rows.length > 1))) return;
    const r = await api("/api/open-chat", { id: chatId }).catch(() => null);
    if (r && r.ok && r.snapshot) {
      host.hydrateSnapshot(r.agent || chatId, r.snapshot);
    }
    again();
  };

  useEffect(() => {
    setRoutinesMachine(machine);
    if (!open || !hasServer) {
      if (!hasServer) {
        setServerAgents([]);
        setTasks([]);
        setHubErr("");
        setDirChatId(null);
        setSelectedAgentId(null);
        setSelectedChatId(null);
      }
      return;
    }
    let alive = true;
    void loadRoutines(machine);
    void reloadHub(machine);
    void ensureDirectorChat(machine).then((res) => {
      if (!alive) return;
      if (!res.ok || !res.chatId) {
        setChatBootErr(res.error || "");
        return;
      }
      setChatBootErr("");
      setDirChatId(res.chatId);
      if (res.snapshot && res.snapshot.length) {
        host.hydrateSnapshot(res.chatId, res.snapshot);
      }
      if (res.snapshotAi) {
        const pane = H.agents.get(res.chatId);
        if (pane) pane.ai = res.snapshotAi;
      }
      setSelectedAgentId((prev) => prev || res.agent?.id || "__director__");
      setSelectedChatId((prev) => prev || res.chatId!);
      again();
    });
    const onRefresh = () => { if (alive) void reloadHub(machine, true); };
    window.addEventListener("fridae-agents-refresh", onRefresh);
    const id = setInterval(() => {
      if (!document.hidden && alive) {
        void loadRoutines(machine);
        void reloadHub(machine, true);
      }
    }, 6000);
    return () => {
      alive = false;
      window.removeEventListener("fridae-agents-refresh", onRefresh);
      clearInterval(id);
    };
  }, [open, hasServer, machine]);

  const director = useMemo(() => findDirectorAgent(serverAgents), [serverAgents]);
  const specialistAgents = useMemo(
    () => (director ? serverAgents.filter((a) => a.id !== director.id) : serverAgents),
    [serverAgents, director]
  );

  /* Resolve currently selected agent (defaults to Director). */
  const isDirectorSelected =
    selectedAgentId === null ||
    selectedAgentId === "__director__" ||
    (!!director && selectedAgentId === director.id);

  const selectedAgent: ServerAgent | null = isDirectorSelected
    ? director
    : specialistAgents.find((a) => a.id === selectedAgentId) || director;

  const activeChatId: string | null = useMemo(() => {
    if (isDirectorSelected) return dirChatId;
    if (!selectedAgent) return null;
    const list = agentChatsList(selectedAgent, machine);
    if (selectedChatId && list.some((c) => c.chatId === selectedChatId)) return selectedChatId;
    return list[0]?.chatId || null;
  }, [isDirectorSelected, dirChatId, selectedAgent, selectedChatId, machine]);

  /* Hydrate active chat pane immediately on selection if not yet populated locally. */
  useEffect(() => {
    if (!open || !hasServer || !activeChatId) return;
    void ensureChatHydrated(activeChatId);
  }, [open, hasServer, activeChatId, chats.length]);

  const activeChatPane = activeChatId ? H.agents.get(activeChatId) || null : null;
  const activeTl: Tl | null = activeChatPane ? tlOf(activeChatPane) : null;
  useEffect(() => {
    if (!open || !activeTl) return;
    activeTl.subs.add(again);
    return () => { activeTl.subs.delete(again); };
  }, [open, activeTl, again]);

  const rowCount = activeTl ? activeTl.rows.length : 0;
  useEffect(() => {
    const el = streamRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [open, activeChatId, rowCount]);

  useEffect(() => {
    fitComposer();
  }, [askText, open, activeChatId]);

  useEffect(() => {
    const el = composerRef.current;
    if (!open || !el || typeof ResizeObserver === "undefined") return;
    let lastW = el.clientWidth;
    const ro = new ResizeObserver(() => {
      if (el.clientWidth !== lastW) {
        lastW = el.clientWidth;
        fitComposer();
      }
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [open, hasServer]);

  useEffect(() => {
    if (!open || !drawer) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        setDrawer(null);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, drawer]);

  const editorAgent = drawer === "agent-edit" ? selectedAgent : null;
  const editorAgentId = editorAgent ? editorAgent.id : null;
  const editorRequest = useMemo(() => {
    if (drawer === "agent-new") {
      return {
        mode: "create" as const,
        agent: null,
        onDone: () => setDrawer(null),
      };
    }
    if (drawer === "agent-edit" && editorAgent) {
      return {
        mode: "edit" as const,
        agent: editorAgent,
        onDone: () => setDrawer(null),
      };
    }
    return null;
  }, [drawer, editorAgentId]);

  if (!open) return null;

  const routines = hasServer && snap ? snap.routines : [];
  const openQueueCount = tasks.filter((t) => t.state === "queued" || isTaskActive(t.state) || t.state === "blocked").length;
  const runningJobsCount = tasks.filter((t) => isTaskActive(t.state)).length;
  const directorStatus = director ? deriveAgentStatus(director, tasks) : "idle";
  const dirActiveJobs = director ? activeTaskCountForAgent(director, tasks) : runningJobsCount;
  const selStatus = selectedAgent ? deriveAgentStatus(selectedAgent, tasks) : "idle";
  const selStatusCls = agentStatusClass(selStatus);
  const selPaused = selStatus === "paused";
  const selTripped = selStatus === "circuit_open";

  const selectDirector = () => {
    setSelectedAgentId(director?.id || "__director__");
    setSelectedChatId(dirChatId);
    setAskErr("");
    setChatBootErr("");
  };

  const selectAgent = (agent: ServerAgent, explicitChatId?: string) => {
    setSelectedAgentId(agent.id);
    setExpandedAgents((prev) => ({ ...prev, [agent.id]: true }));
    const chatsFor = agentChatsList(agent, machine);
    const nextChat = explicitChatId || chatsFor[0]?.chatId || null;
    setSelectedChatId(nextChat);
    setAskErr("");
    setChatBootErr("");
  };

  const handleNewAgentChat = async (agent: ServerAgent) => {
    if (actionBusy) return;
    setActionBusy(true);
    setChatBootErr("");
    try {
      const res = await createAgentChat(machine, agent.id);
      if (res.ok && res.chatId) {
        setExpandedAgents((prev) => ({ ...prev, [agent.id]: true }));
        setSelectedAgentId(agent.id);
        setSelectedChatId(res.chatId);
        void reloadHub(machine, true);
      } else {
        setChatBootErr(res.error || "Could not start new chat.");
      }
    } finally {
      setActionBusy(false);
    }
  };

  const togglePaused = async () => {
    if (!selectedAgent || actionBusy) return;
    setActionBusy(true);
    try {
      await postServerAgent(machine, { action: selPaused ? "resume" : "pause", id: selectedAgent.id });
      await reloadHub(machine, true);
    } finally {
      setActionBusy(false);
    }
  };

  const resetCircuit = async () => {
    if (!selectedAgent || actionBusy) return;
    setActionBusy(true);
    try {
      await postServerAgent(machine, { action: "reset_circuit", id: selectedAgent.id });
      await reloadHub(machine, true);
    } finally {
      setActionBusy(false);
    }
  };

  const openChatFull = (chatId?: string | null) => {
    if (!chatId) return;
    closePalette();
    closeRoutines();
    host.openChatById(chatId);
  };

  const submitMessage = async (textOverride?: string) => {
    const msg = (textOverride ?? askText).trim();
    if (!hasServer || !msg || askBusy) return;
    setAskBusy(true);
    setAskErr("");
    try {
      if (isDirectorSelected) {
        const res = await sendToDirector(machine, msg, false);
        if (res.ok) {
          if (!textOverride) setAskText("");
          if (res.chat_id) {
            setDirChatId(res.chat_id);
            setSelectedChatId(res.chat_id);
            await ensureChatHydrated(res.chat_id);
          }
          void reloadHub(machine, true);
        } else {
          setAskErr(res.error || "Could not send message.");
        }
        return;
      }

      if (!selectedAgent) return;
      let targetChatId = activeChatId;
      if (!targetChatId) {
        const created = await createAgentChat(machine, selectedAgent.id);
        if (!created.ok || !created.chatId) {
          setAskErr(created.error || `Could not open chat for ${selectedAgent.name}.`);
          return;
        }
        targetChatId = created.chatId;
        setExpandedAgents((prev) => ({ ...prev, [selectedAgent.id]: true }));
        setSelectedChatId(targetChatId);
      }

      await ensureChatHydrated(targetChatId);
      const sendRes = await api(at(machine, "/api/send"), {
        agent: bare(targetChatId),
        text: msg,
        full: selectedAgent.full_auto !== false,
        ...(selectedAgent.model ? { model: selectedAgent.model } : {}),
        ...(selectedAgent.effort ? { effort: selectedAgent.effort } : {}),
        attachments: [],
        client_request_id: reqId(),
      });
      if (!sendRes || sendRes.ok === false) {
        setAskErr((sendRes && sendRes.error) || "Could not send message.");
        return;
      }
      if (!textOverride) setAskText("");
      await ensureChatHydrated(targetChatId);
      void reloadHub(machine, true);
    } finally {
      setAskBusy(false);
    }
  };

  const stopActive = async () => {
    if (!activeChatId) return;
    await api(at(machine, "/api/stop"), { agent: bare(activeChatId) }).catch(() => null);
  };

  const onMoreMenuKey = (ev: KeyboardEvent) => {
    if (!menuOpen) return;
    const items = [...(moreMenuRef.current?.querySelectorAll<HTMLButtonElement>("button:not([disabled])") || [])];
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    if (ev.key === "Escape") {
      ev.preventDefault();
      ev.stopPropagation();
      setMenuOpen(false);
      moreBtnRef.current?.focus({ preventScroll: true });
    } else if (ev.key === "Tab") {
      setMenuOpen(false);
    } else if (items.length && (ev.key === "ArrowDown" || ev.key === "ArrowUp")) {
      ev.preventDefault();
      items[(i + (ev.key === "ArrowDown" ? 1 : items.length - 1)) % items.length].focus();
    } else if (items.length && (ev.key === "Home" || ev.key === "End")) {
      ev.preventDefault();
      items[ev.key === "Home" ? 0 : items.length - 1].focus();
    }
  };

  const quickPrompts = isDirectorSelected
    ? ["What's running?", "Summarize today"]
    : ["Summarize status", "Check open jobs"];

  const aiCatalog = useServerAiCatalog(machine);
  const [modelSaving, setModelSaving] = useState(false);

  const resolvedModel = resolveAgentAiModel(selectedAgent, activeChatPane?.ai || null, aiCatalog);
  const availableAis = serverAis(aiCatalog);
  const availableModels = serverModelsFor(aiCatalog, resolvedModel.effectiveAi);
  const hasCustomSelectedModel = !!(
    selectedAgent?.model && !availableModels.some(([id]) => id === selectedAgent.model)
  );

  const updateAgentModel = async (nextAi: string, nextModel: string | null) => {
    if (!selectedAgent || modelSaving) return;
    setModelSaving(true);
    setAskErr("");
    try {
      const res = await postServerAgent(machine, {
        action: "update",
        id: selectedAgent.id,
        ai: nextAi || null,
        model: nextModel || null,
      });
      if (!res || res.ok === false) {
        setAskErr((res && res.error) || "Could not update model.");
        return;
      }
      await reloadHub(machine, true);
      if (activeChatId) {
        const snapRes = await api(at(machine, "/api/server-agents"), {
          action: isDirectorSelected ? "director_chat" : "chat_open",
          ...(isDirectorSelected ? {} : { id: selectedAgent.id }),
        }).catch(() => null);
        if (snapRes?.snapshot && snapRes.chat_id) {
          const cid = qualifyId(machine, snapRes.chat_id);
          const pane = H.agents.get(cid);
          if (pane && snapRes.snapshot.ai) pane.ai = snapRes.snapshot.ai;
        }
      }
    } finally {
      setModelSaving(false);
    }
  };

  const agentNameTitle = isDirectorSelected ? (director?.name || "Director") : (selectedAgent?.name || "Agent");
  const visibleRows = activeTl ? activeTl.rows.filter((r) => r.k !== "hello") : [];
  const metaParts: string[] = [];
  if (hasServer) metaParts.push(activeChatPane?.busy ? "Working" : agentStatusLabel(selStatus));
  if (hasServer && selectedAgent) {
    metaParts.push(
      resolvedModel.effectiveModelLabel
        ? `${resolvedModel.effectiveAiLabel} · ${resolvedModel.effectiveModelLabel}`
        : resolvedModel.effectiveAiLabel
    );
  }
  const hasAgentMenuItems = !!(hasServer && selectedAgent);
  const chatBusy = !!activeChatPane?.busy;
  const hasAskText = !!askText.trim();
  const showStop = chatBusy && !hasAskText;

  return (
    <>
      {/* Left .st-nav: Pure Agents sidebar */}
      <nav class="st-nav agp-nav" aria-label="Agents">
        <div class="side-head" data-drag><Brand /></div>
        <div class="st-nav-in agp-nav-in">
          {hasServer && servers.length === 1 && activeServer && (
            <div class="dir-srv-pill" title={`Connected to ${activeServer.name}`}>
              <span class="rt-dot ok" aria-hidden="true"></span>
              <span class="dir-srv-name">{activeServer.name}</span>
              <span class="dir-srv-tag">24/7</span>
            </div>
          )}
          {hasServer && servers.length > 1 && (
            <div class="agp-srv-pick">
              <select
                class="r-sel dir-srv-sel"
                aria-label="Target server"
                value={machine}
                onChange={(e) => {
                  setDirChatId(null);
                  setSelectedAgentId(null);
                  setSelectedChatId(null);
                  setSelectedServerId((e.target as HTMLSelectElement).value);
                }}
              >
                {servers.map((srv) => (
                  <option key={srv.id || "local"} value={srv.id}>{srv.name}</option>
                ))}
              </select>
            </div>
          )}

          {hasServer && (
            <>
              <button
                type="button"
                id="agp-dir-pin"
                class={"agp-dir-pin" + (isDirectorSelected ? " on" : "")}
                aria-current={isDirectorSelected ? "page" : undefined}
                onClick={selectDirector}
              >
                <span class={"dot-live" + (directorStatus === "working" || !!activeChatPane?.busy ? " busy" : "")} aria-hidden="true"></span>
                <span class="agp-dir-copy">
                  <b>{director?.name || "Director"}</b>
                  <small>{dirActiveJobs > 0 ? `${dirActiveJobs} active` : "Standing chat"}</small>
                </span>
              </button>

              <div class="agp-sec-head">
                <span>Agents</span>
                <button
                  type="button"
                  id="agp-add-agent"
                  class="agp-sec-add"
                  title="New agent"
                  aria-label="New agent"
                  onClick={() => setDrawer("agent-new")}
                >
                  {I.plus}
                </button>
              </div>

              <ul class="agp-agent-list" role="list">
                {specialistAgents.length === 0 ? (
                  <li class="agp-empty-nav">
                    <span>No agents yet.</span>
                    <button type="button" class="linkish" onClick={() => setDrawer("agent-new")}>
                      + New agent
                    </button>
                  </li>
                ) : (
                  specialistAgents.map((agent) => {
                    const st = deriveAgentStatus(agent, tasks);
                    const cls = agentStatusClass(st);
                    const agentChats = agentChatsList(agent, machine);
                    const isSelected = !isDirectorSelected && selectedAgent?.id === agent.id;
                    const isExpanded = expandedAgents[agent.id] !== undefined ? expandedAgents[agent.id] : isSelected;
                    const activeJobs = activeTaskCountForAgent(agent, tasks);

                    return (
                      <li key={agent.id} class={"agp-agent-item" + (isSelected ? " sel" : "")}>
                        <div class={"agp-agent-row" + (isSelected ? " on" : "")}>
                          <button
                            type="button"
                            class="agp-tw"
                            aria-expanded={isExpanded ? "true" : "false"}
                            aria-label={(isExpanded ? "Collapse " : "Expand ") + agent.name}
                            onClick={() => setExpandedAgents((prev) => ({ ...prev, [agent.id]: !isExpanded }))}
                          >
                            {I.chev}
                          </button>
                          <button
                            type="button"
                            class="agp-agent-btn"
                            title={agent.role_summary || agent.name}
                            onClick={() => selectAgent(agent)}
                          >
                            <span class={"ag-dot " + cls} aria-hidden="true"></span>
                            <b>{agent.name}</b>
                            {activeJobs > 0 && <small class="agp-badge">{activeJobs}</small>}
                          </button>
                          <button
                            type="button"
                            class="agp-chat-add"
                            title={"New chat with " + agent.name}
                            aria-label={"New chat with " + agent.name}
                            disabled={actionBusy}
                            onClick={(e) => {
                              e.stopPropagation();
                              void handleNewAgentChat(agent);
                            }}
                          >
                            {I.plus}
                          </button>
                        </div>

                        {isExpanded && (
                          <div class="agp-agent-chats" role="group" aria-label={`Chats with ${agent.name}`}>
                            {agentChats.length === 0 ? (
                              <button
                                type="button"
                                class="agp-chat-empty"
                                disabled={actionBusy}
                                onClick={() => void handleNewAgentChat(agent)}
                              >
                                + New chat
                              </button>
                            ) : (
                              agentChats.map((c) => {
                                const isChatOn = isSelected && activeChatId === c.chatId;
                                const livePane = H.agents.get(c.chatId);
                                const isBusy = c.busy || !!livePane?.busy;
                                const displayName = livePane?.name && livePane.name !== "New chat" ? livePane.name : c.label;
                                return (
                                  <button
                                    key={c.chatId}
                                    type="button"
                                    class={"agp-chat-btn" + (isChatOn ? " on" : "")}
                                    aria-current={isChatOn ? "page" : undefined}
                                    onClick={() => selectAgent(agent, c.chatId)}
                                  >
                                    <span class={"agp-chat-dot" + (isBusy ? " busy" : "")} aria-hidden="true"></span>
                                    <span>{displayName}</span>
                                  </button>
                                );
                              })
                            )}
                          </div>
                        )}
                      </li>
                    );
                  })
                )}
              </ul>
            </>
          )}
        </div>
        <div class="st-nav-foot">
          <span class="ver">
            {hasServer
              ? `${serverAgents.length} ${serverAgents.length === 1 ? "agent" : "agents"}`
              : serversLoading ? "Checking…" : "No server"}
          </span>
        </div>
      </nav>

      {/* Right .st-main: Header + conversation + fold-away Jobs | Plans drawer */}
      <div class="st-main agp-main" id="dir-shell">
        <header class="st-head agp-topbar" data-drag>
          <div class="dir-top-left">
            <span class={"ag-dot " + (activeChatPane?.busy ? "working" : selStatusCls)} aria-hidden="true"></span>
            <h1 class="dir-title">{agentNameTitle}</h1>
            {metaParts.length > 0 && (
              <span class="dir-top-meta">{metaParts.join(" · ")}</span>
            )}
          </div>

          <div class="dir-top-actions">
            {hasServer && selectedAgent && selTripped && (
              <button type="button" class="pill sm main" disabled={actionBusy} onClick={() => void resetCircuit()}>
                Reset circuit
              </button>
            )}

            <div class="dir-more-wrap" ref={moreWrapRef} onKeyDown={onMoreMenuKey}>
              <button
                type="button"
                ref={moreBtnRef}
                class="icon"
                aria-label="More actions"
                title="More actions"
                aria-haspopup="menu"
                aria-expanded={menuOpen ? "true" : "false"}
                onClick={() => setMenuOpen((v) => !v)}
              >
                {I.more}
              </button>
              <div
                ref={moreMenuRef}
                class={"menu ctx dir-more-menu" + (menuOpen ? " on" : "")}
                role="menu"
                aria-label="Agent actions"
              >
                {hasServer && selectedAgent && !isDirectorSelected && (
                  <button
                    type="button"
                    role="menuitem"
                    tabIndex={-1}
                    disabled={actionBusy}
                    onClick={() => { setMenuOpen(false); void togglePaused(); }}
                  >
                    {selPaused ? "Resume" : "Pause"}
                  </button>
                )}
                {hasServer && selectedAgent && (
                  <button
                    type="button"
                    role="menuitem"
                    tabIndex={-1}
                    onClick={() => { setMenuOpen(false); setDrawer("agent-edit"); }}
                  >
                    Edit
                  </button>
                )}
                {hasAgentMenuItems && <hr />}
                {hasServer && (
                  <button
                    type="button"
                    role="menuitem"
                    tabIndex={-1}
                    id="rt-tab-connections"
                    onClick={() => { setMenuOpen(false); setDrawer(drawer === "connections" ? null : "connections"); }}
                  >
                    Connections
                  </button>
                )}
                <button
                  type="button"
                  role="menuitem"
                  tabIndex={-1}
                  id="rt-tab-skills"
                  onClick={() => { setMenuOpen(false); setDrawer(drawer === "skills" ? null : "skills"); }}
                >
                  Skills
                </button>
              </div>
            </div>

            <button
              type="button"
              class="icon"
              aria-label="Close"
              title="Close"
              onClick={closeRoutines}
            >
              {X}
            </button>
          </div>
        </header>

        {hubErr && <div class="rt-err-banner dir-banner" role="alert">{hubErr}</div>}

        <div class={"dir-workspace agp-workspace" + (hasServer ? " with-side" : "")}>
          {/* Center pane: Active conversation */}
          <section class="dir-chat-pane" aria-label={`${agentNameTitle} conversation`}>
            {hasServer ? (
              <>
                <div class="dir-stream" ref={streamRef}>
                  {chatBootErr && <div class="rt-err-banner" role="alert">{chatBootErr}</div>}
                  {visibleRows.length > 0 ? (
                    <div class="dir-rows">
                      {visibleRows.map((row) => (
                        <RowBody key={row.id} row={row} />
                      ))}
                    </div>
                  ) : (
                    <div class="dir-welcome">
                      <div class="dir-welcome-orb">{I.director}</div>
                      <h2>{agentNameTitle}</h2>
                      <p>
                        {selectedAgent?.role_summary ||
                          (isDirectorSelected
                            ? "Run jobs, schedule plans, or manage agents."
                            : `Start a thread with ${agentNameTitle}.`)}
                      </p>
                      <div class="dir-suggestions">
                        {quickPrompts.map((p) => (
                          <button
                            key={p}
                            type="button"
                            class="rt-chip"
                            onClick={() => void submitMessage(p)}
                          >
                            {p}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}
                </div>

                {askErr && <p class="rt-card-err dir-ask-err" role="alert">{askErr}</p>}

                <div class="dock dir-dock">
                  <form
                    class="composer dir-composer"
                    onSubmit={(e) => {
                      e.preventDefault();
                      if (showStop) void stopActive();
                      else void submitMessage();
                    }}
                  >
                    <div class="c-write">
                      <textarea
                        ref={composerRef}
                        class="dir-composer-in"
                        rows={1}
                        aria-label={isDirectorSelected ? "Message Director" : `Message ${agentNameTitle}`}
                        placeholder={isDirectorSelected ? "Message Director" : `Message ${agentNameTitle}`}
                        value={askText}
                        disabled={askBusy}
                        onInput={(e) => {
                          setAskText((e.target as HTMLTextAreaElement).value);
                          fitComposer();
                        }}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
                            e.preventDefault();
                            void submitMessage();
                          }
                        }}
                      />
                      <button
                        type={showStop ? "button" : "submit"}
                        class={"send" + (showStop ? " stop" : "")}
                        aria-label={showStop ? "Stop" : "Send"}
                        title={showStop ? "Stop" : "Send"}
                        disabled={!showStop && (askBusy || !hasAskText)}
                        onClick={showStop ? () => void stopActive() : undefined}
                      >
                        <span class="stars" aria-hidden="true"></span>
                        <svg class="i-send" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                          <path d="M8 13V3M3.5 7.5 8 3l4.5 4.5" />
                        </svg>
                        <svg class="i-stop" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                          <rect width="12" height="12" rx="2.5" fill="currentColor" />
                        </svg>
                      </button>
                    </div>
                    {selectedAgent && (
                      <div class="dir-composer-bar">
                        <select
                          id="dir-ai-pick"
                          class="dir-model-sel"
                          aria-label="AI provider"
                          disabled={modelSaving || chatBusy}
                          title={chatBusy ? "Wait for the current reply to finish before switching AI" : "Choose AI provider"}
                          value={resolvedModel.effectiveAi}
                          onChange={(e) => {
                            const nextAi = (e.target as HTMLSelectElement).value;
                            void updateAgentModel(nextAi, null);
                          }}
                        >
                          {availableAis.map(([id, label]) => (
                            <option key={id} value={id}>{label}</option>
                          ))}
                        </select>
                        <select
                          id="dir-model-pick"
                          class="dir-model-sel dir-model-sel-wide"
                          aria-label="Model"
                          disabled={modelSaving}
                          title="Choose model (applies to chat, @director, Telegram, and jobs)"
                          value={selectedAgent.model || ""}
                          onChange={(e) => {
                            const nextModel = (e.target as HTMLSelectElement).value;
                            void updateAgentModel(resolvedModel.effectiveAi, nextModel || null);
                          }}
                        >
                          <option value="">
                            {resolvedModel.defaultModelLabel
                              ? `Default (${resolvedModel.defaultModelLabel})`
                              : "Default model"}
                          </option>
                          {availableModels.map(([id, label]) => (
                            <option key={id} value={id}>{label}</option>
                          ))}
                          {hasCustomSelectedModel && selectedAgent.model && (
                            <option value={selectedAgent.model}>{selectedAgent.model}</option>
                          )}
                        </select>
                        {modelSaving && <span class="dir-model-saving">Saving…</span>}
                      </div>
                    )}
                  </form>
                </div>
              </>
            ) : (
              <div class="dir-local-empty">
                <div class="dir-welcome-orb">{I.director}</div>
                <p>
                  {serversLoading
                    ? "Checking servers…"
                    : webMode
                      ? "Starting agents…"
                      : "Pair a Linux server to run agents."}
                </p>
                <div class="dir-local-actions">
                  <button type="button" class="pill sm main" onClick={() => { closeRoutines(); openSetup("computers"); }}>
                    Pair server
                  </button>
                </div>
              </div>
            )}
          </section>

          {/* Right pane: Fold-away Jobs | Plans side drawer (team board look & spring) */}
          {hasServer && (
            <SideDrawer
              storageKey="dir-side-shut"
              defaultOpen={false}
              badge={openQueueCount}
              label="Jobs and plans"
              openTitle="Show jobs and plans"
              closeTitle="Hide jobs and plans"
              panelId="dir-side-panel"
            >
              <div class="dir-side-tabs" role="tablist" aria-label="Jobs and plans">
                <button
                  type="button"
                  role="tab"
                  id="rt-tab-jobs"
                  aria-selected={sideTab === "jobs" ? "true" : "false"}
                  class={"dir-side-tab" + (sideTab === "jobs" ? " on" : "")}
                  onClick={() => setSideTab("jobs")}
                >
                  Jobs{openQueueCount ? <small>{openQueueCount}</small> : null}
                </button>
                <button
                  type="button"
                  role="tab"
                  id="rt-tab-plans"
                  aria-selected={sideTab === "plans" ? "true" : "false"}
                  class={"dir-side-tab" + (sideTab === "plans" ? " on" : "")}
                  onClick={() => setSideTab("plans")}
                >
                  Plans{routines.length ? <small>{routines.length}</small> : null}
                </button>
              </div>

              <div class="dir-side-body">
                {sideTab === "jobs" && (
                  <TaskQueueTab
                    machine={machine}
                    agents={serverAgents}
                    tasks={tasks}
                    loading={hubLoading}
                    onReload={() => reloadHub(machine)}
                    onOpenChat={openChatFull}
                  />
                )}
                {sideTab === "plans" && (
                  <PlansPanel
                    machine={machine}
                    routines={routines}
                    projects={projects}
                    onOpenChat={openChatFull}
                  />
                )}
              </div>
            </SideDrawer>
          )}
        </div>

        {/* Slide-over drawers: Agent Editor, Connections, Skills */}
        {drawer && (
          <div
            class="dir-drawer-backdrop"
            onClick={(e) => {
              if (e.target === e.currentTarget) setDrawer(null);
            }}
          >
            <section
              class="dir-drawer"
              role="dialog"
              aria-modal="true"
              aria-label={
                drawer === "connections" ? "Connections"
                : drawer === "skills" ? "Skills"
                : drawer === "agent-new" ? "New agent"
                : "Edit agent"
              }
            >
              <header class="dir-drawer-head">
                <h2>
                  {drawer === "connections" ? "Connections"
                  : drawer === "skills" ? "Skills"
                  : drawer === "agent-new" ? "New agent"
                  : `Edit ${selectedAgent?.name || "agent"}`}
                </h2>
                <span class="grow"></span>
                <button type="button" class="icon" aria-label="Close" title="Close" onClick={() => setDrawer(null)}>
                  {X}
                </button>
              </header>

              <div class="dir-drawer-body">
                {drawer === "connections" && hasServer && (
                  <LazyChunk<IntegrationsTabProps>
                    load={() => import("../agents/IntegrationsTab").then((m) => m.IntegrationsTab)}
                    props={{ machine, agents: serverAgents }}
                  />
                )}
                {drawer === "skills" && (
                  <LazyChunk<MarketplaceTabProps>
                    load={() => import("../agents/MarketplaceTab").then((m) => m.MarketplaceTab)}
                    props={{ machine, agents: hasServer ? serverAgents : [], onSkillsChanged: () => { if (hasServer) void reloadHub(machine); } }}
                  />
                )}
                {(drawer === "agent-new" || drawer === "agent-edit") && hasServer && (
                  <AgentsTab
                    machine={machine}
                    agents={serverAgents}
                    tasks={tasks}
                    loading={hubLoading}
                    limits={agentLimits}
                    onReload={() => reloadHub(machine)}
                    onOpenChat={openChatFull}
                    editorRequest={editorRequest}
                  />
                )}
              </div>
            </section>
          </div>
        )}
      </div>
    </>
  );
}
