/* Agent Panel (#rd): Pure Agents sidebar on the left (Director pinned at top + specialist agents
   expanding directly into their own chats) + selected agent chat + fold-away Jobs | Plans side drawer. */
import type { ComponentType } from "preact";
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
import { cssZoom, post } from "../util";
import { closeRoutines, openSetup } from "../windows";
import { SideHead } from "../sidebar/SideHead";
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
import { AG_ICONS as I } from "../agents/shared";
import { at, bare } from "../remote/route";
import { loadRoutines, setRoutinesMachine } from "./routines";
import { PlansPanel } from "./PlansPanel";
import { closePalette } from "../palette/state";

type SideTab = "jobs" | "plans";
type Drawer = "connections" | "skills" | "agent-new" | "agent-edit" | null;
type ChatEntry = { chatId: string; rawId: string; label: string; busy: boolean; standing: boolean };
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

const cachedAgentsByMachine = new Map<string, ServerAgent[]>();
const MOD_KEY_LABEL = MAC ? "⌘↵" : "Ctrl+Enter";
const PAIR_DESKTOP_ICON = (
  <svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="2.25" y="3.25" width="13.5" height="9.25" rx="1.75" />
    <path d="M6.25 14.75h5.5M9 12.5v2.25" />
  </svg>
);
const PAIR_SERVER_ICON = (
  <svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="2.5" y="2.75" width="13" height="5.25" rx="1.5" />
    <rect x="2.5" y="10" width="13" height="5.25" rx="1.5" />
    <path d="M5.5 5.4h.01M5.5 12.6h.01M8.75 5.4h3.75M8.75 12.6h3.75" />
  </svg>
);
type DiscoveredHost = { id: string; name: string; addr: string; port?: number; paired?: boolean };

function LazyChunk<P extends Record<string, any>>({ load, props }: { load: () => Promise<ComponentType<P>>; props: P }) {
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
            <button type="button" key={action} class="pill sm" disabled={off} onClick={async () => {
              setOff(true);
              try { await pressServerAiNotice(machine, ai, action, cat); } finally { setOff(false); }
            }}>{label}</button>
          ))}
        </span>
      )}
    </div>
  );
}

function routeInitialView(raw: string | null | undefined, hasServer: boolean): { side: SideTab; drawer: Drawer } {
  if (raw === "skills" || raw === "marketplace") return { side: "jobs", drawer: "skills" };
  if (raw === "connections" || raw === "integrations") return { side: "jobs", drawer: hasServer ? "connections" : null };
  if (raw === "plans" || raw === "all") return { side: "plans", drawer: null };
  return { side: "jobs", drawer: null };
}

