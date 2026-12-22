/* Strict headless-Linux-only server discovery.
   Desktop clients (macOS/Windows) NEVER appear as servers — only hosts that explicitly report
   `always_on_capable === true` (or local headless Web UI where `web_mode === true`). */
import { useEffect, useMemo, useReducer } from "preact/hooks";
import { api } from "../api";
import { at } from "../remote/route";
import { useStore } from "../store";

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

/** The server this page's always-on things run on, if there is one. */
export function useHeadlessServers(): { primary: { id: string; name: string } | null; loading: boolean } {
  const status = useStore((s) => s.status);
  const here = useStore((s) => s.here);
  const machines = useStore((s) => s.machines);
  const [ver, bump] = useReducer((n: number) => n + 1, 0);

  const localHeadless = status?.web_mode === true || status?.always_on_capable === true;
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

  if (localHeadless) return { primary: { id: "", name: localName }, loading: false };
  const onlineMachines = machines.filter((m) => m.online), capable = onlineMachines.find((m) => probeCache.get(m.id)?.capable);
  return { primary: capable ? { id: capable.id, name: capable.name } : null, loading: onlineMachines.some((m) => probeInFlight.has(m.id)) };
}
