/* How full the chat's context is and Compact, in the chat's pull-down bar (Head.tsx); and beside Send (When you return) whether the
   next message compacts first. After T3 Code's context row and compact toggle (MIT; see THIRD_PARTY.md). What it reads
   and does is compact.ts; it is drawn with the message box (poke). */
import { useEffect } from "preact/hooks";
import { H } from "./host";
import { api } from "../api";
import { poke } from "./chatStore";
import { cannotCompact, compactNow, ctxOf, idleDue, keeps, meterOf, setKeep, tokens, wakeAtExpiry } from "./compact";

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

/* In the chat's bar that its tab brings down: T3's "Context" row (label, bar, "{used} / {max}") and Compact beside
   it, once the chat's AI has said how full it is */
export function ContextTop({ p }: { p: any }) {
  if (!p || p.draft || H.isHelper(p) || !ctxOf(p)) return null;
  const why = cannotCompact(p);
  return (
    <span class="ctx-wrap ctx-top">
      <Meter p={p} label />
      <button class="ctx-btn" type="button" aria-label="Compact" disabled={!!why} title={why || "Summarize the chat so far to use fewer tokens"} onClick={() => compactNow(p)}>
        {SHRINK}<span>Compact</span>
      </button>
    </span>
  );
}

/* Beside Send, as T3 has it: while the next message compacts first (When you return), "Compact 640k" or "Keep 640k" */
export function CompactToggle({ p }: { p: any }) {
  const due = idleDue(p), c = ctxOf(p);
  /* the send button changes by itself the moment the cache runs out */
  useEffect(() => wakeAtExpiry(p), [p?.id, c?.cache_until, due]);
  if (!due || !c) return null;
  const n = tokens(c.used), keep = keeps(p);
  return (
    <button class="ctx-btn ctx-keep" type="button" aria-pressed={keep ? "false" : "true"} onClick={() => setKeep(p, !keep)}
      title={(keep ? "Next send keeps all " + n + " tokens." : "Next send compacts " + n + " tokens first.") + "\n" + (keep ? "Press to compact first." : "Press to keep the full history.")}
      aria-label={keep ? "Keep all " + n + " tokens of history when sending. Press to compact first" : "Compact " + n + " tokens of history before sending. Press to keep the full history"}>
      {SHRINK}<span class="ct-word">{keep ? "Keep" : "Compact"}</span><span class="ct-n">{n}</span>
    </button>
  );
}
/* the send button's name and tooltip while the next message compacts first, or null */
export function compactSend(p: any): { label: string; tip: string } | null {
  if (!idleDue(p) || keeps(p)) return null;
  const c = ctxOf(p)!;
  return { label: "Compact and send", tip: "Summarize " + tokens(c.used) + " tokens of history, then send" };
}
