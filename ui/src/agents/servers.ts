/* Strict headless-Linux-only server discovery & Director chat helpers.
   Desktop clients (macOS/Windows) NEVER appear as servers — only hosts that explicitly report
   `always_on_capable === true` (or local headless Web UI where `web_mode === true`). */
import { useCallback, useEffect, useMemo, useReducer } from "preact/hooks";
import { api, reqId } from "../api";
import { host } from "../host";
import { at, bare } from "../remote/route";
import { store, useStore } from "../store";
import { closeRoutines, closeSetup, closeUsage } from "../windows";
import {
  AGENT_PRESETS,
  loadServerAgents,
  postServerAgent,
  qualifyId,
  type ServerAgent,
} from "./agents";

export type HeadlessServer = {
  id: string;
  name: string;
  online: boolean;
};

/* Whether 24/7 autonomous server agent UI (Agents dock button, Director, /director, @director,
   paired-server polling) is enabled. Headless builds always include it; Desktop includes it only
   when the user opted in during setup or in Settings › Computers & Tools. */
export function isAutonomousAgentsEnabled(status?: any): boolean {
  const st = status ?? store.get().status;
  if (!st || typeof st !== "object") return false;
  if (st.web_mode === true || st.always_on_capable === true) return true;
  if (typeof st.autonomous_agents === "boolean") return st.autonomous_agents;
  return false;
}

export function useAutonomousAgentsEnabled(): boolean {
  return useStore((s) => isAutonomousAgentsEnabled(s.status));
}

/* Synchronous lookup for non-React callers (e.g. composer `@director` dispatch). */
export function getPrimaryHeadlessServer(): HeadlessServer | null {
  const s = store.get();
  if (!isAutonomousAgentsEnabled(s.status)) return null;
  if (s.status?.web_mode === true || s.status?.always_on_capable === true) {
    return { id: "", name: s.status.here || "This server", online: true };
  }
  const hit = s.machines.find((m) => m.online && probeCache.get(m.id)?.capable === true);
  return hit ? { id: hit.id, name: hit.name, online: true } : null;
}

/* Module-level probe cache shared by DirectorRow and RoutinesWindow so paired machines
   are probed once per online session (retrying non-definitive failures after 15s) and
   updated reactively across all consumers. */
type ProbeEntry = { capable: boolean; definitive: boolean; at: number };
const PROBE_RETRY_MS = 15_000;
const probeCache = new Map<string, ProbeEntry>();
const probeInFlight = new Set<string>();
const probeSubs = new Set<() => void>();

/* Registry mapping qualified server-agent chat IDs -> serverId/owner so the sidebar,
   Earlier list, settings, and Agents view know immediately which chats belong to server agents. */
const directorChatServer = new Map<string, string>();
const agentChatServer = new Map<string, string>();

export function registerAgentChatId(serverId: string, rawOrQualifiedId?: string | null) {
  if (!rawOrQualifiedId) return;
  const clean = qualifyId(serverId, bare(rawOrQualifiedId));
  if (!clean) return;
  agentChatServer.set(clean, serverId);
  const cur = store.get().agentChatIds;
  if (!cur.includes(clean)) {
    store.set({ agentChatIds: [...cur, clean] });
  }
}

export function registerAgentChatIds(serverId: string, rawOrQualifiedIds: Array<string | null | undefined>) {
  const next = new Set(store.get().agentChatIds);
  let added = false;
  for (const raw of rawOrQualifiedIds) {
    if (!raw) continue;
    const clean = qualifyId(serverId, bare(raw));
    if (!clean) continue;
    agentChatServer.set(clean, serverId);
    if (!next.has(clean)) {
      next.add(clean);
      added = true;
    }
  }
  if (added) {
    store.set({ agentChatIds: [...next] });
  }
}

export function isAgentChatId(chatId?: string | null): boolean {
  if (!chatId) return false;
  if (agentChatServer.has(chatId)) return true;
  return store.get().agentChatIds.includes(chatId);
}

export function syncServerAgentChatIds(serverId: string, agents: ServerAgent[]) {
  if (!Array.isArray(agents) || !agents.length) return;
  const dir = findDirectorAgent(agents);
  if (dir) {
    const rawDir = dir.standing_chat_id || dir.chat_id || dir.last_chat_id || "";
    if (rawDir) registerDirectorChatId(serverId, rawDir);
  }
  const allIds: string[] = [];
  for (const ag of agents) {
    if (ag.standing_chat_id) allIds.push(ag.standing_chat_id);
    if (ag.chat_id) allIds.push(ag.chat_id);
    if (ag.last_chat_id) allIds.push(ag.last_chat_id);
    if (Array.isArray(ag.chat_ids)) allIds.push(...ag.chat_ids);
    if (Array.isArray(ag.chats)) {
      for (const c of ag.chats) if (c?.id) allIds.push(c.id);
    }
  }
  registerAgentChatIds(serverId, allIds);
}

