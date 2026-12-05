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

/* Synchronous lookup for non-React callers (e.g. composer `@director` dispatch). */
export function getPrimaryHeadlessServer(): HeadlessServer | null {
  const s = store.get();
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

/* Registry mapping qualified standing Director chat IDs -> serverId so the sidebar, header,
   and menu know immediately which chat IDs are protected standing Director threads. */
const directorChatServer = new Map<string, string>();

export function registerDirectorChatId(serverId: string, qualifiedChatId?: string | null) {
  if (!qualifiedChatId) return;
  const clean = qualifyId(serverId, bare(qualifiedChatId));
  if (!clean) return;
  directorChatServer.set(clean, serverId);
  const cur = store.get().directorChatIds;
  if (!cur.includes(clean)) {
    store.set({ directorChatIds: [...cur, clean] });
  }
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
      probeCache.set(id, { capable: st.always_on_capable === true, definitive: true, at: Date.now() });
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
    if (localHeadless) return;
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
  }, [localHeadless, onlineKey, ver]);

  const refresh = useCallback(() => {
    if (localHeadless) return;
    const onlineIds = machines.filter((m) => m.online).map((m) => m.id);
    for (const id of onlineIds) {
      probeCache.delete(id);
      void probeMachine(id);
    }
    notifyProbeSubs();
  }, [localHeadless, onlineKey]);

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
  const r = await postServerAgent(serverId, { action: "director_clear" });
  if (!r.ok) return { ok: false, error: r.error || "Could not clear Director conversation." };
  const rawId = r.chat_id || r.agent?.standing_chat_id || "";
  const chatId = rawId ? qualifyId(serverId, bare(rawId)) : undefined;
  if (chatId) registerDirectorChatId(serverId, chatId);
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
  const snapshot = extractSnapshotEvents((r as any).snapshot);
  if (snapshot.length) host.hydrateSnapshot(chatId, snapshot);
  window.dispatchEvent(new CustomEvent("fridae-agents-refresh"));
  return { ok: true, rawChatId: cleanRaw, chatId, agent: r.agent, snapshot };
}

export async function sendToDirector(
  serverId: string,
  text: string,
  navigate = true
): Promise<{ ok: boolean; chat_id?: string; agent?: ServerAgent; error?: string }> {
  const trimmed = text.trim();
  if (!trimmed) return { ok: false, error: "Enter a message for Director." };
  const res = await ensureDirectorChat(serverId);
  if (!res.ok || !res.rawChatId || !res.chatId) {
    return { ok: false, error: res.error || "Could not reach Director." };
  }
  try {
    const sent = await api(at(serverId, "/api/send"), {
      agent: res.rawChatId,
      text: trimmed,
      full: res.agent ? res.agent.full_auto !== false : true,
      ...(res.agent?.model ? { model: res.agent.model } : {}),
      ...(res.agent?.effort ? { effort: res.agent.effort } : {}),
      attachments: [],
      client_request_id: reqId(),
    });
    if (!sent || sent.ok === false) {
      return { ok: false, error: (sent && sent.error) || "Could not send message to Director." };
    }
  } catch {
    return { ok: false, error: "Could not reach server." };
  }
  if (navigate) {
    closeSetup();
    closeUsage();
    closeRoutines();
    host.openChatById(res.chatId);
  }
  window.dispatchEvent(new CustomEvent("fridae-agents-refresh"));
  return { ok: true, chat_id: res.chatId, agent: res.agent };
}
