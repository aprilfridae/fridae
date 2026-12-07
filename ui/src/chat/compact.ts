/* How full a chat's context is, and making it smaller: after T3 Code's context meter, compact command and idle
   compaction (MIT; see THIRD_PARTY.md). The app sends two events (docs/superpowers/specs/2026-11-28-chat-compaction-
   design.md): `context` {used, max, threshold, cache_until, at}, the newest of which the chat keeps as p.ctx, and
   `compact` {cid, state, why, before, after, error}, one row per cid in the conversation (chatStore.ts). Only numbers
   the AI reported are shown: a chat with no `context` event has no meter. */
import { api } from "../api";
import { H } from "./host";
import { poke, tlOf } from "./chatStore";

/* T3's way of writing tokens short: 812, 1.5k, 640k, 1m */
export function tokens(n: number | null | undefined): string {
  if (n == null || !Number.isFinite(n)) return "0";
  if (n < 1000) return String(Math.round(n));
  if (n < 10000) return (n / 1000).toFixed(1).replace(/\.0$/, "") + "k";
  if (n < 999500) return Math.round(n / 1000) + "k";
  return (n / 1000000).toFixed(1).replace(/\.0$/, "") + "m";
}
const whole = (n: number) => Math.round(n).toLocaleString("en-US");

export type Ctx = { used: number; max: number | null; threshold: number | null; cache_until: number | null; at: number };
/* the chat's newest reported context, or null */
export function ctxOf(p: any): Ctx | null {
  const c = p && p.ctx;
  return c && typeof c.used === "number" && c.used >= 0 ? c : null;
}

export type CacheInfo = {
  status: "warm" | "expiring" | "cold";
  remaining: number;
  label: string;
  tip: string;
};

/* Prompt-cache warmth from the AI's reported cache_until epoch (Claude 5m/1h prompt cache). Returns null when the AI
   did not report a cache TTL so nothing is ever fabricated. */
