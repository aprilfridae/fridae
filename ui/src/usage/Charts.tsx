/* Usage's quota limit bars (LimitWindows, useNow) and daily stacked activity chart (Days, aiColor). */
import { useEffect, useState } from "preact/hooks";
import type { UsageDay } from "../store";
import { aiName } from "../ai";
import { PACE, formatResetsAt, formatResetsIn, paceOf, paceRemainingPercent, remainingPercent, type Win } from "./limits";
import { formatMetric, metricValue, type UsageMetric } from "./usage";

export function useNow(on = true) {
  const [, setMin] = useState(0);
  useEffect(() => {
    if (!on) return;
    const t = setInterval(() => { if (!document.hidden) setMin(Math.floor(Date.now() / 60000)); }, 5000);
    return () => clearInterval(t);
  }, [on]);
  return Date.now() / 1000;
}

function Pace({ pace }: { pace: string }) {
  const [label, d] = PACE[pace];
  return (
    <span class="lw-pace" role="img" aria-label={label} title={label}>
      <svg width="14" height="14" viewBox="0 0 15 15" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        {d.split("|").map((x) => <path d={x} />)}
      </svg>
    </span>
  );
}

export function LimitWindows({ windows, now, compact }: { windows: Win[]; now: number; compact?: boolean }) {
  return (
    <div class={"lw" + (compact ? " compact" : "")}>
      {windows.map((w) => {
        const remaining = remainingPercent(w), timeLeft = paceRemainingPercent(w, now), pace = paceOf(w, now);
        const resetsIn = formatResetsIn(w, now), resetsAt = formatResetsAt(w, now);
        const said = `${w.label}: ${remaining}% left${timeLeft === null ? "" : `, ${timeLeft}% of the time left`}${resetsIn ? `, ${resetsIn}` : ""}`;
        const tip = `${remaining}% left${timeLeft === null ? "" : ` · ${timeLeft}% of the time left`}.${resetsAt ? ` Resets ${resetsAt}${resetsIn ? ` · ${resetsIn}` : ""}.` : ""}`;
        return [
          <span class="lw-name" key={w.id + "-n"} title={w.label}><span>{w.label}</span><b>{remaining + "% left"}</b></span>,
          <div class={"lw-bar" + (remaining <= 20 ? " low" : "")} key={w.id + "-b"} role="img" tabindex={0} aria-label={said} title={tip}>
            <div class="lw-clip"><div class="lw-track" /><div class="lw-fill" style={{ width: remaining + "%" }} /></div>
          </div>,
          <span class="lw-when" key={w.id + "-w"} title={resetsAt ? "Resets " + resetsAt : undefined}>
            {pace && <Pace pace={pace} />}<span>{resetsIn || "No reset reported"}</span>
          </span>,
        ];
      })}
    </div>
  );
}

const AI_COLORS: Record<string, string> = {
  claude: "var(--accent)", gemini: "oklch(0.67 0.145 242)", chatgpt: "oklch(0.69 0.145 156)",
  cursor: "oklch(0.67 0.155 278)", opencode: "oklch(0.70 0.145 316)",
};
export const aiColor = (id: string) => AI_COLORS[id] || "var(--dim)";

const fmtDay = (at: number, mode: "narrow" | "short" | "long") => new Date(at * 1000).toLocaleDateString([],
  mode === "long" ? { weekday: "long", day: "numeric", month: "long" } : mode === "short" ? { month: "numeric", day: "numeric" } : { weekday: "narrow" });

function nice(n: number) {
  if (n <= 0) return 1;
  const p = Math.pow(10, Math.floor(Math.log10(n))), f = n / p;
  return (f <= 1 ? 1 : f <= 2 ? 2 : f <= 5 ? 5 : 10) * p;
}

const PLOT_BAR_PX = 118;
const METRIC_NOUN: Record<UsageMetric, string> = { turns: "turns", cost: "est. API value", total: "total tokens", new: "new tokens" };

