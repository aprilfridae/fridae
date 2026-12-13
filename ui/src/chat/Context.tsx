import { useEffect, useState } from "preact/hooks";
import { H } from "./host";
import { api } from "../api";
import { poke } from "./chatStore";
import { cacheState, cannotCompact, compactNow, ctxOf, idleDue, keeps, meterOf, tokens, wakeAtExpiry } from "./compact";

export const SHRINK = (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width=".8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M8 1v5M5.5 3.5 8 6l2.5-2.5M2 8h12M8 15v-5m-2.5 2.5L8 10l2.5 2.5"/>
  </svg>
);

const used: Record<string, { at: number; asking: boolean; v: any }> = {};
function chatUsage(id: string, fresh: number) {
  const u = used[id];
  if (id && (!u || (!u.asking && Date.now() - u.at > fresh))) {
    used[id] = { at: u ? u.at : 0, asking: true, v: u ? u.v : null };
    api("/api/chat-usage?chat=" + encodeURIComponent(id)).then(
      (v) => { used[id] = { at: Date.now(), asking: false, v }; if (!u || JSON.stringify(u.v) !== JSON.stringify(v)) poke(); },
      () => { used[id] = { at: Date.now(), asking: false, v: u ? u.v : null }; },
    );
  }
  return used[id]?.v ?? null;
}

export function usageLine(u: any): string {
  if (!u || !u.turns) return "";
  const counted = u.turns - (u.unreported || 0), parts = [tokens(u.input) + " new", tokens(u.output) + " written"];
  if (u.cache_read) parts.push(tokens(u.cache_read) + " read again from the cache");
  const line = counted > 0 ? "This chat so far: " + tokens(u.total) + " tokens over " + counted + (counted === 1 ? " turn" : " turns") + " (" + parts.join(", ") + ")." : "This chat's AI has not reported its tokens.";
  const cost = u.costed > 0
    ? " About " + (Number(u.cost) > 0 && Number(u.cost) < 0.01 ? "<$0.01" : "$" + Number(u.cost).toFixed(2)) + " at API prices" + (u.costed < counted ? " for the turns that reported a cost." : ".")
    : counted > 0 ? " Its AI does not report a cost." : "";
  return line + cost;
}

function Meter({ p }: { p: any }) {
  const [now, setNow] = useState(() => Date.now() / 1000);
  const c = ctxOf(p), id = p && !p.draft ? String(p.id || "") : "";
  useEffect(() => { if (c && id) chatUsage(id, 30_000); }, [id, !!c]);
  const all = usageLine(id ? used[id]?.v : null);
  if (!c) return null;
  const m = meterOf(c);
  const cache = cacheState(c, now);
  const details = [m.tip, cache?.tip, all].filter(Boolean).join("\n\n");
  const refresh = () => { setNow(Date.now() / 1000); chatUsage(id, 5_000); };
  return (
    <span class={"ctx-meter" + (m.tone ? " " + m.tone : "")} tabIndex={0} role="meter" aria-label={"Context: " + (m.pct !== null ? m.pct + "% used" : tokens(c.used) + " tokens used")}
      aria-valuemin={0} aria-valuemax={100} aria-valuenow={m.pct ?? undefined} title={details} aria-description={details}
      onMouseEnter={refresh} onFocus={refresh}>
      <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.02" stroke-linecap="round" aria-hidden="true">
        <circle cx="10" cy="10" r="7.5" opacity=".24" />
        {m.pct === null ? <circle cx="10" cy="10" r="2" fill="currentColor" stroke="none" /> :
          <circle class="ctx-progress" cx="10" cy="10" r="7.5" transform="rotate(-90 10 10)"
            pathLength="100" stroke-dasharray="100" stroke-dashoffset={100 - m.pct} />}
      </svg>
    </span>
  );
}

export function ContextTop({ p }: { p: any }) {
  if (!p || p.draft || H.isHelper(p) || !ctxOf(p)) return null;
  const why = cannotCompact(p);
  return (
    <span class="ctx-wrap ctx-top">
      <Meter p={p} />
      <button class="ctx-btn" type="button" aria-label="Compact" disabled={!!why} title={why || "Compact chat to free up context"} onClick={() => compactNow(p, true)}>
        {SHRINK}
      </button>
    </span>
  );
}

export function CompactWake({ p }: { p: any }) {
  const due = idleDue(p), c = ctxOf(p);
  useEffect(() => wakeAtExpiry(p), [p?.id, c?.cache_until, due]);
  return null;
}

export function compactSend(p: any): { label: string; tip: string } | null {
  if (!idleDue(p) || keeps(p)) return null;
  const c = ctxOf(p)!;
  return { label: "Compact and send", tip: "Summarize " + tokens(c.used) + " tokens of history, then send" };
}
