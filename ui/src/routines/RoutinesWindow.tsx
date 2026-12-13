/* A peer owns its chats, jobs and plans. Changing server replaces the entire session. */
import type { ComponentType } from "preact";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { host } from "../host";
import { H } from "../chat/host";
import { C, closePops } from "../chat/compose";
import { useChatStatusTick, useTick } from "../chat/chatStore";
import { PullBar, type Drawer as PullDrawer } from "../chat/PullBar";
import { ContextTop } from "../chat/Context";
import { FindBar } from "../chat/Find";
import { ChatActions } from "../chat/Head";
import { ChangesPanel } from "../changes/Changes";
import { useAgain, useStore } from "../store";
import { cssZoom, post } from "../util";
import { closeRoutines, openSetup } from "../windows";
import { AgentIcon, Chevron, ChangesIcon, X } from "../ui/icons";
import { SlideTabs } from "../ui/SlideTabs";
import { AgentsTab } from "../agents/AgentsHub";
import type { IntegrationsTabProps } from "../agents/IntegrationsTab";
import type { MarketplaceTabProps } from "../agents/MarketplaceTab";
import { deriveAgentStatus, isTaskActive, loadServerAgents, loadTasks, postServerAgent, type ServerAgent, type ServerAgentLimits, type TaskItem } from "../agents/agents";
import { clearDirectorChat, createAgentChat, ensureDirectorChat, syncServerAgentChatIds, useHeadlessServers } from "../agents/servers";
import { AgentBadge } from "../agents/Identity";
import { AG_ICONS as I } from "../agents/shared";
import { at, bare, isHome } from "../remote/route";
import { loadRoutines, setRoutinesMachine } from "./routines";
import { closePalette } from "../palette/state";
import { AgentSidebar, DirectorMark, type Page as Drawer } from "./AgentSidebar";
import { agentThreads, peerNavigation } from "./agentNavigation";
import { AgentConversation } from "./AgentConversation";
import { AgentWork } from "./AgentWork";
import { tasksForAgent, plansForAgent } from "./agentWorkModel";

type SideTab = "jobs" | "plans";
type Surface = "work" | "actions" | "changes" | "find" | "chat" | null;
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

