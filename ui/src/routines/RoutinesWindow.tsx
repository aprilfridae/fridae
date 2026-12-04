/* Agent Panel (#rd): Pure Agents sidebar on the left (Director pinned at top + created specialist agents
   expanding directly into ONLY their own chats; zero projects or regular chats) + selected agent chat
   & Jobs | Plans | Memory inspector on the right. */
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
import { at, bare } from "../remote/route";
import { loadRoutines, setRoutinesMachine } from "./routines";
import { MemoryPanel } from "./MemoryPanel";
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

type SideTab = "jobs" | "plans" | "memory";
type Drawer = "connections" | "skills" | "agent-new" | "agent-edit" | null;

function routeInitialView(raw: string | null | undefined, hasServer: boolean): { side: SideTab; drawer: Drawer } {
  if (raw === "skills" || raw === "marketplace") return { side: hasServer ? "jobs" : "memory", drawer: "skills" };
  if (raw === "connections" || raw === "integrations") return { side: hasServer ? "jobs" : "memory", drawer: hasServer ? "connections" : null };
  if (raw === "plans" || raw === "all") return { side: hasServer ? "plans" : "memory", drawer: null };
  if (raw === "memory") return { side: "memory", drawer: null };
  return { side: hasServer ? "jobs" : "memory", drawer: null };
}

const svg = (d: JSX.Element) => (
  <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    {d}
  </svg>
);

