/* Surface 1: Director pinned at the top of the regular sidebar whenever a headless Linux server
   is available (either local Web UI or a paired 24/7 Linux server like dockert1).
   Hidden automatically on standalone Desktop with no paired headless server. */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { at } from "../remote/route";
import { useStore } from "../store";
import { openRoutines } from "../windows";
import {
  isTaskActive,
  loadServerAgents,
  loadTasks,
  qualifyId,
  type ServerAgent,
  type TaskItem,
} from "../agents/agents";
import {
  findDirectorAgent,
  openDirectorChat,
  registerDirectorChatId,
  useHeadlessServers,
} from "../agents/servers";
import { openDirectorMenu } from "./ProjectMenu";

type DirectorSummary = {
  agents: ServerAgent[];
  tasks: TaskItem[];
  plans: number;
};

export function DirectorRow() {
  const { primary } = useHeadlessServers();
  const nav = useStore((s) => s.nav);
  const routinesOpen = useStore((s) => s.routinesOpen);
  const usageOpen = useStore((s) => s.usageOpen);
  const settingsOpen = useStore((s) => s.settings.open);
  const chats = useStore((s) => s.chats);

  const [summary, setSummary] = useState<DirectorSummary>({ agents: [], tasks: [], plans: 0 });
  const [lastChatId, setLastChatId] = useState<string>("");
  const [opening, setOpening] = useState(false);
  const reqRef = useRef(0);

  const serverId = primary ? primary.id : null;

  useEffect(() => {
    if (serverId === null) {
      setSummary({ agents: [], tasks: [], plans: 0 });
      setLastChatId("");
      return;
    }
    let alive = true;
    const load = async () => {
      const req = ++reqRef.current;
      const [agRes, tqRes, rtRes] = await Promise.all([
        loadServerAgents(serverId),
        loadTasks(serverId),
        api(at(serverId, "/api/routines")).catch(() => null),
      ]);
      if (!alive || req !== reqRef.current) return;
      const agents = agRes.ok ? agRes.agents : [];
      const dir = findDirectorAgent(agents);
      const rawDirChat = dir?.standing_chat_id || dir?.chat_id || dir?.last_chat_id || "";
      if (rawDirChat) registerDirectorChatId(serverId, qualifyId(serverId, rawDirChat));
      const tasks = tqRes.ok ? tqRes.tasks : [];
      const plans =
        rtRes && rtRes.ok && Array.isArray(rtRes.routines)
          ? rtRes.routines.filter((r: any) => r && r.enabled !== false).length
          : 0;
      setSummary({ agents, tasks, plans });
    };

    void load();
    const onRefresh = () => { void load(); };
    window.addEventListener("fridae-agents-refresh", onRefresh);
    const timer = setInterval(() => {
      if (!document.hidden) void load();
    }, 30_000);
    return () => {
      alive = false;
      reqRef.current += 1;
      window.removeEventListener("fridae-agents-refresh", onRefresh);
      clearInterval(timer);
    };
  }, [serverId]);

  if (!primary) return null;

  const director = findDirectorAgent(summary.agents);
  const rawStanding =
    director?.standing_chat_id || director?.chat_id || director?.last_chat_id || "";
  const standingChatId = rawStanding ? qualifyId(primary.id, rawStanding) : lastChatId;

  const isOn =
    !!standingChatId &&
    nav.view === "chat" &&
    nav.chat === standingChatId &&
    !routinesOpen &&
    !usageOpen &&
    !settingsOpen;

  const runningJobs = summary.tasks.filter((t) => isTaskActive(t.state)).length;
  const directorChatBusy =
    !!standingChatId && chats.some((c) => c.id === standingChatId && c.busy);
  const isBusy = runningJobs > 0 || directorChatBusy;

  const botCount = director
    ? summary.agents.filter((a) => a.id !== director.id).length
    : summary.agents.length;

  const parts: string[] = [];
  if (botCount > 0) parts.push(`${botCount} bot${botCount === 1 ? "" : "s"}`);
  if (runningJobs > 0) parts.push(`${runningJobs} running`);
  if (summary.plans > 0) parts.push(`${summary.plans} plan${summary.plans === 1 ? "" : "s"}`);
  const subtitle = parts.length > 0 ? parts.join(" · ") : "Always-on · click to talk";

  const title = director?.name || "Director";
  const serverTag = primary.id ? primary.name : "24/7";

  const handleOpenChat = async () => {
    if (opening) return;
    setOpening(true);
    try {
      const res = await openDirectorChat(primary.id);
      if (res.ok && res.chat_id) setLastChatId(res.chat_id);
    } finally {
      setOpening(false);
    }
  };

  return (
    <div
      class={"dir-pin" + (isOn ? " on" : "")}
      id="dir-pin"
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
        openDirectorMenu(primary.id, standingChatId || "", { x: e.clientX, y: e.clientY });
      }}
    >
      <button
        type="button"
        class="dir-pin-main"
        disabled={opening}
        aria-current={isOn ? "page" : undefined}
        title={`Open ${title}'s live chat on ${primary.name}`}
        onClick={() => void handleOpenChat()}
      >
        <span class="dir-pin-top">
          <span class={"dot-live" + (isBusy ? " busy" : "")} aria-hidden="true"></span>
          <b class="dir-pin-name">{title}</b>
          <span class="dir-pin-srv">{serverTag}</span>
        </span>
        <span class="dir-pin-sub">{subtitle}</span>
      </button>
      <button
        type="button"
        class="dir-pin-hub"
        aria-label="Open Agent Panel"
        title="Open Agent Panel — agents, chats, jobs, plans & memory"
        onClick={(e) => {
          e.stopPropagation();
          openRoutines("overview");
        }}
      >
        <svg
          width="14"
          height="14"
          viewBox="0 0 16 16"
          fill="none"
          stroke="currentColor"
          stroke-width="1.5"
          stroke-linecap="round"
          stroke-linejoin="round"
          aria-hidden="true"
        >
          <rect x="2.2" y="2.2" width="4.6" height="4.6" rx="1" />
          <rect x="9.2" y="2.2" width="4.6" height="4.6" rx="1" />
          <rect x="2.2" y="9.2" width="4.6" height="4.6" rx="1" />
          <rect x="9.2" y="9.2" width="4.6" height="4.6" rx="1" />
        </svg>
      </button>
    </div>
  );
}