export function registerDirectorChatId(serverId: string, qualifiedChatId?: string | null) {
  if (!qualifiedChatId) return;
  const clean = qualifyId(serverId, bare(qualifiedChatId));
  if (!clean) return;
  directorChatServer.set(clean, serverId);
  const cur = store.get().directorChatIds;
  if (!cur.includes(clean)) {
    store.set({ directorChatIds: [...cur, clean] });
  }
  registerAgentChatId(serverId, clean);
}

export function isDirectorChatId(chatId?: string | null): boolean {
  if (!chatId) return false;
  if (directorChatServer.has(chatId)) return true;
  return store.get().directorChatIds.includes(chatId);
}

export function directorForChat(chatId?: string | null): string | null {
  if (!chatId) return null;
  return directorChatServer.get(chatId) ?? null;
}

function notifyProbeSubs() {
  probeSubs.forEach((fn) => fn());
}

async function probeMachine(id: string): Promise<void> {
  if (!id || probeInFlight.has(id)) return;
  probeInFlight.add(id);
  notifyProbeSubs();
  try {
    const st = await api(at(id, "/api/status"));
    /* Distinguish a real HTTP status response from null/offline/proxy error replies so transient
       failures are retried after PROBE_RETRY_MS instead of being cached for the whole session. */
    const isRealStatus =
      !!st &&
      typeof st === "object" &&
      st.ok !== false &&
      !st.offline &&
      !(typeof st.error === "string" && st.error);
    if (isRealStatus) {
      /* STRICT check: only `always_on_capable === true` qualifies as a headless Linux server. */
      const capable = st.always_on_capable === true;
      probeCache.set(id, { capable, definitive: true, at: Date.now() });
      if (capable) {
        void loadServerAgents(id).then((agRes) => {
          if (agRes.ok) syncServerAgentChatIds(id, agRes.agents);
        });
      }
    } else {
      probeCache.set(id, { capable: false, definitive: false, at: Date.now() });
    }
  } catch {
    probeCache.set(id, { capable: false, definitive: false, at: Date.now() });
  } finally {
    probeInFlight.delete(id);
    notifyProbeSubs();
  }
}

export function useHeadlessServers(): {
  servers: HeadlessServer[];
  primary: HeadlessServer | null;
  loading: boolean;
  refresh: () => void;
} {
  const status = useStore((s) => s.status);
  const here = useStore((s) => s.here);
  const machines = useStore((s) => s.machines);
  const [ver, bump] = useReducer((n: number) => n + 1, 0);

  const enabled = isAutonomousAgentsEnabled(status);
  const localHeadless = status?.web_mode === true || status?.always_on_capable === true;
  const localName = (status && typeof status.here === "string" && status.here) || here || "This server";

  useEffect(() => {
    const sub = () => bump(0);
    probeSubs.add(sub);
    return () => {
      probeSubs.delete(sub);
    };
  }, []);

  const onlineKey = useMemo(
    () => machines.filter((m) => m.online).map((m) => m.id).sort().join("|"),
    [machines]
  );

  useEffect(() => {
    if (!enabled || !localHeadless) return;
    let alive = true;
    void loadServerAgents("").then((agRes) => {
      if (alive && agRes.ok) syncServerAgentChatIds("", agRes.agents);
    });
    return () => { alive = false; };
  }, [enabled, localHeadless]);

  useEffect(() => {
    if (!enabled || localHeadless) return;
    const onlineIds = new Set(machines.filter((m) => m.online).map((m) => m.id));
    /* Drop cached entries for machines that went offline or were unpaired so they re-probe when back. */
    for (const cachedId of [...probeCache.keys()]) {
      if (!onlineIds.has(cachedId)) probeCache.delete(cachedId);
    }
    const now = Date.now();
    let nextRetryIn: number | null = null;
    for (const id of onlineIds) {
      if (probeInFlight.has(id)) continue;
      const entry = probeCache.get(id);
      if (!entry) {
        void probeMachine(id);
      } else if (!entry.definitive) {
        const elapsed = now - entry.at;
        if (elapsed >= PROBE_RETRY_MS) {
          void probeMachine(id);
        } else {
          const remaining = Math.max(100, PROBE_RETRY_MS - elapsed);
          nextRetryIn = nextRetryIn === null ? remaining : Math.min(nextRetryIn, remaining);
        }
      }
    }
    if (nextRetryIn !== null) {
      const timer = setTimeout(() => bump(0), nextRetryIn);
      return () => clearTimeout(timer);
    }
  }, [enabled, localHeadless, onlineKey, ver]);

  const refresh = useCallback(() => {
    if (!enabled || localHeadless) return;
    const onlineIds = machines.filter((m) => m.online).map((m) => m.id);
    for (const id of onlineIds) {
      probeCache.delete(id);
      void probeMachine(id);
    }
    notifyProbeSubs();
  }, [enabled, localHeadless, onlineKey]);

  if (!enabled) {
    return { servers: [], primary: null, loading: false, refresh };
  }

  if (localHeadless) {
    const srv: HeadlessServer = { id: "", name: localName, online: true };
    return { servers: [srv], primary: srv, loading: false, refresh };
  }

  const onlineMachines = machines.filter((m) => m.online);
  const servers: HeadlessServer[] = onlineMachines
    .filter((m) => probeCache.get(m.id)?.capable === true)
    .map((m) => ({ id: m.id, name: m.name, online: true }));
  const loading = onlineMachines.some((m) => probeInFlight.has(m.id));

  return {
    servers,
    primary: servers[0] || null,
    loading,
    refresh,
  };
}