export function Days({ days, ais, metric, label }: { days: UsageDay[]; ais: string[]; metric: UsageMetric; label: string }) {
  const [at, setAt] = useState(-1);
  const totals = days.map((d) => ais.reduce((a, id) => a + metricValue(d.by[id], metric), 0));
  const maxVal = Math.max(...totals, 0);
  const top = metric === "cost" ? Math.max(Math.ceil(maxVal * 10) / 10, 0.1) : Math.max(nice(Math.max(maxVal, 1)), 1);
  const avg = totals.length ? totals.reduce((a, b) => a + b, 0) / totals.length : 0;
  const avgPct = maxVal > 0 ? Math.min(100, (avg / top) * 100) : 0;
  const tip = at >= 0 && at < days.length ? days[at] : null;
  const tipTurns = tip ? ais.reduce((a, id) => a + (tip.by[id]?.turns || 0), 0) : 0;
  const tipCost = tip ? ais.reduce((a, id) => a + (tip.by[id]?.cost || 0), 0) : 0;
  const wide = days.length > 16, metricNoun = METRIC_NOUN[metric];

  return (
    <div class="days">
      <div class="days-plot" onMouseLeave={() => setAt(-1)}>
        <div class="days-grid" aria-hidden="true">
          <span data-v={formatMetric(top, metric)} /><span data-v={formatMetric(top / 2, metric)} /><span data-v={metric === "cost" ? "$0" : "0"} />
        </div>
        {avgPct > 3 && avgPct < 94 && Math.abs(avgPct - 50) > 10 && (
          <div class="days-avg" style={{ bottom: `calc(22px + ${(avgPct * PLOT_BAR_PX / 100).toFixed(1)}px)` }} title={"Daily average: " + formatMetric(avg, metric)}>
            <span>avg {formatMetric(avg, metric)}</span>
          </div>
        )}
        <ol class={"days-cols" + (wide ? " wide" : "")} aria-label={label}>
          {days.map((d, i) => {
            const t = totals[i], last = i === days.length - 1, showTick = !wide || last || i === 0 || (days.length - 1 - i) % 5 === 0;
            const said = `${fmtDay(d.at, "long")}: ${t ? `${formatMetric(t, metric)} ${metricNoun}` : "nothing"}`;
            const segments = ais.length > 1 ? ais.map((id) => ({ id, v: metricValue(d.by[id], metric) })).filter((s) => s.v > 0) : [];
            return (
              <li key={d.at} class={"days-col" + (last ? " today" : "") + (i === at ? " on" : "")} tabindex={0} aria-label={said} onMouseEnter={() => setAt(i)} onFocus={() => setAt(i)} onBlur={() => setAt(-1)}>
                <span class="days-bar" style={{ height: (t / top) * 100 + "%" }}>
                  {segments.map((seg) => <i key={seg.id} class="days-seg" style={{ height: (seg.v / t) * 100 + "%", background: aiColor(seg.id) }} />)}
                </span>
                <small aria-hidden="true">{showTick ? (last ? "Today" : fmtDay(d.at, wide ? "short" : "narrow")) : ""}</small>
              </li>
            );
          })}
        </ol>
        {tip && (
          <div class="days-tip" role="presentation" style={{ left: `calc(48px + (100% - 48px) * ${(at + 0.5) / days.length})` }} data-side={at >= days.length * 0.52 ? "left" : "right"}>
            <b>{at === days.length - 1 ? "Today" : fmtDay(tip.at, "long")}</b>
            <span class="days-tip-n">{totals[at] ? formatMetric(totals[at], metric) + (metric === "cost" || metric === "turns" ? "" : " " + metricNoun) : "Nothing used"}</span>
            {tipTurns > 0 && metric !== "turns" && <span class="days-tip-sub">{tipTurns} {tipTurns === 1 ? "turn" : "turns"}{tipCost > 0 && metric !== "cost" ? " · $" + tipCost.toFixed(2) : ""}</span>}
            {ais.length > 1 && ais.filter((id) => metricValue(tip.by[id], metric) > 0).map((id) => (
              <span key={id} class="days-tip-row"><i class="us-sw" style={{ background: aiColor(id) }} />{aiName(id)}<em>{formatMetric(metricValue(tip.by[id], metric), metric)}</em></span>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
