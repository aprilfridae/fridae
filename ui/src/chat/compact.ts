import { api } from "../api";
import { H } from "./host";
import { poke, tlOf } from "./chatStore";

export function tokens(n: number | null | undefined): string {
  if (n == null || !Number.isFinite(n)) return "0";
  if (n < 1000) return String(Math.round(n));
  if (n < 10000) return (n / 1000).toFixed(1).replace(/\.0$/, "") + "k";
  if (n < 999500) return Math.round(n / 1000) + "k";
  return (n / 1000000).toFixed(1).replace(/\.0$/, "") + "m";
}
const whole = (n: number) => Math.round(n).toLocaleString("en-US");

export type Ctx = { used: number; max: number | null; threshold: number | null; cache_until: number | null; at: number };
export function ctxOf(p: any): Ctx | null {
  const c = p?.ctx;
  return c && typeof c.used === "number" && c.used >= 0 ? c : null;
}

export type CacheInfo = { status: "warm" | "expiring" | "cold"; remaining: number; label: string; tip: string };

export function cacheState(c: Ctx | null, nowSecs = Date.now() / 1000): CacheInfo | null {
  if (!c || typeof c.cache_until !== "number" || !Number.isFinite(c.cache_until) || c.cache_until <= 0) return null;
  const rem = Math.round(c.cache_until - nowSecs);
  if (rem <= 0) {
    return { status: "cold", remaining: 0, label: "Cache cold", tip: "Prompt cache expired — the next turn will re-cache conversation history." };
  }
  const mins = Math.floor(rem / 60), secs = rem % 60;
  const clock = mins >= 60 ? `${Math.floor(mins / 60)}h ${mins % 60}m` : rem > 120 ? `${Math.ceil(rem / 60)}m` : mins > 0 ? `${mins}m ${String(secs).padStart(2, "0")}s` : `${secs}s`;
  const expiring = rem <= 60;
  return {
    status: expiring ? "expiring" : "warm",
    remaining: rem,
    label: `Cache ${clock}`,
    tip: expiring
      ? `Prompt cache expires in ${clock} — sending a reply before it cools reuses cached input tokens.`
      : `Prompt cache is warm for ${clock} — follow-up turns reuse cached context at reduced cost.`,
  };
}

export function meterOf(c: Ctx) {
  const max = c.max && c.max > 0 ? c.max : null;
  const pct = max ? Math.round(Math.max(0, Math.min(100, (c.used / max) * 100))) : null;
  const th = c.threshold && c.threshold > 0 ? c.threshold : null;
  const tick = max && th && th < max ? (th / max) * 100 : null;
  const tone = pct === null ? "" : pct >= 90 ? "bad" : pct >= 80 ? "warn" : "";
  const value = max ? `${tokens(c.used)} / ${tokens(max)}` : tokens(c.used);
  const tip = [
    pct !== null ? `Context: ${pct}% used` : `Context: ${tokens(c.used)} tokens used`,
    max ? `${whole(c.used)} of ${whole(max)} tokens` : "",
    th ? `Compacts automatically at about ${tokens(th)} tokens.` : "Context compacts automatically when needed.",
  ].filter(Boolean).join("\n");
  return { pct, tick, tone, value, tip };
}

export const hasTalk = (p: any) => !!p && (!!p.started || tlOf(p).rows.some((r) => r.k === "you" || r.k === "turn"));
export function cannotCompact(p: any): string {
  if (!p || p.draft || !hasTalk(p)) return "Start a conversation before compacting this chat.";
  return p.busy || p.compacting ? "Wait for the reply to finish, then compact." : "";
}

/* `top`: started from the chat's bar (its Compact button), so the bar answers; /compact typed in the box gets its answer there */
export async function compactNow(p: any, top = false): Promise<boolean> {
  const tell = top ? H.sayTop : H.say, why = cannotCompact(p);
  if (why) { tell(why); return false; }
  let r: any;
  try { r = await api("/api/compact", { agent: p.id }); } catch { r = { error: "Could not reach the app." }; }
  if (!r || r.error || r.ok === false) { tell(r?.error || "Could not compact this chat."); return false; }
  return true;
}

export const IDLE_OVER = 200000;
const UNKNOWN_CACHE = 70 * 60;
const idleSetting = () => {
  const s = H.status?.compact_idle;
  return s === "before_cache_expires" || s === "off" ? s : "on_return";
};
const expiresAt = (c: Ctx | null) => (!c || c.used < IDLE_OVER || !c.at ? 0 : c.cache_until || c.at + UNKNOWN_CACHE);

export function idleDue(p: any): boolean {
  if (!p || p.busy || p.compacting || p.lastCompacted || idleSetting() !== "on_return" || H.isHelper(p)) return false;
  const until = expiresAt(ctxOf(p));
  return !!until && Date.now() / 1000 >= until;
}

let timer = 0, timerFor = 0;
export function wakeAtExpiry(p: any) {
  const until = p && !p.busy && !p.lastCompacted && idleSetting() === "on_return" ? expiresAt(ctxOf(p)) : 0;
  const ms = until ? until * 1000 - Date.now() : -1;
  if (ms <= 0) { if (timer) { clearTimeout(timer); timer = timerFor = 0; } return; }
  if (timer && timerFor === until) return;
  if (timer) clearTimeout(timer);
  timerFor = until;
  timer = window.setTimeout(() => { timer = timerFor = 0; poke(); }, Math.min(ms + 250, 2 ** 31 - 1));
}

export const keeps = (p: any) => !!p?.keepHistory;
export function setKeep(p: any, on: boolean) { if (p) { p.keepHistory = on; poke(); } }

export function compactWords(c: any): { text: string; failed: boolean; running: boolean } {
  const st = c.state || "running";
  if (st === "running") return { text: "Compacting context", failed: false, running: true };
  if (st === "failed") return { text: "Context compaction failed" + (c.error ? " · " + c.error : ""), failed: true, running: false };
  if (st === "stopped") return { text: "Context compaction stopped", failed: false, running: false };
  const title = c.why === "before_send" ? "Context compacted before sending" : c.why === "idle" ? "Auto-compacted before the cache expired" : "Context compacted";
  const counts = typeof c.before === "number" && typeof c.after === "number";
  return { text: counts ? `${title} ${tokens(c.before)} → ${tokens(c.after)} tokens` : title, failed: false, running: false };
}