export function extractSnapshotEvents(snap: any): any[] {
  if (Array.isArray(snap)) return snap;
  if (snap && Array.isArray(snap.events)) return snap.events;
  return [];
}

/* Identify the Director agent using exact case-insensitive matching so specialist bots
   like "Art Director" are never misclassified as the permanent single-thread Director. */
export function findDirectorAgent(agents: ServerAgent[]): ServerAgent | null {
  if (!agents.length) return null;
  return agents.find((a) => (a.name || "").trim().toLowerCase() === "director") || null;
}

const directorChatCache: Record<string, { rawChatId: string; chatId: string; agent?: ServerAgent }> = {};

export async function ensureDirectorChat(
  serverId: string
): Promise<{ ok: boolean; rawChatId?: string; chatId?: string; agent?: ServerAgent; snapshot?: any[]; snapshotAi?: string; error?: string }> {
  /* 1. Fast path: server-side `director_chat` action creates/returns Director + its standing chat. */
  const direct = await postServerAgent(serverId, { action: "director_chat" });
  const directRaw =
    direct.ok
      ? direct.chat_id || direct.agent?.standing_chat_id || direct.agent?.chat_id || direct.agent?.last_chat_id || ""
      : "";
  if (direct.ok && directRaw) {
    const cleanRaw = bare(directRaw);
    const chatId = qualifyId(serverId, cleanRaw);
    registerDirectorChatId(serverId, chatId);
    directorChatCache[serverId] = { rawChatId: cleanRaw, chatId, agent: direct.agent };
    const rawSnap = (direct as any).snapshot;
    return {
      ok: true,
      rawChatId: cleanRaw,
      chatId,
      agent: direct.agent,
      snapshot: extractSnapshotEvents(rawSnap),
      snapshotAi: typeof rawSnap?.ai === "string" ? rawSnap.ai : undefined,
    };
  }

  /* 2. Graceful fallback: find existing Director (or create one) and call `chat_open`. */
  const listRes = await loadServerAgents(serverId);
  let target = listRes.ok ? findDirectorAgent(listRes.agents) : null;

  if (!target) {
    const preset = AGENT_PRESETS[0];
    const created = await postServerAgent(serverId, {
      action: "create",
      name: "Director",
      role_summary: preset.role_summary,
      system_prompt: preset.system_prompt,
      ai: null,
      model: null,
      effort: null,
      full_auto: true,
      projects: [],
      skills: [],
      worktree_mode: preset.worktree_mode,
      concurrency: preset.concurrency,
      daily_token_cap: preset.daily_token_cap,
      max_run_minutes: preset.max_run_minutes,
      max_consecutive_failures: preset.max_consecutive_failures,
    });
    if (!created.ok || !created.agent) {
      return { ok: false, error: created.error || direct.error || "Could not initialize Director on this server." };
    }
    target = created.agent;
  }

  const opened = await postServerAgent(serverId, { action: "chat_open", id: target.id });
  if (!opened.ok) {
    return { ok: false, error: opened.error || "Could not open Director chat." };
  }
  const rawChatId =
    opened.chat_id || opened.agent?.standing_chat_id || target.standing_chat_id || target.chat_id || target.last_chat_id || "";

  if (!rawChatId) {
    return { ok: false, error: opened.error || direct.error || "Could not open Director chat." };
  }

  const cleanRaw = bare(rawChatId);
  const chatId = qualifyId(serverId, cleanRaw);
  registerDirectorChatId(serverId, chatId);
  directorChatCache[serverId] = { rawChatId: cleanRaw, chatId, agent: opened.agent || target };
  return {
    ok: true,
    rawChatId: cleanRaw,
    chatId,
    agent: opened.agent || target,
    snapshot: extractSnapshotEvents((opened as any).snapshot),
  };
}

