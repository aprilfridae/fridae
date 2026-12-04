/* Flagship Director Workspace (#rd): Single persistent Director conversation on the left, calm side panel
   (Bots, Jobs, Plans, Unified Memory) on the right, and slide-over drawers for Connections, Skills, and 3D Map. */
import type { JSX, ComponentType } from "preact";
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { aiName } from "../ai";
import { host } from "../host";
import { H } from "../chat/host";
import { tlOf, useTick, type Timeline as Tl } from "../chat/chatStore";
import { RowBody } from "../chat/Rows";
import { store, useAgain, useStore } from "../store";
import { closeRoutines, openSetup } from "../windows";
import { AgentsTab, TaskQueueTab } from "../agents/AgentsHub";
import type { IntegrationsTabProps } from "../agents/IntegrationsTab";
import type { MarketplaceTabProps } from "../agents/MarketplaceTab";
import {
  deriveAgentStatus,
  isTaskActive,
  loadServerAgents,
  loadTasks,
  type ServerAgent,
  type ServerAgentLimits,
  type TaskItem,
} from "../agents/agents";
import {
  ensureDirectorChat,
  findDirectorAgent,
  sendToDirector,
  useHeadlessServers,
} from "../agents/servers";
import { at, bare } from "../remote/route";
import { loadRoutines, setRoutinesMachine } from "./routines";
import { MemoryPanel } from "./MemoryPanel";
import { PlansPanel } from "./PlansPanel";
import { ovMode, setMode as setOvMode } from "../overview/mode";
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

type SideTab = "bots" | "jobs" | "plans" | "memory";
type Drawer = "connections" | "skills" | "map" | null;

function routeInitialView(raw: string | null | undefined, hasServer: boolean): { side: SideTab; drawer: Drawer } {
  if (raw === "map") return { side: hasServer ? "bots" : "memory", drawer: "map" };
  if (raw === "skills" || raw === "marketplace") return { side: hasServer ? "bots" : "memory", drawer: "skills" };
  if (raw === "connections" || raw === "integrations") return { side: hasServer ? "bots" : "memory", drawer: hasServer ? "connections" : null };
  if (raw === "jobs" || raw === "queue") return { side: hasServer ? "jobs" : "memory", drawer: null };
  if (raw === "plans" || raw === "all") return { side: hasServer ? "plans" : "memory", drawer: null };
  if (raw === "memory") return { side: "memory", drawer: null };
  return { side: hasServer ? "bots" : "memory", drawer: null };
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
  map: svg(<><circle cx="4" cy="4" r="2" /><circle cx="12" cy="5" r="2" /><circle cx="7" cy="12" r="2" /><path d="M5.7 5l4.5.2M5 5.8l1.4 4.4M11 6.8l-2.8 3.6" /></>),
  chat: svg(<path d="M2.5 4A1.5 1.5 0 0 1 4 2.5h8A1.5 1.5 0 0 1 13.5 4v5.5A1.5 1.5 0 0 1 12 11H7l-3 2.5V11a1.5 1.5 0 0 1-1.5-1.5z" />),
  close: svg(<path d="M4 4l8 8M12 4l-8 8" />),
};

