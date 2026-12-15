/* Strict headless-Linux-only server discovery.
   Desktop clients (macOS/Windows) NEVER appear as servers — only hosts that explicitly report
   `always_on_capable === true` (or local headless Web UI where `web_mode === true`). */
import { useCallback, useEffect, useMemo, useReducer } from "preact/hooks";
import { api } from "../api";
import { at } from "../remote/route";
import { useStore } from "../store";

export type HeadlessServer = { id: string; name: string; online: boolean };

const isLocalHeadless = (st: any) => st?.web_mode === true || st?.always_on_capable === true;

/* Module-level probe cache for server connections so paired machines
   are probed once per online session (retrying non-definitive failures after 15s) and
   updated reactively across all consumers. */
type ProbeEntry = { capable: boolean; definitive: boolean; at: number };
const PROBE_RETRY_MS = 15_000;
const probeCache = new Map<string, ProbeEntry>();
const probeInFlight = new Set<string>();
const probeSubs = new Set<() => void>();

const notifyProbeSubs = () => probeSubs.forEach((fn) => fn());

async function probeMachine(id: string): Promise<void> {
  if (!id || probeInFlight.has(id)) return;
  probeInFlight.add(id);
  notifyProbeSubs();
  try {
    const st = await api(at(id, "/api/status"));
    /* Distinguish a real HTTP status response from null/offline/proxy error replies so transient
       failures are retried after PROBE_RETRY_MS instead of being cached for the whole session. */
    const isRealStatus = !!st && typeof st === "object" && st.ok !== false && !st.offline && !(typeof st.error === "string" && st.error);
    if (isRealStatus) {
      /* STRICT check: only `always_on_capable === true` qualifies as a headless Linux server. */
      const capable = st.always_on_capable === true;
      probeCache.set(id, { capable, definitive: true, at: Date.now() });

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

  const localHeadless = isLocalHeadless(status);
  const localName = (status && typeof status.here === "string" && status.here) || here || "This server";

  useEffect(() => {
    const sub = () => bump(0);
    probeSubs.add(sub);
    return () => { probeSubs.delete(sub); };
  }, []);

  const onlineKey = useMemo(
    () => machines.filter((m) => m.online).map((m) => m.id).sort().join("|"),
    [machines]
  );

  useEffect(() => {
    if (localHeadless) return;
    const onlineIds = new Set(machines.filter((m) => m.online).map((m) => m.id));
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
    for (const m of machines) {
      if (!m.online) continue;
      probeCache.delete(m.id);
      void probeMachine(m.id);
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
  return { servers, primary: servers[0] || null, loading, refresh };
}

export function extractSnapshotEvents(snap: any): any[] {
  if (Array.isArray(snap)) return snap;
  return snap && Array.isArray(snap.events) ? snap.events : [];
}