export async function openDirectorChat(
  serverId: string
): Promise<{ ok: boolean; chat_id?: string; agent?: ServerAgent; error?: string }> {
  const res = await ensureDirectorChat(serverId);
  if (!res.ok || !res.chatId) {
    return { ok: false, error: res.error || "Could not open Director chat." };
  }
  if (res.snapshot && res.snapshot.length) {
    host.hydrateSnapshot(res.chatId, res.snapshot);
  }
  closeSetup();
  closeUsage();
  closeRoutines();
  host.openChatById(res.chatId);
  window.dispatchEvent(new CustomEvent("fridae-agents-refresh"));
  return { ok: true, chat_id: res.chatId, agent: res.agent };
}

export async function clearDirectorChat(
  serverId: string
): Promise<{ ok: boolean; chatId?: string; agent?: ServerAgent; error?: string }> {
  delete directorChatCache[serverId];
  const r = await postServerAgent(serverId, { action: "director_clear" });
  if (!r.ok) return { ok: false, error: r.error || "Could not clear Director conversation." };
  const rawId = r.chat_id || r.agent?.standing_chat_id || "";
  const chatId = rawId ? qualifyId(serverId, bare(rawId)) : undefined;
  if (chatId) {
    registerDirectorChatId(serverId, chatId);
    directorChatCache[serverId] = { rawChatId: bare(rawId), chatId, agent: r.agent };
  }
  window.dispatchEvent(new CustomEvent("fridae-agents-refresh"));
  return { ok: true, chatId, agent: r.agent };
}

export async function createAgentChat(
  serverId: string,
  agentId: string,
  title?: string
): Promise<{ ok: boolean; rawChatId?: string; chatId?: string; agent?: ServerAgent; snapshot?: any[]; error?: string }> {
  const payload: Record<string, any> = { action: "chat_new", id: agentId };
  if (title && title.trim()) payload.title = title.trim();
  const r = await postServerAgent(serverId, payload);
  const raw = r.ok ? r.chat_id || "" : "";
  if (!r.ok || !raw) {
    return { ok: false, error: r.error || "Could not create chat for agent." };
  }
  const cleanRaw = bare(raw);
  const chatId = qualifyId(serverId, cleanRaw);
  registerAgentChatId(serverId, chatId);
  const snapshot = extractSnapshotEvents((r as any).snapshot);
  if (snapshot.length) host.hydrateSnapshot(chatId, snapshot);
  window.dispatchEvent(new CustomEvent("fridae-agents-refresh"));
  return { ok: true, rawChatId: cleanRaw, chatId, agent: r.agent, snapshot };
}

export async function sendToDirector(
  serverId: string,
  text: string,
  navigate = true,
  steer?: boolean
): Promise<{ ok: boolean; chat_id?: string; agent?: ServerAgent; error?: string }> {
  const trimmed = text.trim();
  if (!trimmed) return { ok: false, error: "Enter a message for Director." };
  let target = directorChatCache[serverId];
  if (!target) {
    const res = await ensureDirectorChat(serverId);
    if (!res.ok || !res.rawChatId || !res.chatId) {
      return { ok: false, error: res.error || "Could not reach Director." };
    }
    target = { rawChatId: res.rawChatId, chatId: res.chatId, agent: res.agent };
  }
  const sendWith = async (t: { rawChatId: string; chatId: string; agent?: ServerAgent }) =>
    api(at(serverId, "/api/send"), {
      agent: t.rawChatId,
      text: trimmed,
      full: t.agent ? t.agent.full_auto !== false : true,
      ...(steer !== undefined ? { steer } : {}),
      ...(t.agent?.model ? { model: t.agent.model } : {}),
      ...(t.agent?.effort ? { effort: t.agent.effort } : {}),
      attachments: [],
      client_request_id: reqId(),
    });
  try {
    let sent = await sendWith(target);
    if (!sent || sent.ok === false) {
      delete directorChatCache[serverId];
      const fresh = await ensureDirectorChat(serverId);
      if (!fresh.ok || !fresh.rawChatId || !fresh.chatId) {
        return { ok: false, error: (sent && sent.error) || fresh.error || "Could not send message to Director." };
      }
      target = { rawChatId: fresh.rawChatId, chatId: fresh.chatId, agent: fresh.agent };
      sent = await sendWith(target);
      if (!sent || sent.ok === false) {
        return { ok: false, error: (sent && sent.error) || "Could not send message to Director." };
      }
    }
  } catch {
    return { ok: false, error: "Could not reach server." };
  }
  if (navigate) {
    closeSetup();
    closeUsage();
    closeRoutines();
    host.openChatById(target.chatId);
  }
  window.dispatchEvent(new CustomEvent("fridae-agents-refresh"));
  return { ok: true, chat_id: target.chatId, agent: target.agent };
}