export function cacheState(c: Ctx | null, nowSecs = Date.now() / 1000): CacheInfo | null {
  if (!c || typeof c.cache_until !== "number" || !Number.isFinite(c.cache_until) || c.cache_until <= 0) return null;
  const rem = Math.round(c.cache_until - nowSecs);
  if (rem <= 0) {
    return {
      status: "cold",
      remaining: 0,
      label: "Cache cold",
      tip: "Prompt cache expired — the next turn will re-cache conversation history.",
    };
  }
  const mins = Math.floor(rem / 60);
  const secs = rem % 60;
  const clock = mins >= 60
    ? `${Math.floor(mins / 60)}h ${mins % 60}m`
    : rem > 120
      ? `${Math.ceil(rem / 60)}m`
      : mins > 0
        ? `${mins}m ${String(secs).padStart(2, "0")}s`
        : `${secs}s`;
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

/* What the meter shows: the bar's fill (0 to 100, or null with no max), where the tick goes, its colour and its
   words. Amber from 80 %, red from 90 %, as T3's. */
export function meterOf(c: Ctx) {
  const max = c.max && c.max > 0 ? c.max : null;
  const pct = max ? Math.round(Math.max(0, Math.min(100, (c.used / max) * 100))) : null;
  const th = c.threshold && c.threshold > 0 ? c.threshold : null;
  const tick = max && th && th < max ? (th / max) * 100 : null;
  const tone = pct === null ? "" : pct >= 90 ? "bad" : pct >= 80 ? "warn" : "";
  const value = max ? tokens(c.used) + " / " + tokens(max) : tokens(c.used);
  const tip = [
    pct !== null ? "Context: " + pct + "% used" : "Context: " + tokens(c.used) + " tokens used",
    max ? whole(c.used) + " of " + whole(max) + " tokens" : "",
    th ? "Compacts automatically at about " + tokens(th) + " tokens." : "Context compacts automatically when needed.",
  ].filter(Boolean).join("\n");
  return { pct, tick, tone, value, tip };
}

/* ---------- compacting now: the button beside the meter, and /compact typed alone ---------- */
/* the chat has a conversation to compact: something was said in it */
export const hasTalk = (p: any) => !!p && (!!p.started || tlOf(p).rows.some((r) => r.k === "you" || r.k === "turn"));
/* why it cannot be compacted now, in plain words, or "" */
export function cannotCompact(p: any): string {
  if (!p || p.draft) return "Start a conversation before compacting this chat.";
  if (p.busy || p.compacting) return "Wait for the reply to finish, then compact.";
  if (!hasTalk(p)) return "Start a conversation before compacting this chat.";
  return "";
}
/* Ask the app to compact the chat. True when it took it; otherwise what went wrong is said over the message box. */
export async function compactNow(p: any): Promise<boolean> {
  const why = cannotCompact(p);
  if (why) { H.say(why); return false; }
  let r: any;
  try { r = await api("/api/compact", { agent: p.id }); } catch (e) { r = { error: "Could not reach the app." }; }
  if (!r || r.error || r.ok === false) { H.say((r && r.error) || "Could not compact this chat."); return false; }
  return true;
}

/* ---------- when you return: a long chat whose cache has run out compacts before the next message ---------- */
export const IDLE_OVER = 200000;
const UNKNOWN_CACHE = 70 * 60;   /* seconds: how long a cache is taken to last when the AI did not say */
const idleSetting = () => { const s = H.status && H.status.compact_idle; return s === "before_cache_expires" || s === "off" ? s : "on_return"; };
/* when (unix seconds) this chat's cache runs out, or 0 when it is not long enough to matter */
function expiresAt(c: Ctx | null): number {
  if (!c || c.used < IDLE_OVER || !c.at) return 0;
  return c.cache_until || c.at + UNKNOWN_CACHE;
}
/* The next message compacts the chat first: When you return is chosen, the chat is over 200,000 tokens, its cache
   has run out, and it is not at work. */
export function idleDue(p: any): boolean {
  if (!p || p.busy || p.compacting || p.lastCompacted || idleSetting() !== "on_return" || H.isHelper(p)) return false;
  const until = expiresAt(ctxOf(p));
  return !!until && Date.now() / 1000 >= until;
}
/* the message box is drawn again the moment the chat's cache runs out, so the send button changes by itself */
let timer = 0, timerFor = 0;
export function wakeAtExpiry(p: any) {
  const until = p && !p.busy && !p.lastCompacted && idleSetting() === "on_return" ? expiresAt(ctxOf(p)) : 0;
  const ms = until ? until * 1000 - Date.now() : -1;
  if (ms <= 0) { if (timer) { clearTimeout(timer); timer = 0; timerFor = 0; } return; }
  if (timer && timerFor === until) return;
  if (timer) clearTimeout(timer);
  timerFor = until;
  timer = window.setTimeout(() => { timer = 0; timerFor = 0; poke(); }, Math.min(ms + 250, 2 ** 31 - 1));
}
/* "Keep" pressed for this chat: its next message keeps all its tokens */
export const keeps = (p: any) => !!(p && p.keepHistory);
export function setKeep(p: any, on: boolean) { if (p) { p.keepHistory = on; poke(); } }

/* ---------- a compaction's row: its words, by what it is doing and why it began ---------- */
export function compactWords(c: any): { text: string; failed: boolean; running: boolean } {
  const st = c.state || "running";
  if (st === "running") return { text: "Compacting context", failed: false, running: true };
  if (st === "failed") return { text: "Context compaction failed" + (c.error ? " · " + c.error : ""), failed: true, running: false };
  if (st === "stopped") return { text: "Context compaction stopped", failed: false, running: false };
  const title = c.why === "before_send" ? "Context compacted before sending" : c.why === "idle" ? "Auto-compacted before the cache expired" : "Context compacted";
  const counts = typeof c.before === "number" && typeof c.after === "number";
  return { text: counts ? title + " " + tokens(c.before) + " → " + tokens(c.after) + " tokens" : title, failed: false, running: false };
}