const I = {
  director: svg(<><circle cx="8" cy="8" r="5.5" /><circle cx="8" cy="8" r="1.8" fill="currentColor" stroke="none" /></>),
  connections: svg(<path d="M6 2.5v3M10 2.5v3M4 5.5h8v2a4 4 0 0 1-8 0zM8 11.5v2" />),
  skills: svg(<><path d="M2.5 5.5 4 2.5h8l1.5 3M2.5 5.5h11v7.5a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1z" /><path d="M6 8.5h4" /></>),
  chat: svg(<path d="M2.5 4A1.5 1.5 0 0 1 4 2.5h8A1.5 1.5 0 0 1 13.5 4v5.5A1.5 1.5 0 0 1 12 11H7l-3 2.5V11a1.5 1.5 0 0 1-1.5-1.5z" />),
  close: svg(<path d="M4 4l8 8M12 4l-8 8" />),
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

  const [sideTab, setSideTab] = useState<SideTab>(() => routeInitialView(requestedTab, hasServer).side);
  const [drawer, setDrawer] = useState<Drawer>(() => routeInitialView(requestedTab, hasServer).drawer);
  const [queueForAgent, setQueueForAgent] = useState<string | null>(null);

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

  useEffect(() => {
    if (!open) return;
    const routed = routeInitialView(requestedTab, hasServer);
    setSideTab(routed.side);
    setDrawer(routed.drawer);
  }, [open, requestedTab, hasServer]);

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
      setSelectedAgentId((prev) => prev || res.agent?.id || "__director__");
      setSelectedChatId((prev) => prev || res.chatId!);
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
    let alive = true;
    const existing = H.agents.get(activeChatId);
    if (!existing || !existing.started) {
      void api("/api/open-chat", { id: activeChatId }).then((r: any) => {
        if (!alive) return;
        if (r && r.ok && Array.isArray(r.snapshot) && r.snapshot.length) {
          host.hydrateSnapshot(r.agent || activeChatId, r.snapshot);
        }
        again();
      }).catch(() => {});
    }
    return () => { alive = false; };
  }, [open, hasServer, activeChatId, again]);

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

  const editorRequest = useMemo(() => {
    if (drawer === "agent-new") {
      return {
        mode: "create" as const,
        agent: null,
        onDone: () => setDrawer(null),
      };
    }
    if (drawer === "agent-edit" && selectedAgent) {
      return {
        mode: "edit" as const,
        agent: selectedAgent,
        onDone: () => setDrawer(null),
      };
    }
    return null;
  }, [drawer, selectedAgent]);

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
        setChatBootErr(res.error || "Could not start new chat for agent.");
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
            if (!H.agents.get(res.chat_id)) {
              const opened = await api("/api/open-chat", { id: res.chat_id }).catch(() => null);
              if (opened?.ok && Array.isArray(opened.snapshot)) {
                host.hydrateSnapshot(res.chat_id, opened.snapshot);
              }
              again();
            }
          }
          void reloadHub(machine, true);
        } else {
          setAskErr(res.error || "Could not send message to Director.");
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

      const sendRes = await api(at(machine, "/api/send"), {
        agent: bare(targetChatId),
        text: msg,
        id: reqId(),
      });
      if (!sendRes || sendRes.ok === false) {
        setAskErr((sendRes && sendRes.error) || `Could not send message to ${selectedAgent.name}.`);
        return;
      }
      if (!textOverride) setAskText("");
      if (!H.agents.get(targetChatId)) {
        const opened = await api("/api/open-chat", { id: targetChatId }).catch(() => null);
        if (opened?.ok && Array.isArray(opened.snapshot)) {
          host.hydrateSnapshot(targetChatId, opened.snapshot);
        }
        again();
      }
      void reloadHub(machine, true);
    } finally {
      setAskBusy(false);
    }
  };

  const stopActive = async () => {
    if (!activeChatId) return;
    await api(at(machine, "/api/stop"), { agent: bare(activeChatId) }).catch(() => null);
  };

  const quickPrompts = isDirectorSelected
    ? [
        "Summarize active agents and open jobs",
        "Watch main for test failures every morning at 9am",
        "Spawn a PR Reviewer agent for this repository",
      ]
    : [
        `Inspect recent changes and summarize status`,
        `Check open jobs assigned to you`,
      ];

  const effectiveSide: SideTab = hasServer ? sideTab : "memory";
  const agentNameTitle = isDirectorSelected ? (director?.name || "Director") : (selectedAgent?.name || "Agent");
  const visibleRows = activeTl ? activeTl.rows.filter((r) => r.k !== "hello") : [];

  return (
    <>
      {/* Left .st-nav: PURE AGENTS SIDEBAR — ZERO projects, ZERO regular chats */}
      <nav class="st-nav agp-nav" aria-label="Autonomous agents">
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
                aria-label="Target always-on server"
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
                  <small>
                    {dirActiveJobs > 0 ? `${dirActiveJobs} active · Lead` : "Lead · standing chat"}
                  </small>
                </span>
              </button>

              <div class="agp-sec-head">
                <span>Agents</span>
                <button
                  type="button"
                  id="agp-add-agent"
                  class="agp-sec-add"
                  title="Create new autonomous agent"
                  aria-label="Create new autonomous agent"
                  onClick={() => setDrawer("agent-new")}
                >
                  {I.plus}
                </button>
              </div>

              <ul class="agp-agent-list" role="list">
                {specialistAgents.length === 0 ? (
                  <li class="agp-empty-nav">
                    <span>No custom agents yet.</span>
                    <button type="button" class="linkish" onClick={() => setDrawer("agent-new")}>
                      + Create agent
                    </button>
                  </li>
                ) : (
                  specialistAgents.map((agent) => {
                    const st = deriveAgentStatus(agent, tasks);
                    const cls = agentStatusClass(st);
                    const chats = agentChatsList(agent, machine);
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
                            aria-label={(isExpanded ? "Collapse chats of " : "Expand chats of ") + agent.name}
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
                            {chats.length === 0 ? (
                              <button
                                type="button"
                                class="agp-chat-empty"
                                disabled={actionBusy}
                                onClick={() => void handleNewAgentChat(agent)}
                              >
                                + Start first chat
                              </button>
                            ) : (
                              chats.map((c) => {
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
              ? `${serverAgents.length} agent${serverAgents.length === 1 ? "" : "s"}`
              : serversLoading ? "Checking servers…" : "No server paired"}
          </span>
        </div>
      </nav>

      {/* Right .st-main: Selected agent header + live conversation + Jobs | Plans | Memory inspector */}
      <div class="st-main agp-main" id="dir-shell">
        <header class="st-head agp-topbar" data-drag>
          <div class="dir-top-left">
            <span class={"ag-dot " + (activeChatPane?.busy ? "working" : selStatusCls)} aria-hidden="true"></span>
            <h1 class="dir-title">{agentNameTitle}</h1>
            {hasServer && (
              <span class="rt-chip-meta">
                {activeChatPane?.busy ? "Working" : agentStatusLabel(selStatus)}
              </span>
            )}
            {selectedAgent && selectedAgent.ai && (
              <span class="rt-chip-meta is-mono">
                {aiName(selectedAgent.ai)}{selectedAgent.model ? ` · ${selectedAgent.model}` : ""}
              </span>
            )}
          </div>

          <div class="dir-top-actions">
            {hasServer && selectedAgent && selTripped && (
              <button type="button" class="pill sm main" disabled={actionBusy} onClick={() => void resetCircuit()}>
                Reset circuit
              </button>
            )}
            {hasServer && selectedAgent && (
              <>
                <button
                  type="button"
                  class="pill sm"
                  onClick={() => {
                    setQueueForAgent(selectedAgent.id);
                    setSideTab("jobs");
                  }}
                >
                  {I.plus}<span>Queue job</span>
                </button>
                {!isDirectorSelected && (
                  <button type="button" class="pill sm" disabled={actionBusy} onClick={() => void togglePaused()}>
                    {selPaused ? "Resume" : "Pause"}
                  </button>
                )}
                <button type="button" class="pill sm" onClick={() => setDrawer("agent-edit")}>
                  Edit
                </button>
              </>
            )}
            {hasServer && (
              <button
                type="button"
                id="rt-tab-connections"
                class={"pill sm " + (drawer === "connections" ? "main" : "quiet")}
                onClick={() => setDrawer(drawer === "connections" ? null : "connections")}
              >
                {I.connections}<span>Connections</span>
              </button>
            )}
            <button
              type="button"
              id="rt-tab-skills"
              class={"pill sm " + (drawer === "skills" ? "main" : "quiet")}
              onClick={() => setDrawer(drawer === "skills" ? null : "skills")}
            >
              {I.skills}<span>Skills</span>
            </button>
            {hasServer && activeChatId && (
              <button
                type="button"
                id="rt-talk-btn"
                class="pill sm"
                title="Open this conversation full-screen"
                onClick={() => openChatFull(activeChatId)}
              >
                {I.chat}<span>Full chat</span>
              </button>
            )}
            <button
              type="button"
              class="pill sm"
              aria-label="Close Agent Panel"
              onClick={closeRoutines}
            >
              {I.close}<span>Done</span>
            </button>
          </div>
        </header>

        {hubErr && <div class="rt-err-banner dir-banner" role="alert">{hubErr}</div>}

        <div class="dir-workspace agp-workspace">
          {/* Center pane: Active conversation for Director or selected agent chat */}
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
                      <h2>
                        {isDirectorSelected
                          ? "Director · Cross-project lead"
                          : selectedAgent?.name || "Specialist agent"}
                      </h2>
                      <p>
                        {selectedAgent?.role_summary ||
                          `Connected to ${activeServer!.name}. Send a message to start or continue this thread.`}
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

                <form
                  class="dir-composer"
                  onSubmit={(e) => {
                    e.preventDefault();
                    void submitMessage();
                  }}
                >
                  <textarea
                    class="field dir-composer-in"
                    rows={2}
                    aria-label={`Message ${agentNameTitle}`}
                    placeholder={
                      isDirectorSelected
                        ? "Tell Director to remember something, spawn an agent, schedule a watch, or queue a job… (Enter to send)"
                        : `Message ${agentNameTitle} in this thread… (Enter to send)`
                    }
                    value={askText}
                    disabled={askBusy}
                    onInput={(e) => setAskText((e.target as HTMLTextAreaElement).value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && !e.shiftKey) {
                        e.preventDefault();
                        void submitMessage();
                      }
                    }}
                  />
                  <div class="dir-composer-acts">
                    {activeChatPane?.busy && (
                      <button type="button" class="pill sm" onClick={() => void stopActive()}>
                        Stop
                      </button>
                    )}
                    <button type="submit" class="pill sm main" disabled={askBusy || !askText.trim()}>
                      {askBusy ? "Sending…" : "Send"}
                    </button>
                  </div>
                </form>
              </>
            ) : (
              <div class="dir-local-empty">
                <div class="dir-welcome-orb">{I.director}</div>
                <h2>Autonomous agents run on your paired Linux server</h2>
                <p>
                  {serversLoading
                    ? "Checking paired headless Linux servers…"
                    : webMode
                      ? "Initializing autonomous agent runtime…"
                      : "Pair a Linux server running fridae-headless for 24/7 autonomous agents, persistent threads, queued jobs, and watches — or manage unified memory on the right."}
                </p>
                <div class="dir-local-actions">
                  <button type="button" class="pill main" onClick={() => { closeRoutines(); openSetup("computers"); }}>
                    Pair Linux server
                  </button>
                </div>
              </div>
            )}
          </section>

          {/* Right pane: ONLY Jobs | Plans | Memory (no duplicate Bots tab) */}
          <aside class="dir-side-pane" aria-label="Agent jobs, plans and memory">
            <div class="dir-side-tabs" role="tablist" aria-label="Inspector panels">
              {hasServer && (
                <>
                  <button
                    type="button"
                    role="tab"
                    id="rt-tab-jobs"
                    aria-selected={effectiveSide === "jobs" ? "true" : "false"}
                    class={"dir-side-tab" + (effectiveSide === "jobs" ? " on" : "")}
                    onClick={() => { setQueueForAgent(null); setSideTab("jobs"); }}
                  >
                    Jobs{openQueueCount ? <small>{openQueueCount}</small> : null}
                  </button>
                  <button
                    type="button"
                    role="tab"
                    id="rt-tab-plans"
                    aria-selected={effectiveSide === "plans" ? "true" : "false"}
                    class={"dir-side-tab" + (effectiveSide === "plans" ? " on" : "")}
                    onClick={() => setSideTab("plans")}
                  >
                    Plans{routines.length ? <small>{routines.length}</small> : null}
                  </button>
                </>
              )}
              <button
                type="button"
                role="tab"
                id="rt-tab-memory"
                aria-selected={effectiveSide === "memory" ? "true" : "false"}
                class={"dir-side-tab" + (effectiveSide === "memory" ? " on" : "")}
                onClick={() => setSideTab("memory")}
              >
                Memory
              </button>
            </div>

            <div class="dir-side-body">
              {hasServer && effectiveSide === "jobs" && (
                <TaskQueueTab
                  machine={machine}
                  agents={serverAgents}
                  tasks={tasks}
                  loading={hubLoading}
                  defaultAgentId={queueForAgent || selectedAgent?.id || null}
                  onReload={() => reloadHub(machine)}
                  onOpenChat={openChatFull}
                />
              )}
              {hasServer && effectiveSide === "plans" && (
                <PlansPanel
                  machine={machine}
                  routines={routines}
                  projects={projects}
                  ais={ais}
                  curProj={curProj}
                  onOpenChat={openChatFull}
                />
              )}
              {effectiveSide === "memory" && (
                <MemoryPanel machine={machine} compact />
              )}
            </div>
          </aside>
        </div>

        {/* Slide-over drawers: Agent Editor, Connections, Skills (NO 3D Map drawer) */}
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
                : drawer === "skills" ? "Skills marketplace"
                : drawer === "agent-new" ? "Create agent"
                : "Edit agent"
              }
            >
              <header class="dir-drawer-head">
                <h2>
                  {drawer === "connections" ? "Connections"
                  : drawer === "skills" ? "Skills Marketplace"
                  : drawer === "agent-new" ? "New Autonomous Agent"
                  : `Edit ${selectedAgent?.name || "Agent"}`}
                </h2>
                <span class="grow"></span>
                <button type="button" class="pill sm" onClick={() => setDrawer(null)}>Close</button>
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
