/* How full the chat's context is and Compact, in the chat's pull-down bar (Head.tsx); and beside Send (When you return) whether the
   next message compacts first. After T3 Code's context row and compact toggle (MIT; see THIRD_PARTY.md). What it reads
   and does is compact.ts; it is drawn with the message box (poke). */
import { useEffect, useState } from "preact/hooks";
import { H } from "./host";
import { api } from "../api";
import { poke } from "./chatStore";
import { cacheState, cannotCompact, compactNow, ctxOf, idleDue, keeps, meterOf, tokens, wakeAtExpiry } from "./compact";

export const SHRINK = <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 14h6v6M20 10h-6V4M14 10l7-7M3 21l7-7" /></svg>;

/* What this chat has used so far, from the app's usage log (app-rs usage::chat_total), for the meter's hover: asked
   when the meter is drawn and again when it is hovered, at most every few seconds, and kept per chat. */
const used: Record<string, { at: number; asking: boolean; v: any }> = {};
function chatUsage(id: string, fresh: number) {
  const u = used[id];
  if (id && (!u || (!u.asking && Date.now() - u.at > fresh))) {
    used[id] = { at: u ? u.at : 0, asking: true, v: u ? u.v : null };
    api("/api/chat-usage?chat=" + encodeURIComponent(id)).then((v) => { used[id] = { at: Date.now(), asking: false, v }; if (!u || JSON.stringify(u.v) !== JSON.stringify(v)) poke(); },
      () => { used[id] = { at: Date.now(), asking: false, v: u ? u.v : null }; });
  }
  return used[id] ? used[id].v : null;
}
/* "This chat so far: 1.3m tokens over 6 turns (18k new, 9.2k written, 1.2m read again from the cache). About $2.41
   at API prices." Cost only where the AI reports one (Claude Code does); "" before anything is counted. */
export function usageLine(u: any): string {
  if (!u || !u.turns) return "";
  const counted = u.turns - (u.unreported || 0), parts = [tokens(u.input) + " new", tokens(u.output) + " written"];
  if (u.cache_read) parts.push(tokens(u.cache_read) + " read again from the cache");
  const line = counted > 0 ? "This chat so far: " + tokens(u.total) + " tokens over " + counted + (counted === 1 ? " turn" : " turns") + " (" + parts.join(", ") + ")." : "This chat's AI has not reported its tokens.";
  const cost = u.costed > 0 ? " About " + (Number(u.cost) > 0 && Number(u.cost) < 0.01 ? "<$0.01" : "$" + Number(u.cost).toFixed(2)) + " at API prices" + (u.costed < counted ? " for the turns that reported a cost." : ".") : counted > 0 ? " Its AI does not report a cost." : "";
  return line + cost;
}

/* the thin bar with a tick where it compacts by itself, and "{used} / {max}"; nothing without a reported number. Its
   hover also says what the chat has used in all (usageLine). */
function Meter({ p, label }: { p: any; label?: boolean }) {
  const c = ctxOf(p), id = p && !p.draft ? String(p.id || "") : "";
  useEffect(() => { if (c && id) chatUsage(id, 30_000); }, [id, !!c]);
  const all = usageLine(id && used[id] ? used[id].v : null);
  if (!c) return null;
  const m = meterOf(c);
  return (
    <span class={"ctx-meter" + (m.tone ? " " + m.tone : "")} tabIndex={0} role="meter" aria-label={"Context: " + (m.pct !== null ? m.pct + "% used" : tokens(c.used) + " tokens used")}
      aria-valuemin={0} aria-valuemax={100} aria-valuenow={m.pct ?? undefined} title={m.tip + (all ? "\n\n" + all : "")} aria-description={all || undefined}
      onMouseEnter={() => chatUsage(id, 5_000)} onFocus={() => chatUsage(id, 5_000)}>
      {label && <span class="ctx-l">Context</span>}
      {m.pct !== null && <span class="ctx-bar">
        {m.pct > 0 && <span class="ctx-fill" style={{ width: "max(" + m.pct + "%, 6px)" }} />}
        {m.tick !== null && <span class="ctx-tick" style={{ left: "clamp(0.5px, " + m.tick + "%, calc(100% - 0.5px))" }} />}
      </span>}
      <span class="ctx-v">{m.value}</span>
    </span>
  );
}

/* Live prompt-cache TTL pill beside the Context meter when the AI reports a cache expiry timestamp. */
function CacheBadge({ p }: { p: any }) {
  const c = ctxOf(p);
  const until = c && typeof c.cache_until === "number" && Number.isFinite(c.cache_until) && c.cache_until > 0 ? c.cache_until : 0;
  const [nowSecs, setNowSecs] = useState(() => Date.now() / 1000);
  useEffect(() => {
    if (!until) return;
    let timer = 0;
    const schedule = () => {
      if (document.hidden) return;
      const now = Date.now() / 1000;
      setNowSecs(now);
      const rem = until - now;
      if (rem <= 0) return;
      const step = rem <= 120 ? 1000 : 15000;
      timer = window.setTimeout(schedule, step);
    };
    const onVis = () => {
      clearTimeout(timer);
      if (!document.hidden) schedule();
    };
    schedule();
    document.addEventListener("visibilitychange", onVis);
    return () => {
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVis);
    };
  }, [until]);

  const info = cacheState(c, nowSecs);
  if (!info) return null;
  return (
    <span class={"ctx-cache " + info.status} aria-label={info.label} title={info.tip}>
      <span class="ctx-cache-dot" aria-hidden="true" />
      <span>{info.label}</span>
    </span>
  );
}

/* In the chat's bar that its tab brings down: T3's "Context" row (label, bar, "{used} / {max}"), live prompt-cache
   warmth countdown when reported, and Compact beside it, once the chat's AI has said how full it is */
export function ContextTop({ p }: { p: any }) {
  if (!p || p.draft || H.isHelper(p) || !ctxOf(p)) return null;
  const why = cannotCompact(p);
  return (
    <span class="ctx-wrap ctx-top">
      <Meter p={p} label />
      <CacheBadge p={p} />
      <button class="ctx-btn" type="button" aria-label="Compact" disabled={!!why} title={why || "Summarize the chat so far to use fewer tokens"} onClick={() => compactNow(p)}>
        {SHRINK}<span>Compact</span>
      </button>
    </span>
  );
}

/* No button in the message box (the user found one there too much: Compact is in the chat's bar above); only the
   send button's name says when the next message compacts first (compactSend), and this keeps it right the moment
   the cache runs out */
export function CompactWake({ p }: { p: any }) {
  const due = idleDue(p), c = ctxOf(p);
  useEffect(() => wakeAtExpiry(p), [p?.id, c?.cache_until, due]);
  return null;
}
/* the send button's name and tooltip while the next message compacts first, or null */
export function compactSend(p: any): { label: string; tip: string } | null {
  if (!idleDue(p) || keeps(p)) return null;
  const c = ctxOf(p)!;
  return { label: "Compact and send", tip: "Summarize " + tokens(c.used) + " tokens of history, then send" };
}