export function RoutinesWindow() {
  useTick();
  const again = useAgain();
  const open = useStore((s) => s.routinesOpen);
  const requestedTab = useStore((s) => s.routinesTab);
  const snap = useStore((s) => s.routines);
  const projects = useStore((s) => s.projects);
  const chats = useStore((s) => s.chats);
  const ais = useStore((s) => s.ais);
  const curProj = useStore((s) => s.curProj);
  const webMode = useStore((s) => !!s.status?.web_mode);
  const mapMode = ovMode.use();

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
  const hubReqRef = useRef(0);

  const [dirChatId, setDirChatId] = useState<string | null>(null);
  const [dirBootErr, setDirBootErr] = useState("");
  const [askText, setAskText] = useState("");
  const [askBusy, setAskBusy] = useState(false);
  const [askErr, setAskErr] = useState("");
  const streamRef = useRef<HTMLDivElement>(null);

  /* Sync requested tab / drawer cleanly on open or command dispatch */
  useEffect(() => {
    if (!open) return;
    const routed = routeInitialView(requestedTab, hasServer);
    setSideTab(routed.side);
    setDrawer(routed.drawer);
  }, [open, requestedTab, hasServer]);

  /* Let graph.ts / kmap.ts see when 3D Map drawer is active */
  useEffect(() => {
    if (!open) return;
    const want = drawer === "map" ? "map" : null;
    if (want === "map" && store.get().routinesTab !== "map") {
      store.set({ routinesTab: "map" });
    } else if (want === null && store.get().routinesTab === "map") {
      store.set({ routinesTab: null });
    }
  }, [open, drawer]);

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
      }
      if (tRes.ok) setTasks(tRes.tasks);
      setHubErr(!agRes.ok && agRes.error ? agRes.error : !tRes.ok && tRes.error ? tRes.error : "");
    } finally {
      if (hubReqRef.current === req && !quiet) setHubLoading(false);
    }
  };

  /* Hydrate Director standing chat & hub data when open on a headless server */
  useEffect(() => {
    setRoutinesMachine(machine);
    if (!open || !hasServer) {
      if (!hasServer) {
        setServerAgents([]);
        setTasks([]);
        setHubErr("");
        setDirChatId(null);
      }
      return;
    }
    let alive = true;
    void loadRoutines(machine);
    void reloadHub(machine);
    void ensureDirectorChat(machine).then(async (res) => {
      if (!alive) return;
      if (!res.ok || !res.chatId) {
        setDirBootErr(res.error || "");
        return;
      }
      setDirBootErr("");
      setDirChatId(res.chatId);
      if (!H.agents.get(res.chatId)) {
        await api("/api/open-chat", { id: res.chatId }).catch(() => null);
        if (alive) again();
      }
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

  /* Subscribe directly to Director's live chat Timeline rows */
  const dirAgent = dirChatId ? H.agents.get(dirChatId) || null : null;
  const dirTl: Tl | null = dirAgent ? tlOf(dirAgent) : null;
  useEffect(() => {
    if (!open || !dirTl) return;
    dirTl.subs.add(again);
    return () => { dirTl.subs.delete(again); };
  }, [open, dirTl, again]);

  /* Keep stream scrolled to latest message as Director replies */
  const rowCount = dirTl ? dirTl.rows.length : 0;
  useEffect(() => {
    const el = streamRef.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [open, dirChatId, rowCount]);

  /* Close open slide-over drawer with Escape */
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

  if (!open) return null;

  const routines = hasServer && snap ? snap.routines : [];
  const director = findDirectorAgent(serverAgents);
  const directorStatus = director ? deriveAgentStatus(director, tasks) : "idle";
  const openQueueCount = tasks.filter((t) => t.state === "queued" || isTaskActive(t.state) || t.state === "blocked").length;
  const runningJobsCount = tasks.filter((t) => isTaskActive(t.state)).length;
  const workingLocalChats = chats.filter((c) => c.busy).length;

  const heroDotClass =
    directorStatus === "circuit_open" ? "is-err"
    : directorStatus === "working" || runningJobsCount > 0 || !!dirAgent?.busy ? "busy"
    : "ok";

  const statusWords = hasServer
    ? (dirAgent?.busy || runningJobsCount > 0 ? "Working" : directorStatus === "circuit_open" ? "Attention needed" : "Listening")
    : serversLoading ? "Checking servers" : "Desktop local";

  const openChat = (chatId?: string | null) => {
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
      const res = await sendToDirector(machine, msg, false);
      if (res.ok) {
        if (!textOverride) setAskText("");
        if (res.chat_id) {
          setDirChatId(res.chat_id);
          if (!H.agents.get(res.chat_id)) {
            await api("/api/open-chat", { id: res.chat_id }).catch(() => null);
            again();
          }
        }
        void reloadHub(machine, true);
      } else {
        setAskErr(res.error || "Could not send message to Director.");
      }
    } finally {
      setAskBusy(false);
    }
  };

  const stopDirector = async () => {
    if (!dirChatId) return;
    await api(at(machine, "/api/stop"), { agent: bare(dirChatId) }).catch(() => null);
  };

  const quickPrompts = [
    "Summarize active bots and open jobs",
    "Watch main for test failures every morning at 9am",
    "Spawn a PR Reviewer bot for this repository",
  ];

  const effectiveSide: SideTab = hasServer ? sideTab : "memory";

  return (
    <div class="dir-shell" id="dir-shell">
      <header class="dir-topbar" data-drag>
        <div class="dir-top-left">
          <span class={"dir-hero-dot " + heroDotClass} aria-hidden="true"></span>
          <h1 class="dir-title">Director</h1>
          <span class="rt-chip-meta">{statusWords}</span>
          {servers.length === 1 && activeServer && (
            <span class="rt-chip-meta is-mono" title={`Running on ${activeServer.name}`}>
              {activeServer.name} · 24/7
            </span>
          )}
          {servers.length > 1 && (
            <select
              class="r-sel dir-srv-sel"
              aria-label="Target always-on server"
              value={machine}
              onChange={(e) => {
                setDirChatId(null);
                setSelectedServerId((e.target as HTMLSelectElement).value);
              }}
            >
              {servers.map((srv) => (
                <option key={srv.id || "local"} value={srv.id}>{srv.name}</option>
              ))}
            </select>
          )}
          {hasServer && (
            <span class="dir-top-stats">
              {serverAgents.length} bot{serverAgents.length === 1 ? "" : "s"} · {openQueueCount} job{openQueueCount === 1 ? "" : "s"} · {routines.length} plan{routines.length === 1 ? "" : "s"}
            </span>
          )}
        </div>

        <div class="dir-top-actions">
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
          <button
            type="button"
            id="rt-tab-map"
            class={"pill sm " + (drawer === "map" ? "main" : "quiet")}
            onClick={() => setDrawer(drawer === "map" ? null : "map")}
          >
            {I.map}<span>3D Map</span>
          </button>
          {hasServer && dirChatId && (
            <button
              type="button"
              id="rt-talk-btn"
              class="pill sm"
              title="Open Director's standing conversation full-screen"
              onClick={() => openChat(dirChatId)}
            >
              {I.chat}<span>Full chat</span>
            </button>
          )}
          <button
            type="button"
            class="pill sm"
            aria-label="Close Director"
            onClick={closeRoutines}
          >
            {I.close}<span>Done</span>
          </button>
        </div>
      </header>

      {hubErr && <div class="rt-err-banner dir-banner" role="alert">{hubErr}</div>}

      <div class="dir-workspace">
        {/* Left pane (~60%): Persistent single Director conversation */}
        <section class="dir-chat-pane" aria-label="Director persistent conversation">
          {hasServer ? (
            <>
              <div class="dir-stream" ref={streamRef}>
                {dirBootErr && <div class="rt-err-banner" role="alert">{dirBootErr}</div>}
                {dirTl && dirTl.rows.length > 0 ? (
                  <div class="dir-rows">
                    {dirTl.rows.map((row) => (
                      <RowBody key={row.id} row={row} />
                    ))}
                  </div>
                ) : (
                  <div class="dir-welcome">
                    <div class="dir-welcome-orb">{I.director}</div>
                    <h2>One continuous conversation across every project</h2>
                    <p>
                      {director
                        ? `${director.ai ? aiName(director.ai) : "Default AI"}${director.model ? ` · ${director.model}` : ""} is standing by on ${activeServer!.name}. Queued tasks, watches, and your memory all flow here.`
                        : `Connected to ${activeServer!.name}. Send a message to wake Director and manage bots, jobs, plans, or unified memory.`}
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
                  aria-label="Message Director"
                  placeholder="Tell Director to remember something, spawn a specialist bot, schedule a watch, or start a job… (Enter to send)"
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
                  {dirAgent?.busy && (
                    <button type="button" class="pill sm" onClick={() => void stopDirector()}>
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
              <h2>Always-on Director runs on your paired Linux server</h2>
              <p>
                {serversLoading
                  ? "Checking paired headless Linux servers…"
                  : webMode
                    ? "Initializing Director session…"
                    : "Locally on Mac, you have " + projects.length + " project" + (projects.length === 1 ? "" : "s") + (workingLocalChats ? ` (${workingLocalChats} active)` : "") + ". Pair a Linux server running fridae-headless for 24/7 autonomous bots, queued jobs, and watches — or manage your unified memory on the right."}
              </p>
              <div class="dir-local-actions">
                <button type="button" class="pill main" onClick={() => { closeRoutines(); openSetup("computers"); }}>
                  Pair Linux server
                </button>
                <button type="button" class="pill" onClick={() => setDrawer("map")}>
                  Open 3D Map
                </button>
              </div>
              {projects.length > 0 && (
                <div class="dir-local-projects">
                  <h3>Projects</h3>
                  <ul class="fold-pills">
                    {projects.slice(0, 14).map((p) => (
                      <li key={p.path}>
                        <button type="button" class="fp" onClick={() => { closeRoutines(); host.showProject(p.path); }}>
                          {p.name}
                        </button>
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </div>
          )}
        </section>

        {/* Right pane (~40%): Calm side panel — Bots, Jobs, Plans, Memory */}
        <aside class="dir-side-pane" aria-label="Director resources and memory">
          <div class="dir-side-tabs" role="tablist" aria-label="Director panels">
            {hasServer && (
              <>
                <button
                  type="button"
                  role="tab"
                  id="rt-tab-overview"
                  aria-selected={effectiveSide === "bots" ? "true" : "false"}
                  class={"dir-side-tab" + (effectiveSide === "bots" ? " on" : "")}
                  onClick={() => setSideTab("bots")}
                >
                  Bots{serverAgents.length ? <small>{serverAgents.length}</small> : null}
                </button>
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
            {hasServer && effectiveSide === "bots" && (
              <AgentsTab
                machine={machine}
                agents={serverAgents}
                tasks={tasks}
                loading={hubLoading}
                limits={agentLimits}
                onReload={() => reloadHub(machine)}
                onOpenChat={openChat}
                onQuickQueueForAgent={(aid) => {
                  setQueueForAgent(aid);
                  setSideTab("jobs");
                }}
              />
            )}
            {hasServer && effectiveSide === "jobs" && (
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
            {hasServer && effectiveSide === "plans" && (
              <PlansPanel
                machine={machine}
                routines={routines}
                projects={projects}
                ais={ais}
                curProj={curProj}
                onOpenChat={openChat}
              />
            )}
            {effectiveSide === "memory" && (
              <MemoryPanel machine={machine} compact />
            )}
          </div>
        </aside>
      </div>

      {/* Slide-over drawers: Connections, Skills, and 3D Map */}
      {drawer && (
        <div
          class="dir-drawer-backdrop"
          onClick={(e) => {
            if (e.target === e.currentTarget) setDrawer(null);
          }}
        >
          <section
            class={"dir-drawer" + (drawer === "map" ? " is-wide" : "")}
            role="dialog"
            aria-modal="true"
            aria-label={drawer === "connections" ? "Connections" : drawer === "skills" ? "Skills marketplace" : "3D Map"}
          >
            <header class="dir-drawer-head">
              <h2>{drawer === "connections" ? "Connections" : drawer === "skills" ? "Skills Marketplace" : "3D Map"}</h2>
              {drawer === "map" && (
                <div class="seg dir-map-toggle" role="tablist" aria-label="Map mode">
                  <button
                    type="button"
                    role="tab"
                    aria-selected={mapMode === "chats" ? "true" : "false"}
                    class={mapMode === "chats" ? "on" : ""}
                    onClick={() => setOvMode("chats")}
                  >
                    Projects &amp; Chats
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={mapMode === "knowledge" ? "true" : "false"}
                    class={mapMode === "knowledge" ? "on" : ""}
                    onClick={() => setOvMode("knowledge")}
                  >
                    Knowledge Graph
                  </button>
                </div>
              )}
              <span class="grow"></span>
              <button type="button" class="pill sm" onClick={() => setDrawer(null)}>Close</button>
            </header>

            <div class={"dir-drawer-body" + (drawer === "map" ? " is-map" : "")}>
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
              {drawer === "map" && (
                <LazyChunk
                  load={async () => {
                    const [ov, g, k] = await Promise.all([
                      import("../overview/Overview"),
                      import("../overview/graph"),
                      import("../overview/Knowledge"),
                    ]);
                    const w = window as any;
                    if (w.fridae) w.fridae.overview = { stats: g.stats, knowledge: k.kstats };
                    return ov.Overview;
                  }}
                  props={{}}
                />
              )}
            </div>
          </section>
        </div>
      )}
    </div>
  );
}
