/* Agent Panel (#rd): Pure Agents sidebar on the left (Director pinned at top + specialist agents
   expanding directly into their own chats) + selected agent chat + fold-away Jobs | Plans side drawer. */
import type { JSX, ComponentType } from "preact";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { api, reqId } from "../api";
import { host } from "../host";
import { H } from "../chat/host";
import { optimisticUser, rollbackOptimistic, tlOf, toLatest, useChatStatusTick, useTick, type Timeline as Tl } from "../chat/chatStore";
import { ChatTimeline } from "../chat/Timeline";
import { ModelPickerPanel, effortWord, showRow } from "../chat/Composer";
import { AccountSection, accountChoice, type Acct } from "../chat/AccountChip";
import { EFFORT_NAMES, effortChoiceFor, modelParts, resolveRowPick, rowOf, steerOldestQueued, wayName } from "../chat/compose";
import { Sprout } from "../chat/Sprout";
import { PullBar } from "../chat/PullBar";
import { ContextTop } from "../chat/Context";
import { Stars } from "../chat/Twinkle";
import { AiLogo } from "../ui/AiLogo";
import { MAC } from "../palette/keys";
import { useAgain, useStore } from "../store";
import { cssZoom } from "../util";
import { closeRoutines, openSetup } from "../windows";
import { Brand } from "../ui/Brand";
import { Grip } from "../sidebar/Grip";
import { AgentIcon, Chevron, MoreDots, X } from "../ui/icons";
import { SideDrawer } from "../ui/SideDrawer";
import { SlideTabs } from "../ui/SlideTabs";
import { useNavSlide } from "../ui/slide";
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
  clearDirectorChat,
  createAgentChat,
  ensureDirectorChat,
  findDirectorAgent,
  registerDirectorChatId,
  sendToDirector,
  syncServerAgentChatIds,
  useHeadlessServers,
} from "../agents/servers";
import {
  pressServerAiNotice,
  refreshServerAiCatalog,
  resolveAgentAiModel,
  serverAiNotice,
  serverAis,
  serverModelRowsFor,
  useServerAiCatalog,
  type ServerAiCatalog,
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

function ServerNotice({ machine, ai, cat }: { machine: string; ai: string; cat: ServerAiCatalog | null }) {
  const [off, setOff] = useState(false);
  const s = serverAiNotice(ai, cat);
  return (
    <div class="notice">
      {s && (
        <span class="nt">
          <span>{s.text}</span>
          {s.buttons.map(([label, action]) => (
            <button
              type="button"
              key={action}
              class="pill sm"
              disabled={off}
              onClick={async () => {
                setOff(true);
                try {
                  await pressServerAiNotice(machine, ai, action, cat);
                } finally {
                  setOff(false);
                }
              }}
            >
              {label}
            </button>
          ))}
        </span>
      )}
    </div>
  );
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
  plus: svg(<path d="M8 3.5v9M3.5 8h9" />),
};

const cachedAgentsByMachine = new Map<string, ServerAgent[]>();

function agentChatsList(agent: ServerAgent, machine: string): { chatId: string; rawId: string; label: string; busy: boolean; standing: boolean }[] {
  const standingRaw = bare(agent.standing_chat_id || "");
  const list: AgentChatSummary[] = Array.isArray(agent.chats) ? agent.chats : [];
  if (list.length > 0) {
    return list.map((c) => {
      const rawId = bare(c.id);
      return {
        chatId: qualifyId(machine, rawId),
        rawId,
        label: c.name || "Untitled chat",
        busy: !!c.busy,
        standing: !!c.standing || (!!standingRaw && rawId === standingRaw),
      };
    });
  }
  const fallbackRaw = bare(agent.standing_chat_id || agent.chat_id || agent.last_chat_id || "");
  if (!fallbackRaw) return [];
  return [{ chatId: qualifyId(machine, fallbackRaw), rawId: fallbackRaw, label: `${agent.name} chat`, busy: false, standing: !!standingRaw && fallbackRaw === standingRaw }];
}

type ChatCtxMenu = {
  kind: "chat" | "dir-standing";
  agentId: string;
  chatId: string;
  label: string;
  busy: boolean;
  x: number;
  y: number;
  confirmAction: boolean;
  acting: boolean;
} | null;

export function RoutinesWindow() {
  useTick();
  const again = useAgain();
  const open = useStore((s) => s.routinesOpen);
  const requestedTab = useStore((s) => s.routinesTab);
  const snap = useStore((s) => s.routines);
  const projects = useStore((s) => s.projects);
  const chats = useStore((s) => s.chats);
  const followUp = useStore((s) => s.followUp);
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
  const menuByKeyRef = useRef(false);

  const [serverAgents, setServerAgents] = useState<ServerAgent[]>(() => cachedAgentsByMachine.get(machine) || []);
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
  const [modelPopOpen, setModelPopOpen] = useState(false);
  const [chatMenu, setChatMenu] = useState<ChatCtxMenu>(null);
  const chatPaneRef = useRef<HTMLElement>(null);
  const dockRef = useRef<HTMLDivElement>(null);
  const tlRelayoutRef = useRef<() => void>(() => {});
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const modelBtnRef = useRef<HTMLButtonElement>(null);
  const modelPopRef = useRef<HTMLDivElement>(null);
  const moreBtnRef = useRef<HTMLButtonElement>(null);
  const moreMenuRef = useRef<HTMLDivElement>(null);
  const chatMenuRef = useRef<HTMLDivElement>(null);
  const navListRef = useRef<HTMLDivElement>(null);
  const navPillRef = useRef<HTMLSpanElement>(null);

  const fitComposer = () => {
    const el = composerRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, 168) + "px";
  };

  useEffect(() => {
    if (!open) {
      setMenuOpen(false);
      setModelPopOpen(false);
      setChatMenu(null);
      return;
    }
    const routed = routeInitialView(requestedTab, hasServer);
    setSideTab(routed.side);
    setDrawer(routed.drawer);
  }, [open, requestedTab, hasServer]);

  /* Keyboard focus on first menuitem when opened via keyboard (PullBar owns outside-click & Escape dismiss) */
  useEffect(() => {
    if (!menuOpen) return;
    if (menuByKeyRef.current) {
      menuByKeyRef.current = false;
      requestAnimationFrame(() => {
        const first = moreMenuRef.current?.querySelector<HTMLButtonElement>("button:not([disabled])");
        first?.focus({ preventScroll: true });
      });
    }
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
        cachedAgentsByMachine.set(targetMachine, agRes.agents);
        syncServerAgentChatIds(targetMachine, agRes.agents);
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
  const directorChats = useMemo(
    () => (director ? agentChatsList(director, machine) : []),
    [director, machine]
  );
  const directorSpawnedChats = useMemo(
    () => directorChats.filter((c) => c.chatId !== dirChatId),
    [directorChats, dirChatId]
  );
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
    if (isDirectorSelected) {
      if (selectedChatId && (selectedChatId === dirChatId || directorChats.some((c) => c.chatId === selectedChatId))) {
        return selectedChatId;
      }
      return dirChatId;
    }
    if (!selectedAgent) return null;
    const list = agentChatsList(selectedAgent, machine);
    if (selectedChatId && list.some((c) => c.chatId === selectedChatId)) return selectedChatId;
    return list[0]?.chatId || null;
  }, [isDirectorSelected, dirChatId, directorChats, selectedAgent, selectedChatId, machine]);

  /* Hydrate active chat pane immediately on selection if not yet populated locally. */
  useEffect(() => {
    if (!open || !hasServer || !activeChatId) return;
    void ensureChatHydrated(activeChatId);
  }, [open, hasServer, activeChatId, chats.length]);

  const activeChatPane = activeChatId ? H.agents.get(activeChatId) || null : null;
  useChatStatusTick(activeChatPane);
  const activeTl: Tl | null = activeChatPane ? tlOf(activeChatPane) : null;
  useEffect(() => {
    if (!open || !activeTl) return;
    activeTl.subs.add(again);
    return () => { activeTl.subs.delete(again); };
  }, [open, activeTl, again]);

  /* Clamp sidebar chat context menu within the viewport and focus its first item. */
  useLayoutEffect(() => {
    const el = chatMenuRef.current;
    if (!open || !chatMenu || !el) return;
    const z = cssZoom();
    const w = el.offsetWidth;
    const h = el.offsetHeight;
    el.style.left = Math.max(8, Math.min(chatMenu.x / z, innerWidth / z - w - 8)) + "px";
    el.style.top = Math.max(8, Math.min(chatMenu.y / z, innerHeight / z - h - 8)) + "px";
    el.querySelector<HTMLButtonElement>("button:not([disabled])")?.focus({ preventScroll: true });
  }, [open, chatMenu?.chatId, chatMenu?.x, chatMenu?.y]);

  /* Dismiss sidebar chat context menu on outside click, Escape, blur, or resize. */
  useEffect(() => {
    if (!open || !chatMenu) return;
    const onDown = (ev: MouseEvent) => {
      const t = ev.target as Element | null;
      if (t && t.closest("#agp-chat-menu")) return;
      setChatMenu(null);
    };
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") {
        ev.preventDefault();
        ev.stopPropagation();
        setChatMenu(null);
      }
    };
    const shut = () => setChatMenu(null);
    document.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("blur", shut);
    window.addEventListener("resize", shut);
    return () => {
      document.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("blur", shut);
      window.removeEventListener("resize", shut);
    };
  }, [open, !!chatMenu]);

  useEffect(() => {
    fitComposer();
  }, [askText, open, activeChatId]);

  /* Keep the chat timeline's bottom padding synced with the floating frosted-glass composer height (same as Dock) */
  useLayoutEffect(() => {
    const d = dockRef.current, pane = chatPaneRef.current;
    if (!open || !hasServer || !d || !pane || typeof ResizeObserver === "undefined") return;
    const sync = () => {
      pane.style.setProperty("--dock-h", d.offsetHeight + "px");
      tlRelayoutRef.current();
    };
    const ro = new ResizeObserver(sync);
    ro.observe(d);
    sync();
    return () => ro.disconnect();
  }, [open, hasServer]);

  /* Close the morphing model picker on outside click or Escape (same as main chat Composer) */
  useEffect(() => {
    if (!open || !modelPopOpen) return;
    const onOut = (ev: MouseEvent) => {
      if (
        !ev.composedPath().some(
          (n: any) =>
            n === modelBtnRef.current ||
            (n && n.classList && (n.classList.contains("dir-model-pick") || n.classList.contains("dir-pop-wrap")))
        )
      ) {
        setModelPopOpen(false);
      }
    };
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") {
        ev.preventDefault();
        ev.stopPropagation();
        setModelPopOpen(false);
        modelBtnRef.current?.focus();
      }
    };
    document.addEventListener("click", onOut);
    window.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("click", onOut);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open, modelPopOpen]);

  /* Scroll the selected model row into view when the morphing picker opens */
  useEffect(() => {
    if (!modelPopOpen) return;
    const m = modelPopRef.current?.querySelector(".model-menu");
    if (m) showRow(m.querySelector(".mlist"), m.querySelector('.mlist [aria-selected="true"]'));
  }, [modelPopOpen]);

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

  const activeNavKey = !open || !hasServer
    ? null
    : isDirectorSelected
      ? (activeChatId && activeChatId !== dirChatId ? `dc:${activeChatId}` : "dir")
      : selectedAgent
        ? (((expandedAgents[selectedAgent.id] !== undefined ? expandedAgents[selectedAgent.id] : true) &&
            agentChatsList(selectedAgent, machine).some((c) => c.chatId === activeChatId))
            ? `ac:${selectedAgent.id}:${activeChatId}`
            : `ag:${selectedAgent.id}`)
        : null;
  useNavSlide(navListRef, navPillRef, ".agp-hi-on", activeNavKey, {
    open,
    freshKey: `${machine}:${hasServer ? 1 : 0}`,
    onRow: (row) => {
      if (navPillRef.current) navPillRef.current.classList.toggle("is-pin", !!row && row.classList.contains("agp-dir-pin"));
    },
  });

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

  const openChatCtxMenu = (
    ev: MouseEvent,
    kind: "chat" | "dir-standing",
    agentId: string,
    chatId: string,
    label: string,
    busy: boolean
  ) => {
    ev.preventDefault();
    ev.stopPropagation();
    setChatMenu({ kind, agentId, chatId, label, busy, x: ev.clientX, y: ev.clientY, confirmAction: false, acting: false });
  };

  const handleCtxMenuKey = (ev: KeyboardEvent) => {
    const el = chatMenuRef.current;
    if (!el) return;
    const items = [...el.querySelectorAll<HTMLButtonElement>("button:not([disabled])")];
    if (!items.length) return;
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    if (ev.key === "ArrowDown" || ev.key === "ArrowUp") {
      ev.preventDefault();
      items[(i + (ev.key === "ArrowDown" ? 1 : items.length - 1)) % items.length].focus();
    } else if (ev.key === "Home" || ev.key === "End") {
      ev.preventDefault();
      items[ev.key === "Home" ? 0 : items.length - 1].focus();
    } else if (ev.key === "Tab") {
      ev.preventDefault();
      setChatMenu(null);
    }
  };

  const handleDeleteChatFromMenu = async () => {
    if (!chatMenu || chatMenu.kind !== "chat" || chatMenu.acting) return;
    if (!chatMenu.confirmAction) {
      setChatMenu((m) => (m ? { ...m, confirmAction: true } : null));
      return;
    }
    const target = chatMenu;
    const rawId = bare(target.chatId);
    setChatMenu((m) => (m ? { ...m, acting: true } : null));
    try {
      const r = await api(at(machine, "/api/delete-chat"), { id: rawId, confirm: "delete" }).catch(() => null);
      if (!r || !r.ok) {
        setHubErr("Could not delete chat. It may be a standing chat or already removed.");
        setChatMenu(null);
        return;
      }
      setServerAgents((prev) =>
        prev.map((a) => ({
          ...a,
          chat_ids: Array.isArray(a.chat_ids) ? a.chat_ids.filter((id) => bare(id) !== rawId) : a.chat_ids,
          chats: Array.isArray(a.chats) ? a.chats.filter((c) => bare(c.id) !== rawId) : a.chats,
        }))
      );
      if (selectedChatId === target.chatId || activeChatId === target.chatId) {
        if (director && target.agentId === director.id) {
          setSelectedChatId(dirChatId);
        } else {
          const owner = serverAgents.find((a) => a.id === target.agentId);
          const next = owner ? agentChatsList(owner, machine).find((c) => c.chatId !== target.chatId) : null;
          setSelectedChatId(next ? next.chatId : null);
        }
      }
      setChatMenu(null);
      void host.reloadSaved();
      void reloadHub(machine, true);
    } catch {
      setHubErr("Could not reach server to delete chat.");
      setChatMenu(null);
    }
  };

  const handleClearDirectorFromMenu = async () => {
    if (!chatMenu || chatMenu.kind !== "dir-standing" || chatMenu.acting) return;
    if (!chatMenu.confirmAction) {
      setChatMenu((m) => (m ? { ...m, confirmAction: true } : null));
      return;
    }
    setChatMenu((m) => (m ? { ...m, acting: true } : null));
    const res = await clearDirectorChat(machine);
    setChatMenu(null);
    if (!res.ok) setHubErr(res.error || "Could not clear Director conversation.");
    else void reloadHub(machine, true);
  };

  const editNewestQueuedLocal = async () => {
    const p = activeChatPane;
    if (!p || !p.q || !Array.isArray(p.q.items) || !p.q.items.length) return false;
    const last = p.q.items[p.q.items.length - 1];
    try {
      const r = await api("/api/unqueue", { agent: p.id, qid: last.qid });
      if (r && r.ok) {
        const cur = askText.trim();
        setAskText(cur ? `${last.text}\n\n${cur}` : last.text);
        requestAnimationFrame(() => composerRef.current?.focus());
        return true;
      }
    } catch {
      /* ignore unqueue errors; queue box remains visible */
    }
    return false;
  };

  const submitMessage = async (textOverride?: string, overrideSteer?: boolean) => {
    const msg = (textOverride ?? askText).trim();
    if (!hasServer || !msg || askBusy) return;
    const wantSteer = overrideSteer !== undefined ? overrideSteer : followUp === "steer";
    if (!textOverride) setAskText("");
    setAskBusy(true);
    setAskErr("");
    let optChatId = "";
    const maybeOptimistic = (chatId: string | null | undefined) => {
      if (chatId && !wantSteer && optimisticUser(chatId, msg)) optChatId = chatId;
    };
    const restoreOnErr = (errMsg: string) => {
      if (optChatId) rollbackOptimistic(optChatId);
      if (!textOverride) setAskText((cur) => cur || msg);
      setAskErr(errMsg);
    };
    try {
      if (isDirectorSelected && (!activeChatId || activeChatId === dirChatId)) {
        maybeOptimistic(activeChatId || dirChatId);
        const res = await sendToDirector(machine, msg, false, wantSteer);
        if (res.ok) {
          if (res.chat_id) {
            setDirChatId(res.chat_id);
            setSelectedChatId(res.chat_id);
            const targetPane = H.agents.get(res.chat_id);
            if (!targetPane || (!targetPane.started && !targetPane.busy)) {
              await ensureChatHydrated(res.chat_id);
            }
            const refreshed = H.agents.get(res.chat_id);
            if (refreshed?.tl) toLatest(refreshed.tl);
          } else if (activeTl) {
            toLatest(activeTl);
          }
        } else {
          restoreOnErr(res.error || "Could not send message.");
        }
        return;
      }

      if (!selectedAgent) return;
      const isDirSpawned = isDirectorSelected && !!activeChatId && activeChatId !== dirChatId;
      let targetChatId = activeChatId;
      if (!targetChatId) {
        const created = await createAgentChat(machine, selectedAgent.id);
        if (!created.ok || !created.chatId) {
          restoreOnErr(created.error || `Could not open chat for ${selectedAgent.name}.`);
          return;
        }
        targetChatId = created.chatId;
        setExpandedAgents((prev) => ({ ...prev, [selectedAgent.id]: true }));
        setSelectedChatId(targetChatId);
      }

      maybeOptimistic(targetChatId);
      const sendRes = await api(at(machine, "/api/send"), {
        agent: bare(targetChatId),
        text: msg,
        full: selectedAgent.full_auto !== false,
        steer: wantSteer,
        ...(!isDirSpawned && selectedAgent.model ? { model: selectedAgent.model } : {}),
        ...(!isDirSpawned && selectedAgent.effort ? { effort: selectedAgent.effort } : {}),
        attachments: [],
        client_request_id: reqId(),
      });
      if (!sendRes || sendRes.ok === false) {
        restoreOnErr((sendRes && sendRes.error) || "Could not send message.");
        return;
      }
      const targetPane = H.agents.get(targetChatId);
      if (!targetPane || (!targetPane.started && !targetPane.busy)) {
        await ensureChatHydrated(targetChatId);
      }
      const refreshed = H.agents.get(targetChatId);
      if (refreshed?.tl) toLatest(refreshed.tl);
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
  const pickerRows = serverModelRowsFor(aiCatalog, resolvedModel.effectiveAi);
  const currentEffort = selectedAgent?.effort || "high";
  const curModelRow = rowOf(resolvedModel.effectiveAi, resolvedModel.effectiveModelId, aiCatalog?.rawAi);

  const updateAgentModel = async (nextAi: string, nextModel: string | null, nextEffort?: string | null) => {
    if (!selectedAgent || modelSaving) return;
    const targetId = selectedAgent.id;
    const prevAgents = serverAgents;
    const effVal = nextEffort === undefined ? (selectedAgent.effort || null) : nextEffort;
    /* Optimistic update so switching AI/model/effort inside the morphing picker feels instant. */
    setServerAgents((list) =>
      list.map((a) =>
        a.id === targetId
          ? { ...a, ai: nextAi || null, model: nextModel || null, effort: effVal }
          : a
      )
    );
    setModelSaving(true);
    setAskErr("");
    try {
      const payload: Record<string, any> = {
        action: "update",
        id: targetId,
        ai: nextAi || null,
        model: nextModel || null,
      };
      if (nextEffort !== undefined) payload.effort = nextEffort;
      const res = await postServerAgent(machine, payload);
      if (!res || res.ok === false) {
        setServerAgents(prevAgents);
        setAskErr((res && res.error) || "Could not update model.");
        return;
      }
      if (activeChatId && nextAi) {
        const pane = H.agents.get(activeChatId);
        if (pane) pane.ai = nextAi;
      }
      await reloadHub(machine, true);
    } finally {
      setModelSaving(false);
    }
  };

  const effChoice = effortChoiceFor(
    resolvedModel.effectiveAi,
    resolvedModel.effectiveModelId,
    currentEffort,
    aiCatalog?.rawAi || {},
    (id, way) => {
      const lv = way.split("-").find((w) => w === "low" || w === "medium" || w === "high" || w === "xhigh" || w === "max") || null;
      void updateAgentModel(resolvedModel.effectiveAi, id, lv);
    },
    (id) => {
      void updateAgentModel(resolvedModel.effectiveAi, selectedAgent?.model || null, id);
    }
  );

  const acctChoice = accountChoice(activeChatPane || null, resolvedModel.effectiveAi, aiCatalog?.rawAi || {}, machine, selectedAgent?.account);

  const dirSpawnedActive = isDirectorSelected && activeChatId ? directorSpawnedChats.find((c) => c.chatId === activeChatId) || null : null;
  const agentNameTitle = dirSpawnedActive
    ? ((activeChatPane?.name && activeChatPane.name !== "New chat" ? activeChatPane.name : dirSpawnedActive.label) || (director?.name || "Director"))
    : isDirectorSelected
      ? (director?.name || "Director")
      : (selectedAgent?.name || "Agent");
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
  const chipLabel = curModelRow
    ? modelParts(resolvedModel.effectiveAi, curModelRow.name, aiCatalog?.rawAi)[1]
    : (resolvedModel.effectiveModelLabel || resolvedModel.effectiveAiLabel);
  const composerNow = chatBusy
    ? (activeChatPane?.now && activeChatPane.now === activeChatPane.startLabel
        ? <span class="now starting"><AiLogo ai={resolvedModel.effectiveAi} size={14} />{activeChatPane.now}</span>
        : <span class="now">{activeChatPane?.now || "Starting"}</span>)
    : modelSaving
      ? <span class="now">Saving</span>
      : null;

  return (
    <>
      {/* Left .st-nav: Pure Agents sidebar */}
      <nav class="st-nav agp-nav" aria-label="Agents">
        <div class="side-head" data-drag><Brand /></div>
        <div class="st-nav-in agp-nav-in" ref={navListRef}>
          <span class="slide-hi agp-hi" ref={navPillRef} aria-hidden="true" />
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
                class={"agp-dir-pin" + (isDirectorSelected && activeChatId === dirChatId ? " on agp-hi-on" : "")}
                aria-current={isDirectorSelected && activeChatId === dirChatId ? "page" : undefined}
                onClick={selectDirector}
                onContextMenu={(ev) => {
                  if (!dirChatId) return;
                  openChatCtxMenu(
                    ev as unknown as MouseEvent,
                    "dir-standing",
                    director?.id || "__director__",
                    dirChatId,
                    director?.name || "Director",
                    directorStatus === "working" || !!H.agents.get(dirChatId)?.busy
                  );
                }}
              >
                <span class="agp-dir-copy">
                  <b>{director?.name || "Director"}</b>
                  <small>{dirActiveJobs > 0 ? `${dirActiveJobs} active` : "Standing chat"}</small>
                </span>
                {(directorStatus === "working" || (isDirectorSelected && activeChatId === dirChatId && !!activeChatPane?.busy)) ? (
                  <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span>
                ) : (
                  <span class="dot-live" aria-hidden="true"></span>
                )}
              </button>

              {directorSpawnedChats.length > 0 && (
                <div id="agp-dir-chats" class="agp-agent-chats" role="group" aria-label="Director chats">
                  {directorSpawnedChats.map((c) => {
                    const isChatOn = isDirectorSelected && activeChatId === c.chatId;
                    const livePane = H.agents.get(c.chatId);
                    const isBusy = c.busy || !!livePane?.busy;
                    const displayName = livePane?.name && livePane.name !== "New chat" ? livePane.name : c.label;
                    return (
                      <button
                        key={c.chatId}
                        type="button"
                        class={"agp-chat-btn" + (isChatOn ? " on agp-hi-on" : "")}
                        aria-current={isChatOn ? "page" : undefined}
                        onClick={() => {
                          setSelectedAgentId(director?.id || "__director__");
                          setSelectedChatId(c.chatId);
                          setAskErr("");
                          setChatBootErr("");
                        }}
                        onContextMenu={(ev) =>
                          openChatCtxMenu(
                            ev as unknown as MouseEvent,
                            "chat",
                            director?.id || "__director__",
                            c.chatId,
                            displayName,
                            isBusy
                          )
                        }
                      >
                        <span>{displayName}</span>
                        {isBusy && <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span>}
                      </button>
                    );
                  })}
                </div>
              )}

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
                  </li>
                ) : (
                  specialistAgents.map((agent) => {
                    const st = deriveAgentStatus(agent, tasks);
                    const cls = agentStatusClass(st);
                    const agentChats = agentChatsList(agent, machine);
                    const isSelected = !isDirectorSelected && selectedAgent?.id === agent.id;
                    const isExpanded = expandedAgents[agent.id] !== undefined ? expandedAgents[agent.id] : isSelected;
                    const activeJobs = activeTaskCountForAgent(agent, tasks);

                    const rowHiOn = isSelected && !(isExpanded && agentChats.some((c) => c.chatId === activeChatId));
                    return (
                      <li key={agent.id} class={"agp-agent-item" + (isSelected ? " sel" : "")}>
                        <div class={"agp-agent-row" + (isSelected ? " on" : "") + (rowHiOn ? " agp-hi-on" : "")}>
                          <button
                            type="button"
                            class="agp-tw"
                            aria-expanded={isExpanded ? "true" : "false"}
                            aria-label={(isExpanded ? "Collapse " : "Expand ") + agent.name}
                            onClick={() => setExpandedAgents((prev) => ({ ...prev, [agent.id]: !isExpanded }))}
                          >
                            {Chevron}
                          </button>
                          <button
                            type="button"
                            class="agp-agent-btn"
                            title={agent.role_summary || agent.name}
                            onClick={() => selectAgent(agent)}
                          >
                            <b>{agent.name}</b>
                            {activeJobs > 0 && <small class="agp-badge">{activeJobs}</small>}
                            {st === "working" ? (
                              <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span>
                            ) : (
                              <span class={"ag-dot " + cls} aria-hidden="true"></span>
                            )}
                            <span class="agp-ai" aria-hidden="true"><AiLogo ai={agent.ai || aiCatalog?.defaultAi || "claude"} size={12} /></span>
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
                                    class={"agp-chat-btn" + (isChatOn ? " on agp-hi-on" : "")}
                                    aria-current={isChatOn ? "page" : undefined}
                                    onClick={() => selectAgent(agent, c.chatId)}
                                    onContextMenu={(ev) => {
                                      if (c.standing) return;
                                      openChatCtxMenu(
                                        ev as unknown as MouseEvent,
                                        "chat",
                                        agent.id,
                                        c.chatId,
                                        displayName,
                                        isBusy
                                      );
                                    }}
                                  >
                                    <span>{displayName}</span>
                                    {isBusy && <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span>}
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
        <Grip />
      </nav>

      {/* Right .st-main: Exact same .top + PullBar component as Chat, over conversation + SideDrawer */}
      <div class="st-main agp-main" id="dir-shell">
        <header class="top agp-topbar" data-drag>
          <div class="dir-top-left">
            <span class={"ag-dot " + (activeChatPane?.busy ? "working" : selStatusCls)} aria-hidden="true"></span>
            <span class="pname dir-title">{agentNameTitle}</span>
            {metaParts.length > 0 && (
              <span class="dir-top-meta">{metaParts.join(" · ")}</span>
            )}
          </div>

          <span class="grow" />

          {hasServer && selectedAgent && selTripped && (
            <button type="button" class="pill sm main" disabled={actionBusy} onClick={() => void resetCircuit()}>
              Reset circuit
            </button>
          )}

          <button
            type="button"
            ref={moreBtnRef}
            id="agent-actions"
            class={"icon" + (menuOpen ? " on" : "")}
            aria-label="More actions"
            title="More actions"
            aria-haspopup="menu"
            aria-expanded={menuOpen ? "true" : "false"}
            onClick={(ev) => {
              ev.stopPropagation();
              menuByKeyRef.current = ev.detail === 0;
              setMenuOpen((v) => !v);
            }}
          >
            {MoreDots}
          </button>
        </header>

        <PullBar
          keep="fridae-agent-head"
          what="the agent's bar"
          bar="chathead"
          drawer={menuOpen ? {
            w: 212,
            h: "fit",
            align: "right",
            noFoot: true,
            dismiss: () => setMenuOpen(false),
            stay: "#agent-actions",
            body: (
              <div
                ref={moreMenuRef}
                class="top-morph-menu"
                role="menu"
                aria-label="Agent actions"
                onKeyDown={onMoreMenuKey}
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
            ),
          } : null}
        >
          <div class="conv">
            <span class="chat-title-text">
              <span>
                {activeChatPane?.name && activeChatPane.name !== "New chat"
                  ? activeChatPane.name
                  : agentNameTitle}
              </span>
            </span>
          </div>
          {activeChatPane && <ContextTop p={activeChatPane} />}
          {metaParts.length > 0 && <span class="meta">{metaParts.join(" · ")}</span>}
        </PullBar>

        {hubErr && <div class="rt-err-banner dir-banner" role="alert">{hubErr}</div>}

        <div class={"dir-workspace agp-workspace" + (hasServer ? " with-side" : "")}>
          {/* Center pane: Active conversation (exact main chat Timeline + floating frosted-glass Composer + Sprout morphing picker) */}
          <section class="dir-chat-pane" ref={chatPaneRef} aria-label={`${agentNameTitle} conversation`}>
            {hasServer ? (
              <>
                <ChatTimeline
                  tl={activeTl}
                  relayoutRef={tlRelayoutRef}
                  banner={chatBootErr ? <div class="rt-err-banner dir-boot-err" role="alert">{chatBootErr}</div> : null}
                  empty={
                    <div class="dir-welcome">
                      <div class="dir-welcome-orb">{AgentIcon}</div>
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
                  }
                />

                <div class="dock" ref={dockRef}>
                  {askErr && <p class="rt-card-err dir-ask-err" role="alert">{askErr}</p>}
                  <div class="composer">
                    <div class="cm-glass" aria-hidden="true" />
                    {/* Top bar of the composer: ONLY the model button (no computer selection) + live status */}
                    <div class="c-bar">
                      <span class="c-picks">
                        <span class="pick dir-model-pick">
                          <button
                            type="button"
                            ref={modelBtnRef}
                            id="dir-model-btn"
                            class="chip model-chip"
                            aria-haspopup="dialog"
                            aria-expanded={modelPopOpen ? "true" : "false"}
                            disabled={!selectedAgent}
                            onClick={(ev) => {
                              ev.stopPropagation();
                              setModelPopOpen((v) => {
                                const next = !v;
                                if (next) void refreshServerAiCatalog(machine);
                                return next;
                              });
                            }}
                            title={[
                              resolvedModel.effectiveAiLabel,
                              curModelRow ? curModelRow.name : resolvedModel.effectiveModelLabel,
                              effChoice && effChoice.on ? EFFORT_NAMES[effChoice.on] || wayName(effChoice.on) : "",
                            ].filter(Boolean).join(" · ") + ". Press to change the AI, its model or the effort."}
                          >
                            <AiLogo ai={resolvedModel.effectiveAi} size={16} />
                            <span class="model-name">{chipLabel}</span>
                            {effChoice && effChoice.on && <span class="m-eff">{effortWord(effChoice.on)}</span>}
                          </button>
                        </span>
                      </span>
                      <span class="c-now" title={chatBusy ? activeChatPane?.now || "" : ""}>{composerNow}</span>
                    </div>

                    <div class="c-write">
                      <textarea
                        ref={composerRef}
                        rows={1}
                        aria-label={isDirectorSelected ? "Message Director" : `Message ${agentNameTitle}`}
                        placeholder={
                          chatBusy
                            ? (followUp === "steer"
                                ? "Steer while working (" + (MAC ? "⌘↵" : "Ctrl+Enter") + " to queue)"
                                : "Queue while working (" + (MAC ? "⌘↵" : "Ctrl+Enter") + " to steer)")
                            : (isDirectorSelected ? "Message Director" : `Message ${agentNameTitle}`)
                        }
                        value={askText}
                        disabled={askBusy}
                        onInput={(e) => {
                          setAskText((e.target as HTMLTextAreaElement).value);
                          fitComposer();
                        }}
                        onKeyDown={(e) => {
                          if (e.isComposing) return;
                          const mod = MAC ? e.metaKey : e.ctrlKey;
                          const qItems = activeChatPane?.q?.items;
                          if (e.key === "Enter" && mod && e.shiftKey && !e.altKey && Array.isArray(qItems) && qItems.length && !activeChatPane?.q?.paused) {
                            e.preventDefault();
                            void steerOldestQueued(activeChatPane);
                            return;
                          }
                          if (e.key === "ArrowUp" && e.altKey && !mod && !e.shiftKey && composerRef.current && composerRef.current.selectionStart === 0 && composerRef.current.selectionEnd === 0 && Array.isArray(qItems) && qItems.length) {
                            e.preventDefault();
                            void editNewestQueuedLocal();
                            return;
                          }
                          if (e.key === "Enter" && mod && !e.shiftKey && !e.altKey && chatBusy && hasAskText) {
                            e.preventDefault();
                            void submitMessage(undefined, followUp !== "steer");
                            return;
                          }
                          if (e.key === "Enter" && !e.shiftKey && !mod) {
                            e.preventDefault();
                            void submitMessage();
                          }
                        }}
                      />
                      {chatBusy && hasAskText && (
                        <button
                          type="button"
                          class="c-alt-send"
                          disabled={askBusy}
                          title={(followUp === "steer" ? "Queue for next turn" : "Steer right now") + " (" + (MAC ? "⌘↵" : "Ctrl+Enter") + ")"}
                          onClick={() => void submitMessage(undefined, followUp !== "steer")}
                        >
                          {followUp === "steer" ? "Queue" : "Steer"}
                        </button>
                      )}
                      <button
                        type="button"
                        class={"send" + (showStop ? " stop" : chatBusy && followUp === "steer" ? " steer" : "")}
                        aria-label={showStop ? "Stop" : chatBusy ? (followUp === "steer" ? "Steer now" : "Queue message") : "Send"}
                        title={
                          showStop
                            ? "Stop"
                            : chatBusy
                              ? (followUp === "steer"
                                  ? "Steer right now (Enter). " + (MAC ? "⌘↵" : "Ctrl+Enter") + " queues instead."
                                  : "Queue until it finishes (Enter). " + (MAC ? "⌘↵" : "Ctrl+Enter") + " steers now.")
                              : "Send"
                        }
                        disabled={!showStop && (askBusy || !hasAskText)}
                        onClick={() => {
                          if (showStop) void stopActive();
                          else void submitMessage();
                        }}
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

                    {/* Exact same Sprout morphing UI as the main chat composer */}
                    <Sprout open={modelPopOpen && !!selectedAgent} cls="pop dir-pop-wrap" kind="model">
                      {modelPopOpen && selectedAgent && (
                        <div class="pop-in" ref={modelPopRef}>
                          <div class={"menu picker" + (!effChoice && !acctChoice ? " own" : "")} role="dialog" aria-label="AI and model">
                            <ModelPickerPanel
                              ais={availableAis}
                              ai={resolvedModel.effectiveAi}
                              have={aiCatalog?.installed || {}}
                              list={pickerRows}
                              chosen={resolvedModel.effectiveModelId}
                              eff={effChoice}
                              aiStatus={aiCatalog?.rawAi}
                              effortExtra={
                                acctChoice ? (
                                  <AccountSection
                                    p={activeChatPane || null}
                                    ai={resolvedModel.effectiveAi}
                                    aiStatus={aiCatalog?.rawAi || {}}
                                    machine={machine}
                                    selectedName={selectedAgent?.account}
                                    onPicked={async (acct: Acct) => {
                                      if (!selectedAgent || modelSaving) return;
                                      const targetId = selectedAgent.id;
                                      const prevAgents = serverAgents;
                                      setServerAgents((list) =>
                                        list.map((a) => (a.id === targetId ? { ...a, account: acct.name } : a))
                                      );
                                      setModelSaving(true);
                                      setAskErr("");
                                      try {
                                        if (activeChatId) {
                                          const rc = await api(at(machine, "/api/chat-account"), {
                                            agent: bare(activeChatId),
                                            account: acct.name,
                                          }).catch(() => ({ ok: false }));
                                          if (rc && rc.ok === false) {
                                            setServerAgents(prevAgents);
                                            setAskErr(rc.error || "Could not switch account.");
                                            return;
                                          }
                                        }
                                        const res = await postServerAgent(machine, {
                                          action: "update",
                                          id: targetId,
                                          account: acct.name,
                                        });
                                        if (!res || res.ok === false) {
                                          setServerAgents(prevAgents);
                                          setAskErr((res && res.error) || "Could not save agent account.");
                                          return;
                                        }
                                        await reloadHub(machine, true);
                                      } finally {
                                        setModelSaving(false);
                                      }
                                    }}
                                  />
                                ) : null
                              }
                              disabled={modelSaving}
                              aiDisabled={chatBusy}
                              notice={<ServerNotice machine={machine} ai={resolvedModel.effectiveAi} cat={aiCatalog} />}
                              onSwitchAi={(nextAi) => {
                                if (nextAi === resolvedModel.effectiveAi) return;
                                if (chatBusy) {
                                  setModelPopOpen(false);
                                  modelBtnRef.current?.focus();
                                  setAskErr("Wait until it finishes, or stop it, then switch.");
                                  return;
                                }
                                void updateAgentModel(nextAi, null, null);
                              }}
                              onPickRow={(r) => {
                                const picked = resolveRowPick(r, currentEffort, resolvedModel.effectiveModelId);
                                void updateAgentModel(
                                  resolvedModel.effectiveAi,
                                  picked.id,
                                  picked.effort !== undefined ? picked.effort : (selectedAgent.effort || null)
                                );
                              }}
                              onPickEffort={(id) => {
                                if (effChoice) effChoice.pick(id);
                              }}
                              aiTitle={(id, name, missing) =>
                                (id === resolvedModel.effectiveAi ? `${agentNameTitle} uses ${name}.` : `Use ${name} for ${agentNameTitle}.`) +
                                (chatBusy && id !== resolvedModel.effectiveAi ? " Wait for the current reply to finish before switching AI." : "") +
                                (missing ? ` ${name} is not installed on ${activeServer?.name || "this server"}.` : "")
                              }
                            />
                          </div>
                        </div>
                      )}
                    </Sprout>
                  </div>
                </div>
              </>
            ) : (
              <div class="dir-local-empty">
                <div class="dir-welcome-orb">{AgentIcon}</div>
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
              <div class="dir-side-head">
                <SlideTabs<SideTab>
                  label="Jobs and plans"
                  cls="dir-side-tabs"
                  value={sideTab}
                  onChange={setSideTab}
                  items={[
                    { id: "jobs", domId: "rt-tab-jobs", label: "Jobs", count: openQueueCount || undefined },
                    { id: "plans", domId: "rt-tab-plans", label: "Plans", count: routines.length || undefined },
                  ]}
                />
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
                    props={{ machine, agents: serverAgents, selectedAgentId: selectedAgent?.id || null }}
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
        {/* Sidebar chat right-click menu */}
        {chatMenu && (
          <div
            ref={chatMenuRef}
            id="agp-chat-menu"
            class="menu ctx on"
            role="menu"
            aria-label={chatMenu.label}
            onKeyDown={handleCtxMenuKey}
          >
            <button
              type="button"
              role="menuitem"
              tabIndex={-1}
              onClick={() => {
                const cid = chatMenu.chatId;
                setChatMenu(null);
                openChatFull(cid);
              }}
            >
              Open in Chat
            </button>
            <hr />
            {chatMenu.kind === "chat" ? (
              <button
                type="button"
                role="menuitem"
                class="danger"
                tabIndex={-1}
                disabled={chatMenu.acting}
                onClick={() => void handleDeleteChatFromMenu()}
              >
                {chatMenu.acting
                  ? "Deleting…"
                  : chatMenu.confirmAction
                    ? (chatMenu.busy ? "Confirm stop & delete" : "Confirm delete")
                    : (chatMenu.busy ? "Stop & delete chat…" : "Delete chat…")}
              </button>
            ) : (
              <button
                type="button"
                role="menuitem"
                class="danger"
                tabIndex={-1}
                disabled={chatMenu.acting || chatMenu.busy}
                title={chatMenu.busy ? "Wait until Director finishes before clearing" : undefined}
                onClick={() => void handleClearDirectorFromMenu()}
              >
                {chatMenu.acting
                  ? "Clearing…"
                  : chatMenu.confirmAction
                    ? "Confirm clear conversation"
                    : "Clear conversation…"}
              </button>
            )}
          </div>
        )}
      </div>
    </>
  );
}