function routeInitialView(raw: string | null | undefined, hasServer: boolean): { side: SideTab; drawer: Drawer } {
  if (raw === "skills" || raw === "marketplace") return { side: "jobs", drawer: "skills" };
  if (raw === "connections" || raw === "integrations") return { side: "jobs", drawer: hasServer ? "connections" : null };
  if (raw === "plans" || raw === "all") return { side: "plans", drawer: null };
  return { side: "jobs", drawer: null };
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


export function RoutinesWindow() {
  const hosts = useHeadlessServers();
  const [target, setTarget] = useState<string | null>(null);
  const server = hosts.servers.find(s=>s.id===target) || hosts.primary;
  return <AgentSession key={server ? "server:"+server.id : "offline"} hosts={hosts} server={server} changeServer={setTarget} />;
}

function AgentSession({ hosts, server:activeServer, changeServer }: {
  hosts: ReturnType<typeof useHeadlessServers>;
  server: ReturnType<typeof useHeadlessServers>["primary"];
  changeServer(id: string): void;
}) {
  useTick();
  const again = useAgain();
  const open = useStore((s) => s.routinesOpen);
  const requestedTab = useStore((s) => s.routinesTab);
  const snap = useStore((s) => s.routines);
  const webMode = useStore((s) => !!s.status?.web_mode);
  const hereName = useStore((s) => s.here || (typeof s.status?.here === "string" ? s.status.here : "") || "This computer");
  const pairedMachines = useStore((s) => s.machines);


  const { servers, loading:serversLoading, refresh:refreshServers } = hosts;
  const [discoveredHosts, setDiscoveredHosts] = useState<DiscoveredHost[]>([]);
  const [discoverChecked, setDiscoverChecked] = useState(false);
  const hasServer = !!activeServer;
  const machine = activeServer ? activeServer.id : "";

  const [sideTab, setSideTab] = useState<SideTab>(() => routeInitialView(requestedTab, hasServer).side);
  const [drawer, setDrawer] = useState<Drawer>(() => routeInitialView(requestedTab, hasServer).drawer);
  const [serverAgents, setServerAgents] = useState<ServerAgent[]>(() => cachedAgentsByMachine.get(machine) || []);
  const [agentLimits, setAgentLimits] = useState<ServerAgentLimits | undefined>(undefined);
  const [tasks, setTasks] = useState<TaskItem[]>([]);
  const [hubLoading, setHubLoading] = useState(false);
  const [hubErr, setHubErr] = useState("");
  const [actionBusy, setActionBusy] = useState(false);
  const hubReqRef = useRef(0);

  const [selectedAgentId, setSelectedAgentId] = useState<string | null>(null);
  const [selectedChatId, setSelectedChatId] = useState<string | null>(null);
  const [chatBootErr, setChatBootErr] = useState("");
  const [chatMenu, setChatMenu] = useState<ChatCtxMenu>(null);
  const moreBtnRef = useRef<HTMLButtonElement>(null);
  const moreMenuRef = useRef<HTMLDivElement>(null);
  const chatMenuRef = useRef<HTMLDivElement>(null);

  const [surface,setSurface] = useState<Surface>(null);
  const [creating,setCreating] = useState(false);
  const remembered = useRef(new Map<string,string>());
  const dismiss = () => { setCreating(false); setSurface(null); };
  const show = (next: Drawer) => { dismiss(); setDrawer(next); };
  const { director, agents: peers, selected: selectedAgent } = useMemo(
    () => peerNavigation(serverAgents, selectedAgentId), [serverAgents, selectedAgentId],
  );
  const isDirector = !!director && director.id === selectedAgent?.id;
  const threads = selectedAgent ? agentThreads(selectedAgent,machine) : [];
  const preferred = selectedChatId || (selectedAgent && remembered.current.get(selectedAgent.id));
  const thread = isDirector ? threads.find(t=>t.standing) : threads.find(t=>t.chatId===preferred) || threads[0];
  const activeChatId = thread?.chatId || null;
  const dirChatId = director ? agentThreads(director,machine).find(t=>t.standing)?.chatId : null;
  const activeChatPane = activeChatId ? H.agents.get(activeChatId) || null : null;
  useChatStatusTick(activeChatPane);
  useEffect(() => {
    setChatMenu(null);
    setCreating(false);
    if (!open) { setSurface(null); return; }
    const routed=routeInitialView(requestedTab,hasServer);
    setSideTab(routed.side);
    setDrawer(routed.drawer);
    setSurface(["jobs","plans","all","queue","tasks"].includes(requestedTab||"")?"work":null);
  }, [open,requestedTab,hasServer]);
  useEffect(()=>{
    if (open && director && requestedTab==="overview") {
      setSelectedAgentId(director.id); setSelectedChatId(null);
    }
  },[open,requestedTab,director?.id]);
  // Keep the conversation open when Director creates the first regular agent.
  useEffect(() => {
    if (open && director && !peers.length) setSelectedAgentId(director.id);
  }, [open, director?.id, peers.length]);
  useEffect(()=>{
    if (!open) return;
    const rd=document.getElementById("rd");
    const closeSurfaceOrDrawer=(e:KeyboardEvent)=>{
      if (e.defaultPrevented || e.isComposing || document.body.classList.contains("nav-open")) return false;
      if (e.key!=="Escape" || !(surface || drawer)) return false;
      if (document.querySelector(".dlg-wrap:not([hidden]), .menu.on, .pal[aria-modal=true], .lb.on")) return false;
      e.preventDefault(); e.stopPropagation();
      if (surface) {
        const back=surface==="actions"?"#agent-actions":surface==="changes"?"#agent-changes":surface==="chat"?"#agent-chat-settings":surface==="find"?"#rd #box":"#rd .hf-tab";
        dismiss();
        document.querySelector<HTMLElement>(back)?.focus({preventScroll:true});
      } else setDrawer(null);
      return true;
    };
    const onRdKey=(e:KeyboardEvent)=>{ closeSurfaceOrDrawer(e); };
    const onWinCapture=(e:KeyboardEvent)=>{
      if (e.defaultPrevented || e.isComposing || document.body.classList.contains("nav-open")) return;
      if (!drawer && activeChatId && (e.ctrlKey||e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase()==="f") {
        e.preventDefault(); e.stopPropagation(); setSurface("find");
        return;
      }
      // When focus has fallen back to body, dismiss an open composer pop, pull-down, or sub-page before the document Escape closes Agents.
      if (e.key==="Escape" && !(e.target instanceof Element && rd?.contains(e.target))) {
        if (C.pop) {
          const btn=document.getElementById(C.pop);
          e.preventDefault(); e.stopPropagation(); closePops(); btn?.focus({preventScroll:true});
          return;
        }
        if (closeSurfaceOrDrawer(e)) return;
      }
    };
    rd?.addEventListener("keydown",onRdKey);
    window.addEventListener("keydown",onWinCapture,true);
    return ()=>{
      rd?.removeEventListener("keydown",onRdKey);
      window.removeEventListener("keydown",onWinCapture,true);
    };
  },[open,drawer,surface,activeChatId]);
  useEffect(()=>{
    if (surface!=="actions") return;
    const frame=requestAnimationFrame(()=>moreMenuRef.current?.querySelector<HTMLButtonElement>("button")?.focus({preventScroll:true}));
    return ()=>cancelAnimationFrame(frame);
  },[surface]);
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

      }
      if (tRes.ok) setTasks(tRes.tasks);
      setHubErr(!agRes.ok ? agRes.error || "Could not load agents." : !tRes.ok ? tRes.error || "Could not load jobs." : "");
    } finally {
      if (hubReqRef.current === req) setHubLoading(false);
    }
  };
  const refresh = () => reloadHub(machine,true);
  useEffect(()=>{
    if (!open || !hasServer) return;
    setRoutinesMachine(machine);
    void loadRoutines(machine);
    void reloadHub(machine);
    const update=()=>{ void refresh(); void loadRoutines(machine); };
    const poll=()=>{ if (!document.hidden) update(); };
    const timer=setInterval(poll,30000);
    window.addEventListener("fridae-agents-refresh",update);
    document.addEventListener("visibilitychange",poll);
    return ()=>{ ++hubReqRef.current; clearInterval(timer); window.removeEventListener("fridae-agents-refresh",update); document.removeEventListener("visibilitychange",poll); };
  },[open,hasServer,machine]);
  const [retry,setRetry]=useState(0);
  useEffect(()=>{
    setChatBootErr("");
    if (open && isDirector && !activeChatId) {
      let alive = true;
      void ensureDirectorChat(machine).then(async result => {
        if (!alive) return;
        if (!result.ok || !result.chatId) throw Error(result.error || "Could not open Director chat.");
        setServerAgents(prev => prev.map(a => a.id === director?.id
          ? { ...a, standing_chat_id: result.rawChatId || result.chatId } : a));
        await refresh();
      }).catch(err => { if (alive) setChatBootErr(err.message || "Could not open Director chat."); });
      return () => { alive = false; };
    }
    if (!open || !activeChatId) return;
    const existing=H.agents.get(activeChatId);
    if (existing && (existing.started || existing.busy || existing.tl?.rows.length>1)) return;
    let alive=true;
    void api("/api/open-chat",{id:activeChatId}).then(r=>{
      if (!alive) return;
      if (!r?.ok) throw Error(r?.error || "Could not open this chat.");
      if (r.snapshot) host.hydrateSnapshot(r.agent || activeChatId,r.snapshot);
      again();
    }).catch(err=>{ if (alive) setChatBootErr(err.message || "Could not open this chat."); });
    return ()=>{ alive=false; };
  },[open,activeChatId,retry,isDirector,machine]);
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


  const editorAgent = drawer==="agent-edit" ? selectedAgent : null;
  const editorRequest = useMemo(()=>{
    const onDone=(id?:string)=>{
      if (id && id!==selectedAgent?.id) { setSelectedAgentId(id); setSelectedChatId(null); }
      setDrawer(null);
    };
    if (drawer==="agent-new") return {mode:"create" as const, agent:null, onDone};
    if (editorAgent) return {mode:"edit" as const, agent:editorAgent, onDone};
    return null;
  },[drawer,editorAgent?.id]);
  if (!open) return null;

  const routines=hasServer && snap ? snap.routines : [];
  const selectedTasks=tasksForAgent(tasks,selectedAgent?.id||"",isDirector);
  const selectedPlans=plansForAgent(routines,selectedAgent?.id||"",isDirector);
  const openQueueCount = selectedTasks.filter((t) => t.state === "queued" || isTaskActive(t.state) || t.state === "blocked").length;
  const selStatus = selectedAgent ? deriveAgentStatus(selectedAgent, tasks) : "idle";
  const selPaused = selStatus === "paused";
  const selTripped = selStatus === "circuit_open";

  const selectAgent = (agent: ServerAgent, chatId?: string) => {
    if (selectedAgent && activeChatId) remembered.current.set(selectedAgent.id,activeChatId);
    setSelectedAgentId(agent.id);
    setSelectedChatId(chatId || remembered.current.get(agent.id) || null);
    setChatBootErr("");
    show(null);
  };
  const runBusy = async (fn:()=>Promise<void>)=>{
    if (actionBusy) return;
    setActionBusy(true);
    try { await fn(); } catch (e) { setHubErr(e instanceof Error?e.message:"Could not reach the server."); }
    finally { setActionBusy(false); }
  };
  const handleNewAgentChat=(agent:ServerAgent)=>runBusy(async()=>{
    if (agent.id === director?.id) { selectAgent(agent); return; }
    const result=await createAgentChat(machine,agent.id);
    if (!result.ok || !result.chatId) { setHubErr(result.error || "Could not start chat."); return; }
    selectAgent(agent,result.chatId);
    await refresh();
  });
  const postSelectedAgentAction=(action:string)=>runBusy(async()=>{
    if (!selectedAgent) return;
    const result=await postServerAgent(machine,{action,id:selectedAgent.id});
    if (!result.ok) { setHubErr(result.error || "Could not update agent."); return; }
    await refresh();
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
          setSelectedChatId(owner ? agentThreads(owner, machine).find((c) => c.chatId !== target.chatId)?.chatId || null : null);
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


  const toggleWork=()=>{ setCreating(false); setSurface(surface==="work" ? null : "work"); };
  const title=activeChatPane?.name && activeChatPane.name!=="New chat" ? activeChatPane.name : thread?.label;
  const manageServers=()=>openSetup("computers");
  const pageName=drawer && ({"agent-new":"New agent","agent-edit":"Agent settings",connections:"Connections",skills:"Skills"})[drawer];
  const pull:PullDrawer = !selectedAgent || drawer ? null : surface==="work" ? {
    w:740, h:"fit", lockWidth:true, clip:true, dim:true, dismiss,
    body:<div class="agp-work" role="region" aria-label={selectedAgent.name+" jobs and plans"}>
      <div class="agp-work-top">
        <SlideTabs<SideTab> label="Jobs and plans" value={sideTab} onChange={tab=>{ if(tab!==sideTab){setSideTab(tab);setCreating(false);} }} items={[
          {id:"jobs",domId:"rt-tab-jobs",label:"Jobs",count:openQueueCount,say:openQueueCount+" open jobs"},
          {id:"plans",domId:"rt-tab-plans",label:"Plans",count:selectedPlans.length},
        ]}/>
        <button class="pill sm" disabled={creating} onClick={()=>setCreating(true)}>{I.plusSm} {sideTab==="jobs"?"New job":"New plan"}</button>
      </div>
      <div class="agp-work-scroll" data-fit key={sideTab}><div>
        <AgentWork machine={machine} agent={selectedAgent} tasks={tasks} routines={routines} tab={sideTab}
          includeUnassigned={isDirector} creating={creating} onCreated={()=>setCreating(false)} loading={hubLoading}
          onReload={refresh} onOpenChat={openChatFull} />
      </div></div>
    </div>
  } : surface==="actions" ? {
    w:230,h:"fit",lockWidth:true,dismiss,stay:"#agent-actions",
    body:<div class="top-morph-menu" ref={moreMenuRef} role="menu" aria-label="Agent actions"
      onKeyDown={e=>cycleMenuKey(moreMenuRef.current,e,{onEscape:()=>{dismiss();moreBtnRef.current?.focus();},onTab:dismiss})}>
      {isDirector ? <button role="menuitem" onClick={()=>show("agent-new")}>New agent</button> : <>
      <button role="menuitem" onClick={()=>show("agent-edit")}>Agent settings</button>
      <button role="menuitem" disabled={actionBusy} onClick={()=>void handleNewAgentChat(selectedAgent)}>New chat</button></>}
      <button role="menuitem" onClick={toggleWork}>Jobs and plans</button>
      {!isDirector && <button role="menuitem" disabled={actionBusy} onClick={()=>{dismiss();void postSelectedAgentAction(selPaused?"resume":"pause");}}>{selPaused?"Resume agent":"Pause agent"}</button>}
      {selTripped && <button role="menuitem" onClick={()=>{dismiss();void postSelectedAgentAction("reset_circuit");}}>Reset circuit</button>}
      {activeChatId && <><hr/>
        <button role="menuitem" onClick={()=>setSurface("chat")}>Chat settings</button>
        <button role="menuitem" onClick={()=>setSurface("find")}>Find in chat</button>
        <button role="menuitem" onClick={()=>openChatFull(activeChatId)}>Open in Chat</button>
      </>}
    </div>
  } : surface==="changes" && activeChatId ? {
    w:906,h:"fit",lockWidth:true,clip:true,dim:true,dismiss,stay:"#agent-changes",
    body:<ChangesPanel chat={activeChatId} path={activeChatPane?.project?.path && !isHome(activeChatPane.project.path)?activeChatPane.project.path:""} onClose={dismiss}/>
  } : surface==="find" && activeChatId ? {
    w:540,h:46,dismiss,stay:".scroll-frame",body:<FindBar key={activeChatId} chatId={activeChatId} onClose={dismiss}/>
  } : surface==="chat" && activeChatPane ? {
    w:820,h:"fit",lockWidth:true,dismiss,stay:"#agent-chat-settings",
    body:<div class="agp-chat-settings"><ChatActions key={activeChatId} p={activeChatPane} isDir={!!thread?.standing && isDirector}
      clearing={false} sureClear="" label="" onClear={()=>{dismiss();setChatMenu({kind:"dir-standing",agentId:selectedAgent.id,chatId:activeChatId!,label:title,busy:!!activeChatPane.busy,x:innerWidth/2,y:80,confirmAction:true,acting:false});}}
      onDelete={()=>setChatMenu({kind:"chat",agentId:selectedAgent.id,chatId:activeChatId!,label:title,busy:!!activeChatPane.busy,x:innerWidth/2,y:80,confirmAction:true,acting:false})}
      onFinish={()=>{dismiss();void refresh();}} /></div>
  } : null;

  return (<>
    <AgentSidebar server={activeServer} servers={servers} changeServer={changeServer} manageServers={manageServers}
      agents={peers} director={director} selected={selectedAgent} tasks={tasks} chats={threads} current={activeChatId}
      page={drawer} busy={actionBusy} show={show} select={selectAgent} newChat={handleNewAgentChat}
      context={(e,c)=>{if(selectedAgent && (!c.standing||isDirector)) openChatCtxMenu(e,c.standing?"dir-standing":"chat",selectedAgent.id,c.chatId,c.label,c.busy);}}/>
    <div class="st-main agp-main" id="dir-shell">
      <header class="top agp-topbar" data-drag>
        <button class="agp-root" onClick={()=>show(null)}>Agents</button>
        {selectedAgent && (!drawer || drawer==="agent-edit") && <>
          <span class="st-sep">{Chevron}</span>
          <button id="agent-actions" class="agp-name" ref={moreBtnRef} aria-label={selectedAgent.name+" actions"} title={selectedAgent.name+" actions"}
            aria-haspopup="menu" aria-expanded={surface==="actions"} onClick={()=>drawer ? show(null) : setSurface(surface==="actions"?null:"actions")}>
            {isDirector ? <DirectorMark size={19}/> : <AgentBadge machine={machine} agent={selectedAgent} size="md"/>}<span>{selectedAgent.name}</span>{!drawer && Chevron}
          </button>
        </>}
        {drawer ? <><span class="st-sep">{Chevron}</span><b>{pageName}</b><span class="grow"/><button class="icon" aria-label="Close" onClick={()=>show(null)}>{X}</button></>
          : <>
            {thread && <button id="agent-chat-settings" title={isDirector ? "Director chat settings" : title} onClick={()=>setSurface(surface==="chat"?null:"chat")}>{isDirector ? "Chat settings" : title}</button>}
            <span class="grow"/>
            {activeChatPane && <div class="ps-tools"><ContextTop p={activeChatPane}/>
              <button class="icon" id="agent-changes" aria-label="Show changes" title="Changes and Git" aria-pressed={surface==="changes"}
                onClick={()=>setSurface(surface==="changes"?null:"changes")}>{ChangesIcon}</button></div>}
          </>}
      </header>
      {selectedAgent && !drawer && <PullBar keepTab keep="fridae-agent-head" what="jobs and plans" bar="chathead" onPull={toggleWork} pullOpen={surface==="work"} drawer={pull}>{null}</PullBar>}
      {hubErr && <div class="rt-err-banner dir-banner" role="alert">{hubErr}<button class="icon" aria-label="Dismiss" onClick={()=>setHubErr("")}>{X}</button></div>}
      {drawer ? <div class="agp-page" key={drawer}><div class="st-page">
                {drawer === "connections" && hasServer && (
                  <LazyChunk<IntegrationsTabProps>
                    load={() => import("../agents/IntegrationsTab").then((m) => m.IntegrationsTab)}
                    props={{ machine, agents: peers, serverDefaultId: director?.id, selectedAgentId: isDirector ? null : selectedAgent?.id || null }} />
                )}
                {drawer === "skills" && (
                  <LazyChunk<MarketplaceTabProps>
                    load={() => import("../agents/MarketplaceTab").then((m) => m.MarketplaceTab)}
                    props={{
                      machine,
                      agents: hasServer ? peers : [],
                      onSkillsChanged: () => { if (hasServer) void reloadHub(machine); },
                    }} />
                )}
                {(drawer === "agent-new" || drawer === "agent-edit") && hasServer && (
                  <AgentsTab machine={machine} agents={peers} tasks={tasks} loading={hubLoading}
                    limits={agentLimits} onReload={() => reloadHub(machine)}
                    onOpenChat={openChatFull} editorRequest={editorRequest} />
                )}

      </div></div> : <div class="dir-workspace agp-workspace">
        {chatBootErr ? <div class="agp-empty" role="alert">{chatBootErr}<button class="pill" onClick={()=>setRetry(n=>n+1)}>Retry</button></div> :
        selectedAgent ? <AgentConversation machine={machine} agent={selectedAgent} chatId={activeChatId}
          onNewChat={()=>void handleNewAgentChat(selectedAgent)} onReload={refresh}
          empty={isDirector ? <div class="dir-welcome">
            <h2>What kind of agent do you need?</h2>
            <p>{activeChatId ? "Tell Director what the agent should do and how it should work." : "Opening Director chat…"}</p>
          </div> : undefined}
          avatar={isDirector ? <DirectorMark size={18}/> : <AgentBadge agent={selectedAgent} machine={machine} size="sm"/>}
          onFork={id=>selectAgent(selectedAgent,id)} serverName={activeServer?.name}
          onMachine={servers.length>1 ? ()=>{ const el=document.getElementById("agent-server") as HTMLSelectElement; el?.focus(); el?.showPicker?.(); } : undefined}/>
        : hasServer ? <div class="agp-empty">{AgentIcon}
          {hubLoading ? "Loading agents…" : <><b>Create your first agent</b><p>Give it a personality, start a chat and schedule work.</p><button class="pill main" onClick={()=>show("agent-new")}>New agent</button></>}
        </div> :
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
                          ? "Connecting to your agents."
                          : "Keep agents working on jobs and schedules while this computer sleeps."}
                    </p>
                  </div>

                  {!webMode && (
                    <div class="dir-pair-caps" role="list">
                      <div class="dir-pair-cap" role="listitem">
                        <b>Agents</b>
                        <span>Work across projects</span>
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
                      <button type="button" class="pill sm main" onClick={() => { closeRoutines(); openSetup("remote"); }}>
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
                      <button type="button" class={"pill" + (discoveredHosts.length > 0 ? "" : " main")} onClick={() => { closeRoutines(); openSetup(discoveredHosts.length ? "computers" : "remote"); }}>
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
                        ? "Run fridae headless on any Linux machine or Docker host, then pair over LAN or Tailscale."
                        : "Connects directly over LAN or Tailscale with one-time code or approval."}
                    </p>
                  )}
                </div>
              </div>

        }
      </div>}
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