function agentChatsList(agent: ServerAgent, machine: string): ChatEntry[] {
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

function cycleMenuKey(
  el: HTMLElement | null,
  ev: KeyboardEvent,
  opts?: { onEscape?: () => void; onTab?: () => void; preventTab?: boolean }
) {
  if (ev.key === "Escape" && opts?.onEscape) {
    ev.preventDefault();
    ev.stopPropagation();
    opts.onEscape();
    return;
  }
  if (ev.key === "Tab" && opts?.onTab) {
    if (opts.preventTab) ev.preventDefault();
    opts.onTab();
    return;
  }
  const items = [...(el?.querySelectorAll<HTMLButtonElement>("button:not([disabled])") || [])];
  if (!items.length) return;
  const i = items.indexOf(document.activeElement as HTMLButtonElement);
  if (ev.key === "ArrowDown" || ev.key === "ArrowUp") {
    ev.preventDefault();
    items[(i + (ev.key === "ArrowDown" ? 1 : items.length - 1)) % items.length].focus();
  } else if (ev.key === "Home" || ev.key === "End") {
    ev.preventDefault();
    items[ev.key === "Home" ? 0 : items.length - 1].focus();
  }
}

function ChatNavItems(p: {
  items: ChatEntry[];
  isParentSelected: boolean;
  activeChatId: string | null;
  skipStandingMenu?: boolean;
  onSelect: (chatId: string) => void;
  onContextMenu: (ev: MouseEvent, chatId: string, label: string, busy: boolean) => void;
}) {
  return (
    <>
      {p.items.map((c) => {
        const isChatOn = p.isParentSelected && p.activeChatId === c.chatId;
        const livePane = H.agents.get(c.chatId);
        const isBusy = c.busy || !!livePane?.busy;
        const displayName = livePane?.name && livePane.name !== "New chat" ? livePane.name : c.label;
        return (
          <button
            key={c.chatId}
            type="button"
            class={"agp-chat-btn" + (isChatOn ? " on agp-hi-on" : "")}
            title={displayName}
            aria-current={isChatOn ? "page" : undefined}
            onClick={() => p.onSelect(c.chatId)}
            onContextMenu={(ev) => {
              if (p.skipStandingMenu && c.standing) return;
              p.onContextMenu(ev as unknown as MouseEvent, c.chatId, displayName, isBusy);
            }}
          >
            <span>{displayName}</span>
            {isBusy && <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span>}
          </button>
        );
      })}
    </>
  );
}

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
  const hereName = useStore((s) => s.here || (typeof s.status?.here === "string" ? s.status.here : "") || "This computer");
  const pairedMachines = useStore((s) => s.machines);

  const { servers, primary, loading: serversLoading, refresh: refreshServers } = useHeadlessServers();
  const [discoveredHosts, setDiscoveredHosts] = useState<DiscoveredHost[]>([]);
  const [discoverChecked, setDiscoverChecked] = useState(false);
  const [selectedServerId, setSelectedServerId] = useState<string | null>(null);
  const activeServer = useMemo(() => {
    if (!servers.length) return null;
    return (selectedServerId !== null && servers.find((s) => s.id === selectedServerId)) || primary;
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
  const [modelSaving, setModelSaving] = useState(false);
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
    if (!open) { setMenuOpen(false); setModelPopOpen(false); setChatMenu(null); return; }
    if (requestedTab === "overview") {
      setSelectedAgentId(null);
      setSelectedChatId(null);
    }
    const routed = routeInitialView(requestedTab, hasServer);
    setSideTab(routed.side);
    setDrawer(routed.drawer);
  }, [open, requestedTab, hasServer]);

  /* Keyboard focus on first menuitem when opened via keyboard */
  useEffect(() => {
    if (!menuOpen || !menuByKeyRef.current) return;
    menuByKeyRef.current = false;
    requestAnimationFrame(() => {
      moreMenuRef.current?.querySelector<HTMLButtonElement>("button:not([disabled])")?.focus({ preventScroll: true });
    });
  }, [menuOpen]);

  const reloadHub = async (targetMachine: string, quiet = false) => {
    const req = ++hubReqRef.current;
    if (!quiet) setHubLoading(true);
    try {
      const [agRes, tRes] = await Promise.all([loadServerAgents(targetMachine), loadTasks(targetMachine)]);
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
    if (r && r.ok && r.snapshot) host.hydrateSnapshot(r.agent || chatId, r.snapshot);
    again();
  };

  const hydrateAndScroll = async (chatId: string) => {
    const pane = H.agents.get(chatId);
    if (!pane || (!pane.started && !pane.busy)) await ensureChatHydrated(chatId);
    const refreshed = H.agents.get(chatId);
    if (refreshed?.tl) toLatest(refreshed.tl);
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
      if (!res.ok || !res.chatId) { setChatBootErr(res.error || ""); return; }
      setChatBootErr("");
      setDirChatId(res.chatId);
      if (res.snapshot?.length) host.hydrateSnapshot(res.chatId, res.snapshot);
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
    }, 30000);
    return () => {
      alive = false;
      window.removeEventListener("fridae-agents-refresh", onRefresh);
      clearInterval(id);
    };
  }, [open, hasServer, machine]);

  const director = useMemo(() => findDirectorAgent(serverAgents), [serverAgents]);
  const directorChats = useMemo(() => (director ? agentChatsList(director, machine) : []), [director, machine]);
  const directorSpawnedChats = useMemo(() => directorChats.filter((c) => c.chatId !== dirChatId), [directorChats, dirChatId]);
  const specialistAgents = useMemo(() => (director ? serverAgents.filter((a) => a.id !== director.id) : serverAgents), [serverAgents, director]);

  const isDirectorSelected =
    selectedAgentId === null || selectedAgentId === "__director__" || (!!director && selectedAgentId === director.id);
  const selectedAgent: ServerAgent | null = isDirectorSelected
    ? director
    : specialistAgents.find((a) => a.id === selectedAgentId) || director;

  const activeChatId: string | null = useMemo(() => {
    if (isDirectorSelected) {
      if (selectedChatId && (selectedChatId === dirChatId || directorChats.some((c) => c.chatId === selectedChatId))) return selectedChatId;
      return dirChatId;
    }
    if (!selectedAgent) return null;
    const list = agentChatsList(selectedAgent, machine);
    return (selectedChatId && list.some((c) => c.chatId === selectedChatId)) ? selectedChatId : (list[0]?.chatId || null);
  }, [isDirectorSelected, dirChatId, directorChats, selectedAgent, selectedChatId, machine]);

  useEffect(() => {
    if (open && hasServer && activeChatId) void ensureChatHydrated(activeChatId);
  }, [open, hasServer, activeChatId, chats.length]);

  useEffect(() => {
    if (!open || hasServer || webMode) { setDiscoveredHosts([]); setDiscoverChecked(false); return; }
    let alive = true;
    const scan = async () => {
      const r = await post("/api/remote/discover", {}).catch(() => null);
      if (!alive) return;
      const list: DiscoveredHost[] = Array.isArray(r?.found)
        ? r.found.filter((f: any) => f && f.addr && !f.paired).map((f: any) => ({
            id: String(f.id || f.addr), name: String(f.name || f.addr), addr: String(f.addr), port: f.port, paired: !!f.paired,
          }))
        : [];
      setDiscoveredHosts(list);
      setDiscoverChecked(true);
    };
    void scan();
    const id = setInterval(() => { if (!document.hidden && alive) void scan(); }, 8000);
    return () => { alive = false; clearInterval(id); };
  }, [open, hasServer, webMode]);

  const activeChatPane = activeChatId ? H.agents.get(activeChatId) || null : null;
  useChatStatusTick(activeChatPane);
  const activeTl: Tl | null = activeChatPane ? tlOf(activeChatPane) : null;
  useEffect(() => {
    if (!open || !activeTl) return;
    activeTl.subs.add(again);
    return () => { activeTl.subs.delete(again); };
  }, [open, activeTl, again]);

  /* Clamp sidebar chat context menu within the viewport and focus its first item */
  useLayoutEffect(() => {
    const el = chatMenuRef.current;
    if (!open || !chatMenu || !el) return;
    const z = cssZoom();
    el.style.left = Math.max(8, Math.min(chatMenu.x / z, innerWidth / z - el.offsetWidth - 8)) + "px";
    el.style.top = Math.max(8, Math.min(chatMenu.y / z, innerHeight / z - el.offsetHeight - 8)) + "px";
    el.querySelector<HTMLButtonElement>("button:not([disabled])")?.focus({ preventScroll: true });
  }, [open, chatMenu?.chatId, chatMenu?.x, chatMenu?.y]);

  /* Dismiss sidebar chat context menu on outside click, Escape, blur, or resize */
  useEffect(() => {
    if (!open || !chatMenu) return;
    const shut = () => setChatMenu(null);
    const onDown = (ev: MouseEvent) => { if (!(ev.target as Element | null)?.closest("#agp-chat-menu")) shut(); };
    const onKey = (ev: KeyboardEvent) => { if (ev.key === "Escape") { ev.preventDefault(); ev.stopPropagation(); shut(); } };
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

  useEffect(() => { fitComposer(); }, [askText, open, activeChatId]);

  /* Sync timeline bottom padding with floating composer height */
  useLayoutEffect(() => {
    const d = dockRef.current, pane = chatPaneRef.current;
    if (!open || !hasServer || !d || !pane || typeof ResizeObserver === "undefined") return;
    const sync = () => { pane.style.setProperty("--dock-h", d.offsetHeight + "px"); tlRelayoutRef.current(); };
    const ro = new ResizeObserver(sync);
    ro.observe(d);
    sync();
    return () => ro.disconnect();
  }, [open, hasServer]);

  /* Close morphing model picker on outside click or Escape */
  useEffect(() => {
    if (!open || !modelPopOpen) return;
    const onOut = (ev: MouseEvent) => {
      if (!ev.composedPath().some((n: any) => n === modelBtnRef.current || n?.classList?.contains("dir-model-pick") || n?.classList?.contains("dir-pop-wrap"))) {
        setModelPopOpen(false);
      }
    };
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") { ev.preventDefault(); ev.stopPropagation(); setModelPopOpen(false); modelBtnRef.current?.focus(); }
    };
    document.addEventListener("click", onOut);
    window.addEventListener("keydown", onKey, true);
    return () => { document.removeEventListener("click", onOut); window.removeEventListener("keydown", onKey, true); };
  }, [open, modelPopOpen]);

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
      if (el.clientWidth !== lastW) { lastW = el.clientWidth; fitComposer(); }
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [open, hasServer]);

  useEffect(() => {
    if (!open || !drawer) return;
    const onKey = (e: KeyboardEvent) => { if (e.key === "Escape") { e.preventDefault(); setDrawer(null); } };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, drawer]);

  const editorAgent = drawer === "agent-edit" ? selectedAgent : null;
  const editorAgentId = editorAgent ? editorAgent.id : null;
  const editorRequest = useMemo(() => {
    if (drawer === "agent-new") return { mode: "create" as const, agent: null, onDone: () => setDrawer(null) };
    if (drawer === "agent-edit" && editorAgent) return { mode: "edit" as const, agent: editorAgent, onDone: () => setDrawer(null) };
    return null;
  }, [drawer, editorAgentId]);

  const activeNavKey = !open || !hasServer
    ? null
    : isDirectorSelected
      ? (activeChatId && activeChatId !== dirChatId ? `dc:${activeChatId}` : "dir")
      : selectedAgent
        ? ((expandedAgents[selectedAgent.id] ?? true) && agentChatsList(selectedAgent, machine).some((c) => c.chatId === activeChatId)
            ? `ac:${selectedAgent.id}:${activeChatId}`
            : `ag:${selectedAgent.id}`)
        : null;

  useNavSlide(navListRef, navPillRef, ".agp-hi-on", activeNavKey, {
    open,
    freshKey: `${machine}:${hasServer ? 1 : 0}`,
    onRow: (row) => { navPillRef.current?.classList.toggle("is-pin", !!row && row.classList.contains("agp-dir-pin")); },
  });

  const aiCatalog = useServerAiCatalog(machine);

  if (!open) return null;

  const routines = hasServer && snap ? snap.routines : [];
  const selectedPlans = routines.filter((r) => {
    const owner = (r.agent_id || "").trim();
    if (isDirectorSelected) return !owner || (!!director?.id && owner === director.id);
    return !!selectedAgent && owner === selectedAgent.id;
  });
  const selectedTasks = tasks.filter((t) => {
    const owner = (t.claimed_by || t.agent_id || "").trim();
    if (isDirectorSelected) return !owner || (!!director?.id && owner === director.id);
    return !!selectedAgent && owner === selectedAgent.id;
  });
  const openQueueCount = selectedTasks.filter((t) => t.state === "queued" || isTaskActive(t.state) || t.state === "blocked").length;
  const runningJobsCount = tasks.filter((t) => isTaskActive(t.state)).length;
  const directorStatus = director ? deriveAgentStatus(director, tasks) : "idle";
  const dirActiveJobs = director ? activeTaskCountForAgent(director, tasks) : runningJobsCount;
  const selStatus = selectedAgent ? deriveAgentStatus(selectedAgent, tasks) : "idle";
  const selStatusCls = agentStatusClass(selStatus);
  const selPaused = selStatus === "paused";
  const selTripped = selStatus === "circuit_open";

  const selectDirector = (chatId = dirChatId) => {
    setSelectedAgentId(director?.id || "__director__");
    setSelectedChatId(chatId);
    setAskErr("");
    setChatBootErr("");
  };

  const selectAgent = (agent: ServerAgent, explicitChatId?: string) => {
    setSelectedAgentId(agent.id);
    setExpandedAgents((prev) => ({ ...prev, [agent.id]: true }));
    setSelectedChatId(explicitChatId || agentChatsList(agent, machine)[0]?.chatId || null);
    setAskErr("");
    setChatBootErr("");
  };

  const runBusy = async (fn: () => Promise<void>) => {
    if (actionBusy) return;
    setActionBusy(true);
    try { await fn(); } finally { setActionBusy(false); }
  };

  const handleNewAgentChat = (agent: ServerAgent) =>
    runBusy(async () => {
      setChatBootErr("");
      const res = await createAgentChat(machine, agent.id);
      if (res.ok && res.chatId) {
        setExpandedAgents((prev) => ({ ...prev, [agent.id]: true }));
        setSelectedAgentId(agent.id);
        setSelectedChatId(res.chatId);
        void reloadHub(machine, true);
      } else {
        setChatBootErr(res.error || "Could not start new chat.");
      }
    });

  const postSelectedAgentAction = (action: string) =>
    runBusy(async () => {
      if (!selectedAgent) return;
      await postServerAgent(machine, { action, id: selectedAgent.id });
      await reloadHub(machine, true);
    });

  const openChatFull = (chatId?: string | null) => {
    if (!chatId) return;
    closePalette();
    closeRoutines();
    host.openChatById(chatId);
  };

  const openChatCtxMenu = (ev: MouseEvent, kind: "chat" | "dir-standing", agentId: string, chatId: string, label: string, busy: boolean) => {
    ev.preventDefault();
    ev.stopPropagation();
    setChatMenu({ kind, agentId, chatId, label, busy, x: ev.clientX, y: ev.clientY, confirmAction: false, acting: false });
  };

  const handleDeleteChatFromMenu = async () => {
    if (!chatMenu || chatMenu.kind !== "chat" || chatMenu.acting) return;
    if (!chatMenu.confirmAction) return setChatMenu((m) => (m ? { ...m, confirmAction: true } : null));
    const target = chatMenu;
    const rawId = bare(target.chatId);
    setChatMenu((m) => (m ? { ...m, acting: true } : null));
    try {
      const r = await api(at(machine, "/api/delete-chat"), { id: rawId, confirm: "delete" }).catch(() => null);
      if (!r || !r.ok) { setHubErr("Could not delete chat. It may be a standing chat or already removed."); setChatMenu(null); return; }
      setServerAgents((prev) => prev.map((a) => ({
        ...a,
        chat_ids: Array.isArray(a.chat_ids) ? a.chat_ids.filter((id) => bare(id) !== rawId) : a.chat_ids,
        chats: Array.isArray(a.chats) ? a.chats.filter((c) => bare(c.id) !== rawId) : a.chats,
      })));
      if (selectedChatId === target.chatId || activeChatId === target.chatId) {
        if (director && target.agentId === director.id) setSelectedChatId(dirChatId);
        else {
          const owner = serverAgents.find((a) => a.id === target.agentId);
          setSelectedChatId(owner ? agentChatsList(owner, machine).find((c) => c.chatId !== target.chatId)?.chatId || null : null);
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
    if (!chatMenu.confirmAction) return setChatMenu((m) => (m ? { ...m, confirmAction: true } : null));
    setChatMenu((m) => (m ? { ...m, acting: true } : null));
    const res = await clearDirectorChat(machine);
    setChatMenu(null);
    if (!res.ok) setHubErr(res.error || "Could not clear Director conversation.");
    else void reloadHub(machine, true);
  };

  const editNewestQueuedLocal = async () => {
    const p = activeChatPane;
    if (!p?.q?.items?.length) return false;
    const last = p.q.items[p.q.items.length - 1];
    try {
      const r = await api("/api/unqueue", { agent: p.id, qid: last.qid });
      if (r && r.ok) {
        const cur = askText.trim();
        setAskText(cur ? `${last.text}\n\n${cur}` : last.text);
        requestAnimationFrame(() => composerRef.current?.focus());
        return true;
      }
    } catch {}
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
        if (!res.ok) return restoreOnErr(res.error || "Could not send message.");
        if (res.chat_id) {
          setDirChatId(res.chat_id);
          setSelectedChatId(res.chat_id);
          await hydrateAndScroll(res.chat_id);
        } else if (activeTl) toLatest(activeTl);
        return;
      }

      if (!selectedAgent) return;
      const isDirSpawned = isDirectorSelected && !!activeChatId && activeChatId !== dirChatId;
      let targetChatId = activeChatId;
      if (!targetChatId) {
        const created = await createAgentChat(machine, selectedAgent.id);
        if (!created.ok || !created.chatId) return restoreOnErr(created.error || `Could not open chat for ${selectedAgent.name}.`);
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
      if (!sendRes || sendRes.ok === false) return restoreOnErr((sendRes && sendRes.error) || "Could not send message.");
      await hydrateAndScroll(targetChatId);
      void reloadHub(machine, true);
    } finally {
      setAskBusy(false);
    }
  };

  const stopActive = () => {
    if (activeChatId) void api(at(machine, "/api/stop"), { agent: bare(activeChatId) }).catch(() => null);
  };

  const optimisticAgentUpdate = async (
    patch: Partial<ServerAgent>,
    payload: Record<string, unknown>,
    fallbackErr: string,
    beforeUpdate?: () => Promise<{ ok?: boolean; error?: string } | null>,
    afterOk?: () => void
  ) => {
    if (!selectedAgent || modelSaving) return;
    const targetId = selectedAgent.id;
    const prevAgents = serverAgents;
    setServerAgents((list) => list.map((a) => (a.id === targetId ? { ...a, ...patch } : a)));
    setModelSaving(true);
    setAskErr("");
    try {
      if (beforeUpdate) {
        const pre = await beforeUpdate();
        if (pre && pre.ok === false) { setServerAgents(prevAgents); setAskErr(pre.error || fallbackErr); return; }
      }
      const res = await postServerAgent(machine, { action: "update", id: targetId, ...payload });
      if (!res || res.ok === false) { setServerAgents(prevAgents); setAskErr((res && res.error) || fallbackErr); return; }
      afterOk?.();
      await reloadHub(machine, true);
    } finally {
      setModelSaving(false);
    }
  };

  const updateAgentModel = (nextAi: string, nextModel: string | null, nextEffort?: string | null) => {
    const effVal = nextEffort === undefined ? (selectedAgent?.effort || null) : nextEffort;
    const payload: Record<string, unknown> = { ai: nextAi || null, model: nextModel || null };
    if (nextEffort !== undefined) payload.effort = nextEffort;
    return optimisticAgentUpdate(
      { ai: nextAi || null, model: nextModel || null, effort: effVal },
      payload,
      "Could not update model.",
      undefined,
      () => {
        if (activeChatId && nextAi) {
          const pane = H.agents.get(activeChatId);
          if (pane) pane.ai = nextAi;
        }
      }
    );
  };

  const resolvedModel = resolveAgentAiModel(selectedAgent, activeChatPane?.ai || null, aiCatalog);
  const availableAis = serverAis(aiCatalog);
  const pickerRows = serverModelRowsFor(aiCatalog, resolvedModel.effectiveAi);
  const currentEffort = selectedAgent?.effort || "high";
  const curModelRow = rowOf(resolvedModel.effectiveAi, resolvedModel.effectiveModelId, aiCatalog?.rawAi);

  const effChoice = effortChoiceFor(
    resolvedModel.effectiveAi,
    resolvedModel.effectiveModelId,
    currentEffort,
    aiCatalog?.rawAi || {},
    (id, way) => {
      const lv = way.split("-").find((w) => w === "low" || w === "medium" || w === "high" || w === "xhigh" || w === "max") || null;
      void updateAgentModel(resolvedModel.effectiveAi, id, lv);
    },
    (id) => { void updateAgentModel(resolvedModel.effectiveAi, selectedAgent?.model || null, id); }
  );
  const acctChoice = accountChoice(activeChatPane || null, resolvedModel.effectiveAi, aiCatalog?.rawAi || {}, machine, selectedAgent?.account);

  const dirSpawnedActive = isDirectorSelected && activeChatId ? directorSpawnedChats.find((c) => c.chatId === activeChatId) || null : null;
  const agentNameTitle = !hasServer
    ? "Agents"
    : dirSpawnedActive
      ? ((activeChatPane?.name && activeChatPane.name !== "New chat" ? activeChatPane.name : dirSpawnedActive.label) || director?.name || "Director")
      : isDirectorSelected ? (director?.name || "Director") : (selectedAgent?.name || "Agent");

  const metaParts: string[] = [];
  if (hasServer) {
    metaParts.push(activeChatPane?.busy ? "Working" : agentStatusLabel(selStatus));
  } else {
    metaParts.push(serversLoading ? "Checking servers" : webMode ? "Starting" : "No server paired");
  }
  if (hasServer && selectedAgent) {
    metaParts.push(
      resolvedModel.effectiveModelLabel ? `${resolvedModel.effectiveAiLabel} · ${resolvedModel.effectiveModelLabel}` : resolvedModel.effectiveAiLabel
    );
  }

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
    : modelSaving ? <span class="now">Saving</span> : null;
  const quickPrompts = isDirectorSelected ? ["What's running?", "Summarize today"] : ["Summarize status", "Check open jobs"];

  const drawerMeta = drawer
    ? ({
        connections: { aria: "Connections", title: "Connections" },
        skills: { aria: "Skills", title: "Skills" },
        "agent-new": { aria: "New agent", title: "New agent" },
        "agent-edit": { aria: "Edit agent", title: `Edit ${selectedAgent?.name || "agent"}` },
      })[drawer]
    : null;

  return (
    <>
      <nav class="st-nav agp-nav" aria-label="Agents">
        <div class="side-head" data-drag><SideHead /></div>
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
              <select class="r-sel dir-srv-sel" aria-label="Target server" value={machine} onChange={(e) => {
                setDirChatId(null); setSelectedAgentId(null); setSelectedChatId(null);
                setSelectedServerId((e.target as HTMLSelectElement).value);
              }}>
                {servers.map((srv) => <option key={srv.id || "local"} value={srv.id}>{srv.name}</option>)}
              </select>
            </div>
          )}

          {!hasServer && (
            <div class="agp-no-srv">
              <div class="dir-srv-pill is-empty" title="No headless Linux server paired">
                <span class={"rt-dot " + (serversLoading ? "running" : "idle")} aria-hidden="true"></span>
                <span class="dir-srv-name">{serversLoading ? "Checking…" : "No server"}</span>
                <span class="dir-srv-tag">{serversLoading ? "Scan" : "Offline"}</span>
              </div>
              <p class="agp-no-srv-note">
                {webMode
                  ? "Connecting to the local headless server…"
                  : "Pair a headless Linux host to connect Director and 24/7 agents."}
              </p>
            </div>
          )}

          {hasServer && (
            <>
              <button type="button" id="agp-dir-pin"
                class={"agp-dir-pin" + (isDirectorSelected && activeChatId === dirChatId ? " on agp-hi-on" : "")}
                aria-current={isDirectorSelected && activeChatId === dirChatId ? "page" : undefined}
                onClick={() => selectDirector()}
                onContextMenu={(ev) =>
                  dirChatId && openChatCtxMenu(
                    ev as unknown as MouseEvent, "dir-standing", director?.id || "__director__",
                    dirChatId, director?.name || "Director", directorStatus === "working" || !!H.agents.get(dirChatId)?.busy,
                  )
                }>
                <span class="agp-dir-copy"><b>{director?.name || "Director"}</b><small>{dirActiveJobs > 0 ? `${dirActiveJobs} active` : "Standing chat"}</small></span>
                {directorStatus === "working" || (isDirectorSelected && activeChatId === dirChatId && !!activeChatPane?.busy)
                  ? <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span>
                  : <span class="dot-live" aria-hidden="true"></span>}
              </button>

              {directorSpawnedChats.length > 0 && (
                <div id="agp-dir-chats" class="agp-agent-chats" role="group" aria-label="Director chats">
                  <ChatNavItems items={directorSpawnedChats} isParentSelected={isDirectorSelected} activeChatId={activeChatId}
                    onSelect={(cid) => selectDirector(cid)} onContextMenu={(ev, cid, lbl, b) => openChatCtxMenu(ev, "chat", director?.id || "__director__", cid, lbl, b)} />
                </div>
              )}

              <div class="agp-sec-head">
                <span>Agents</span>
                <button type="button" id="agp-add-agent" class="agp-sec-add" title="New agent" aria-label="New agent" onClick={() => setDrawer("agent-new")}>{I.plusSm}</button>
              </div>

              <ul class="agp-agent-list" role="list">
                {specialistAgents.length === 0 ? <li class="agp-empty-nav"><span>No agents yet.</span></li> : specialistAgents.map((agent) => {
                  const st = deriveAgentStatus(agent, tasks), agentChats = agentChatsList(agent, machine);
                  const isSelected = !isDirectorSelected && selectedAgent?.id === agent.id;
                  const isExpanded = expandedAgents[agent.id] !== undefined ? expandedAgents[agent.id] : isSelected;
                  const activeJobs = activeTaskCountForAgent(agent, tasks);
                  const rowHiOn = isSelected && !(isExpanded && agentChats.some((c) => c.chatId === activeChatId));
                  return (
                    <li key={agent.id} class={"agp-agent-item" + (isSelected ? " sel" : "")}>
                      <div class={"agp-agent-row" + (isSelected ? " on" : "") + (rowHiOn ? " agp-hi-on" : "")}>
                        <button type="button" class="agp-tw" aria-expanded={isExpanded ? "true" : "false"} aria-label={(isExpanded ? "Collapse " : "Expand ") + agent.name}
                          onClick={() => setExpandedAgents((prev) => ({ ...prev, [agent.id]: !isExpanded }))}>{Chevron}</button>
                        <button type="button" class="agp-agent-btn" title={[agent.name, agent.role_summary].filter(Boolean).join(" · ")} onClick={() => selectAgent(agent)}>
                          <b>{agent.name}</b>
                          {activeJobs > 0 && <small class="agp-badge">{activeJobs}</small>}
                          {st === "working" ? (
                            <span class="s-ind" aria-hidden="true"><Stars variant="mini" size={16} /></span>
                          ) : (
                            <span class={"ag-dot " + agentStatusClass(st)} aria-hidden="true"></span>
                          )}
                          <span class="agp-ai" aria-hidden="true"><AiLogo ai={agent.ai || aiCatalog?.defaultAi || "claude"} size={12} /></span>
                        </button>
                        <button type="button" class="agp-chat-add" title={"New chat with " + agent.name} aria-label={"New chat with " + agent.name} disabled={actionBusy}
                          onClick={(e) => { e.stopPropagation(); void handleNewAgentChat(agent); }}>{I.plusSm}</button>
                      </div>
                      {isExpanded && (
                        <div class="agp-agent-chats" role="group" aria-label={`Chats with ${agent.name}`}>
                          {agentChats.length === 0 ? (
                            <button type="button" class="agp-chat-empty" disabled={actionBusy} onClick={() => void handleNewAgentChat(agent)}>+ New chat</button>
                          ) : (
                            <ChatNavItems items={agentChats} isParentSelected={isSelected} activeChatId={activeChatId} skipStandingMenu
                              onSelect={(cid) => selectAgent(agent, cid)} onContextMenu={(ev, cid, lbl, b) => openChatCtxMenu(ev, "chat", agent.id, cid, lbl, b)} />
                          )}
                        </div>
                      )}
                    </li>
                  );
                })}
              </ul>
            </>
          )}
        </div>
        <div class="st-nav-foot">
          <span class="ver">{hasServer ? `${serverAgents.length} ${serverAgents.length === 1 ? "agent" : "agents"}` : serversLoading ? "Checking…" : "No server"}</span>
        </div>
        <Grip />
      </nav>

      <div class="st-main agp-main" id="dir-shell">
        <header class="top agp-topbar" data-drag>
          <div class="dir-top-left">
            <span class={"ag-dot " + (chatBusy ? "working" : selStatusCls)} aria-hidden="true"></span>
            <span class="pname dir-title">{agentNameTitle}</span>
            {metaParts.length > 0 && <span class="dir-top-meta">{metaParts.join(" · ")}</span>}
          </div>
          <span class="grow" />
          {hasServer && selectedAgent && selTripped && (
            <button type="button" class="pill sm main" disabled={actionBusy} onClick={() => void postSelectedAgentAction("reset_circuit")}>Reset circuit</button>
          )}
          <button type="button" ref={moreBtnRef} id="agent-actions" class={"icon" + (menuOpen ? " on" : "")} aria-label="More actions" title="More actions"
            aria-haspopup="menu" aria-expanded={menuOpen ? "true" : "false"}
            onClick={(ev) => { ev.stopPropagation(); menuByKeyRef.current = ev.detail === 0; setMenuOpen((v) => !v); }}>{MoreDots}</button>
        </header>

        <PullBar keep="fridae-agent-head" what="the agent's bar" bar="chathead" drawer={menuOpen ? {
          w: 236, h: "fit", lockWidth: true, dismiss: () => setMenuOpen(false), stay: "#agent-actions",
          body: (
            <div ref={moreMenuRef} class="top-morph-menu" role="menu" aria-label="Agent actions"
              onKeyDown={(ev) => cycleMenuKey(moreMenuRef.current, ev, {
                onEscape: () => { setMenuOpen(false); moreBtnRef.current?.focus({ preventScroll: true }); },
                onTab: () => setMenuOpen(false),
              })}>
              {hasServer && selectedAgent && !isDirectorSelected && (
                <button type="button" role="menuitem" tabIndex={-1} disabled={actionBusy}
                  onClick={() => { setMenuOpen(false); void postSelectedAgentAction(selPaused ? "resume" : "pause"); }}>
                  {selPaused ? "Resume" : "Pause"}
                </button>
              )}
              {hasServer && selectedAgent && (
                <button type="button" role="menuitem" tabIndex={-1} onClick={() => { setMenuOpen(false); setDrawer("agent-edit"); }}>Edit</button>
              )}
              {hasServer && selectedAgent && <hr />}
              {!hasServer && (
            <div class="agp-no-srv">
              <div class="dir-srv-pill is-empty" title="No headless Linux server paired">
                <span class={"rt-dot " + (serversLoading ? "running" : "idle")} aria-hidden="true"></span>
                <span class="dir-srv-name">{serversLoading ? "Checking…" : "No server"}</span>
                <span class="dir-srv-tag">{serversLoading ? "Scan" : "Offline"}</span>
              </div>
              <p class="agp-no-srv-note">
                {webMode
                  ? "Connecting to the local headless server…"
                  : "Pair a headless Linux host to connect Director and 24/7 agents."}
              </p>
            </div>
          )}

          {hasServer && (
                <button type="button" role="menuitem" tabIndex={-1} id="rt-tab-connections"
                  onClick={() => { setMenuOpen(false); setDrawer(drawer === "connections" ? null : "connections"); }}>
                  Connections
                </button>
              )}
              <button type="button" role="menuitem" tabIndex={-1} id="rt-tab-skills"
                onClick={() => { setMenuOpen(false); setDrawer(drawer === "skills" ? null : "skills"); }}>
                Skills
              </button>
            </div>
          ),
        } : null}>
          <div class="conv"><span class="chat-title-text"><span>{activeChatPane?.name && activeChatPane.name !== "New chat" ? activeChatPane.name : agentNameTitle}</span></span></div>
          {activeChatPane && <ContextTop p={activeChatPane} />}
          {metaParts.length > 0 && <span class="meta">{metaParts.join(" · ")}</span>}
        </PullBar>

        {hubErr && <div class="rt-err-banner dir-banner" role="alert">{hubErr}</div>}

        <div class={"dir-workspace agp-workspace" + (hasServer ? " with-side" : "")}>
          <section class="dir-chat-pane" ref={chatPaneRef} aria-label={`${agentNameTitle} conversation`}>
            {hasServer ? <>
              <ChatTimeline tl={activeTl} relayoutRef={tlRelayoutRef}
                banner={chatBootErr ? <div class="rt-err-banner dir-boot-err" role="alert">{chatBootErr}</div> : null}
                empty={
                  <div class="dir-welcome">
                    <div class="dir-welcome-orb">{AgentIcon}</div>
                    <h2>{agentNameTitle}</h2>
                    <p>{selectedAgent?.role_summary || (isDirectorSelected ? "Run jobs, schedule plans, or manage agents." : `Start a thread with ${agentNameTitle}.`)}</p>
                    <div class="dir-suggestions">{quickPrompts.map((p) => <button key={p} type="button" class="rt-chip" onClick={() => void submitMessage(p)}>{p}</button>)}</div>
                  </div>
                } />

              <div class="dock" ref={dockRef}>
                {askErr && <p class="rt-card-err dir-ask-err" role="alert">{askErr}</p>}
                <div class="composer">
                  <div class="cm-glass" aria-hidden="true" />
                  <div class="c-bar">
                    <span class="c-picks"><span class="pick dir-model-pick">
                      <button type="button" ref={modelBtnRef} id="dir-model-btn" class="chip model-chip"
                        aria-haspopup="dialog" aria-expanded={modelPopOpen ? "true" : "false"} disabled={!selectedAgent}
                        onClick={(ev) => {
                          ev.stopPropagation();
                          setModelPopOpen((v) => { if (!v) void refreshServerAiCatalog(machine); return !v; });
                        }}
                        title={[
                          resolvedModel.effectiveAiLabel,
                          curModelRow ? curModelRow.name : resolvedModel.effectiveModelLabel,
                          effChoice?.on ? EFFORT_NAMES[effChoice.on] || wayName(effChoice.on) : "",
                        ].filter(Boolean).join(" · ") + ". Press to change the AI, its model or the effort."}>
                        <AiLogo ai={resolvedModel.effectiveAi} size={16} />
                        <span class="model-name">{chipLabel}</span>
                        {effChoice?.on && <span class="m-eff">{effortWord(effChoice.on)}</span>}
                      </button>
                    </span></span>
                    <span class="c-now" title={chatBusy ? activeChatPane?.now || "" : ""}>{composerNow}</span>
                  </div>

                  <div class="c-write">
                    <textarea ref={composerRef} rows={1}
                      aria-label={isDirectorSelected ? "Message Director" : `Message ${agentNameTitle}`}
                      placeholder={
                        chatBusy
                          ? (followUp === "steer"
                              ? `Steer while working (${MOD_KEY_LABEL} to queue)`
                              : `Queue while working (${MOD_KEY_LABEL} to steer)`)
                          : (isDirectorSelected ? "Message Director" : `Message ${agentNameTitle}`)
                      }
                      value={askText} disabled={askBusy}
                      onInput={(e) => { setAskText((e.target as HTMLTextAreaElement).value); fitComposer(); }}
                      onKeyDown={(e) => {
                        if (e.isComposing) return;
                        const mod = MAC ? e.metaKey : e.ctrlKey, qItems = activeChatPane?.q?.items;
                        if (
                          e.key === "Enter" && mod && e.shiftKey && !e.altKey
                          && Array.isArray(qItems) && qItems.length && !activeChatPane?.q?.paused
                        ) {
                          e.preventDefault();
                          void steerOldestQueued(activeChatPane);
                        } else if (
                          e.key === "ArrowUp" && e.altKey && !mod && !e.shiftKey
                          && composerRef.current?.selectionStart === 0
                          && composerRef.current?.selectionEnd === 0
                          && Array.isArray(qItems) && qItems.length
                        ) {
                          e.preventDefault();
                          void editNewestQueuedLocal();
                        } else if (e.key === "Enter" && mod && !e.shiftKey && !e.altKey && chatBusy && hasAskText) {
                          e.preventDefault();
                          void submitMessage(undefined, followUp !== "steer");
                        } else if (e.key === "Enter" && !e.shiftKey && !mod) {
                          e.preventDefault();
                          void submitMessage();
                        }
                      }} />
                    {chatBusy && hasAskText && (
                      <button type="button" class="c-alt-send" disabled={askBusy}
                        title={`${followUp === "steer" ? "Queue for next turn" : "Steer right now"} (${MOD_KEY_LABEL})`}
                        onClick={() => void submitMessage(undefined, followUp !== "steer")}>
                        {followUp === "steer" ? "Queue" : "Steer"}
                      </button>
                    )}
                    <button type="button"
                      class={"send" + (showStop ? " stop" : chatBusy && followUp === "steer" ? " steer" : "")}
                      aria-label={showStop ? "Stop" : chatBusy ? (followUp === "steer" ? "Steer now" : "Queue message") : "Send"}
                      title={
                        showStop ? "Stop" : chatBusy
                          ? (followUp === "steer"
                              ? `Steer right now (Enter). ${MOD_KEY_LABEL} queues instead.`
                              : `Queue until it finishes (Enter). ${MOD_KEY_LABEL} steers now.`)
                          : "Send"
                      }
                      disabled={!showStop && (askBusy || !hasAskText)}
                      onClick={() => { if (showStop) stopActive(); else void submitMessage(); }}>
                      <span class="stars" aria-hidden="true"></span>
                      <svg class="i-send" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor"
                        stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                        <path d="M8 13V3M3.5 7.5 8 3l4.5 4.5" />
                      </svg>
                      <svg class="i-stop" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
                        <rect width="12" height="12" rx="2.5" fill="currentColor" />
                      </svg>
                    </button>
                  </div>

                  <Sprout open={modelPopOpen && !!selectedAgent} cls="pop dir-pop-wrap" kind="model">
                    {modelPopOpen && selectedAgent && (
                      <div class="pop-in" ref={modelPopRef}>
                        <div class={"menu picker" + (!effChoice && !acctChoice ? " own" : "")}
                          role="dialog" aria-label="AI and model">
                          <ModelPickerPanel ais={availableAis} ai={resolvedModel.effectiveAi}
                            have={aiCatalog?.installed || {}} list={pickerRows} chosen={resolvedModel.effectiveModelId}
                            eff={effChoice} aiStatus={aiCatalog?.rawAi}
                            effortExtra={acctChoice ? (
                              <AccountSection p={activeChatPane || null} ai={resolvedModel.effectiveAi}
                                aiStatus={aiCatalog?.rawAi || {}} machine={machine} selectedName={selectedAgent?.account}
                                onPicked={(acct: Acct) => optimisticAgentUpdate(
                                  { account: acct.name },
                                  { account: acct.name },
                                  "Could not save agent account.",
                                  activeChatId
                                    ? () => api(at(machine, "/api/chat-account"), { agent: bare(activeChatId), account: acct.name })
                                        .catch(() => ({ ok: false, error: "Could not switch account." }))
                                    : undefined,
                                )} />
                            ) : null}
                            disabled={modelSaving} aiDisabled={chatBusy}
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
                                picked.effort !== undefined ? picked.effort : (selectedAgent.effort || null),
                              );
                            }}
                            onPickEffort={(id) => effChoice?.pick(id)}
                            aiTitle={(id, name, missing) =>
                              (id === resolvedModel.effectiveAi ? `${agentNameTitle} uses ${name}.` : `Use ${name} for ${agentNameTitle}.`)
                              + (chatBusy && id !== resolvedModel.effectiveAi ? " Wait for the current reply to finish before switching AI." : "")
                              + (missing ? ` ${name} is not installed on ${activeServer?.name || "this server"}.` : "")
                            } />
                        </div>
                      </div>
                    )}
                  </Sprout>
                </div>
              </div>
            </> : (
              <div class="dir-empty-stage">
                <div class="dir-pair-card">
                  <div class="dir-pair-visual" aria-hidden="true">
                    <div class="dir-pair-node is-local">
                      <span class="dir-pair-ico">{PAIR_DESKTOP_ICON}</span>
                      <span class="dir-pair-lbl">{hereName}</span>
                    </div>
                    <div class={"dir-pair-bridge" + (serversLoading || discoveredHosts.length > 0 ? " is-live" : "")}>
                      <span class="dir-pair-rail"><span class="dir-pair-pulse" /></span>
                      <span class="dir-pair-hub">{AgentIcon}</span>
                      <span class="dir-pair-rail"><span class="dir-pair-pulse delay" /></span>
                    </div>
                    <div class={"dir-pair-node is-remote" + (discoveredHosts.length > 0 ? " is-found" : "")}>
                      <span class="dir-pair-ico">
                        {PAIR_SERVER_ICON}
                        <span class={"dir-pair-led" + (discoveredHosts.length > 0 ? " on" : serversLoading ? " scan" : "")} />
                      </span>
                      <span class="dir-pair-lbl">{discoveredHosts[0]?.name || "Linux server"}</span>
                    </div>
                  </div>

                  <div class="dir-pair-copy">
                    <span class="dir-pair-eyebrow">{webMode ? "HEADLESS HOST" : "ALWAYS-ON AGENTS"}</span>
                    <h2>{serversLoading ? "Checking your servers…" : webMode ? "Starting agents…" : "Pair a Linux server"}</h2>
                    <p>
                      {serversLoading
                        ? "Looking for paired headless Linux hosts on your network."
                        : webMode
                          ? "Connecting to Director and your autonomous workspace."
                          : "Run Director, scheduled plans, and multi-stage pipelines 24/7 — even while this computer is asleep."}
                    </p>
                  </div>

                  {!webMode && (
                    <div class="dir-pair-caps" role="list">
                      <div class="dir-pair-cap" role="listitem">
                        <b>Director</b>
                        <span>Coordinates work across projects</span>
                      </div>
                      <div class="dir-pair-cap" role="listitem">
                        <b>Pipelines</b>
                        <span>Multi-stage review, fix &amp; release</span>
                      </div>
                      <div class="dir-pair-cap" role="listitem">
                        <b>Cron &amp; Watch</b>
                        <span>Schedules that run while away</span>
                      </div>
                    </div>
                  )}

                  {!webMode && discoveredHosts.length > 0 && (
                    <div class="dir-pair-found">
                      <span class="rt-dot ok" aria-hidden="true" />
                      <div class="dir-pair-found-copy">
                        <b>{discoveredHosts[0].name}</b>
                        <small>Found on network · {discoveredHosts[0].addr}{discoveredHosts.length > 1 ? ` (+${discoveredHosts.length - 1} more)` : ""}</small>
                      </div>
                      <button type="button" class="pill sm main" onClick={() => { closeRoutines(); openSetup("computers"); }}>
                        Pair now
                      </button>
                    </div>
                  )}

                  {!webMode && discoveredHosts.length === 0 && pairedMachines.length > 0 && (
                    <div class="dir-pair-found is-offline">
                      <span class="rt-dot idle" aria-hidden="true" />
                      <div class="dir-pair-found-copy">
                        <b>{pairedMachines.length === 1 ? pairedMachines[0].name : `${pairedMachines.length} paired computers`}</b>
                        <small>Offline or desktop-only · pair a headless Linux server</small>
                      </div>
                    </div>
                  )}

                  {!webMode && (
                    <div class="dir-pair-actions">
                      <button type="button" class={"pill" + (discoveredHosts.length > 0 ? "" : " main")} onClick={() => { closeRoutines(); openSetup("computers"); }}>
                        {discoveredHosts.length > 0 ? "Manage computers" : "Pair a server"}
                      </button>
                      <button type="button" class="pill" disabled={serversLoading} onClick={() => refreshServers()}>
                        {serversLoading ? "Checking…" : "Check again"}
                      </button>
                    </div>
                  )}

                  {!webMode && (
                    <p class="dir-pair-foot">
                      {discoverChecked && discoveredHosts.length === 0
                        ? "Run Fridae headless on any Linux machine or Docker host, then pair over LAN or Tailscale."
                        : "Connects directly over LAN or Tailscale with one-time code or approval."}
                    </p>
                  )}
                </div>
              </div>
            )}
          </section>

          {hasServer && (
            <SideDrawer storageKey="dir-side-shut" defaultOpen={false} badge={openQueueCount} label="Jobs and plans"
              openTitle="Show jobs and plans" closeTitle="Hide jobs and plans" panelId="dir-side-panel">
              <div class="dir-side-head">
                <SlideTabs<SideTab> label="Jobs and plans" cls="dir-side-tabs" value={sideTab} onChange={setSideTab} items={[
                  { id: "jobs", domId: "rt-tab-jobs", label: "Jobs", count: openQueueCount || undefined },
                  { id: "plans", domId: "rt-tab-plans", label: "Plans", count: selectedPlans.length || undefined },
                ]} />
              </div>
              <div class="dir-side-body">
                {sideTab === "jobs" && (
                  <TaskQueueTab machine={machine} agents={serverAgents} tasks={selectedTasks} allTasks={tasks}
                    scopedAgentId={selectedAgent?.id || null} scopedAgentName={isDirectorSelected ? null : (selectedAgent?.name || null)}
                    loading={hubLoading} onReload={() => reloadHub(machine)} onOpenChat={openChatFull} />
                )}
                {sideTab === "plans" && (
                  <PlansPanel machine={machine} routines={selectedPlans} projects={projects}
                    agentName={isDirectorSelected ? null : (selectedAgent?.name || null)} onOpenChat={openChatFull} />
                )}
              </div>
            </SideDrawer>
          )}
        </div>

        {drawer && drawerMeta && (
          <div class="dir-drawer-backdrop" onClick={(e) => { if (e.target === e.currentTarget) setDrawer(null); }}>
            <section class="dir-drawer" role="dialog" aria-modal="true" aria-label={drawerMeta.aria}>
              <header class="dir-drawer-head">
                <h2>{drawerMeta.title}</h2>
                <span class="grow"></span>
                <button type="button" class="icon" aria-label="Close" title="Close" onClick={() => setDrawer(null)}>{X}</button>
              </header>
              <div class="dir-drawer-body">
                {drawer === "connections" && hasServer && (
                  <LazyChunk<IntegrationsTabProps>
                    load={() => import("../agents/IntegrationsTab").then((m) => m.IntegrationsTab)}
                    props={{ machine, agents: serverAgents, selectedAgentId: selectedAgent?.id || null }} />
                )}
                {drawer === "skills" && (
                  <LazyChunk<MarketplaceTabProps>
                    load={() => import("../agents/MarketplaceTab").then((m) => m.MarketplaceTab)}
                    props={{
                      machine,
                      agents: hasServer ? serverAgents : [],
                      onSkillsChanged: () => { if (hasServer) void reloadHub(machine); },
                    }} />
                )}
                {(drawer === "agent-new" || drawer === "agent-edit") && hasServer && (
                  <AgentsTab machine={machine} agents={serverAgents} tasks={tasks} loading={hubLoading}
                    limits={agentLimits} onReload={() => reloadHub(machine)}
                    onOpenChat={openChatFull} editorRequest={editorRequest} />
                )}
              </div>
            </section>
          </div>
        )}

        {chatMenu && (
          <div ref={chatMenuRef} id="agp-chat-menu" class="menu ctx on" role="menu" aria-label={chatMenu.label}
            onKeyDown={(ev) => cycleMenuKey(chatMenuRef.current, ev, { onTab: () => setChatMenu(null), preventTab: true })}>
            <button type="button" role="menuitem" tabIndex={-1} onClick={() => { const cid = chatMenu.chatId; setChatMenu(null); openChatFull(cid); }}>Open in Chat</button>
            <hr />
            {chatMenu.kind === "chat" ? (
              <button type="button" role="menuitem" class="danger" tabIndex={-1} disabled={chatMenu.acting} onClick={() => void handleDeleteChatFromMenu()}>
                {chatMenu.acting ? "Deleting…" : chatMenu.confirmAction ? (chatMenu.busy ? "Confirm stop & delete" : "Confirm delete") : (chatMenu.busy ? "Stop & delete chat…" : "Delete chat…")}
              </button>
            ) : (
              <button type="button" role="menuitem" class="danger" tabIndex={-1} disabled={chatMenu.acting || chatMenu.busy}
                title={chatMenu.busy ? "Wait until Director finishes before clearing" : undefined} onClick={() => void handleClearDirectorFromMenu()}>
                {chatMenu.acting ? "Clearing…" : chatMenu.confirmAction ? "Confirm clear conversation" : "Clear conversation…"}
              </button>
            )}
          </div>
        )}
      </div>
    </>
  );
}
