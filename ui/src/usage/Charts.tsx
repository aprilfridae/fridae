/* Usage's daily activity chart: smooth height-morphing bars across 7d/14d/30d, Tokens/Turns, and AI filters,
   with stacked provider shares, daily average line, and frosted hover/focus tooltip. */
import { useState } from "preact/hooks";
import type { UsageDay } from "../store";
import { aiName } from "../ai";
import { formatMetric, metricValue, type UsageMetric } from "./usage";

export const AI_COLORS: Record<string, string> = {
  claude: "var(--accent)",
  gemini: "oklch(0.67 0.145 242)",
  chatgpt: "oklch(0.69 0.145 156)",
  cursor: "oklch(0.67 0.155 278)",
  opencode: "oklch(0.70 0.145 316)",
};
export const aiColor = (id: string) => AI_COLORS[id] || "var(--dim)";

const DAY = (at: number, mode: "narrow" | "short" | "long") => {
  const d = new Date(at * 1000);
  if (mode === "long") return d.toLocaleDateString([], { weekday: "long", day: "numeric", month: "long" });
  if (mode === "short") return d.toLocaleDateString([], { month: "numeric", day: "numeric" });
  return d.toLocaleDateString([], { weekday: "narrow" });
};

function nice(n: number) {
  if (n <= 0) return 1;
  const p = Math.pow(10, Math.floor(Math.log10(n)));
  const f = n / p;
  return (f <= 1 ? 1 : f <= 2 ? 2 : f <= 5 ? 5 : 10) * p;
}

const PLOT_BAR_PX = 118; /* 140px .days-plot minus 22px x-axis label gutter */

export function Days({ days, ais, metric, label }: { days: UsageDay[]; ais: string[]; metric: UsageMetric; label: string }) {
  const [at, setAt] = useState(-1);
  const valOf = (d: UsageDay) => ais.reduce((a, id) => a + metricValue(d.by[id], metric), 0);
  const totals = days.map(valOf);
  const maxVal = Math.max(...totals, 0);
  const top = metric === "turns" ? Math.max(nice(maxVal), 1) : metric === "cost" ? Math.max(Math.ceil(maxVal * 10) / 10, 0.1) : nice(Math.max(maxVal, 1));
  const avg = totals.length ? totals.reduce((a, b) => a + b, 0) / totals.length : 0;
  const avgPct = maxVal > 0 ? Math.min(100, (avg / top) * 100) : 0;
  const tip = at >= 0 && at < days.length ? days[at] : null;
  const tipTurns = tip ? ais.reduce((a, id) => a + ((tip.by[id] && tip.by[id].turns) || 0), 0) : 0;
  const tipCost = tip ? ais.reduce((a, id) => a + ((tip.by[id] && tip.by[id].cost) || 0), 0) : 0;
  const wide = days.length > 16;
  const metricNoun = metric === "turns" ? "turns" : metric === "cost" ? "est. API value" : metric === "total" ? "total tokens" : "new tokens";

  return (
    <div class="days">
      <div class="days-plot" onMouseLeave={() => setAt(-1)}>
        <div class="days-grid" aria-hidden="true">
          <span data-v={formatMetric(top, metric)} />
          <span data-v={formatMetric(top / 2, metric)} />
          <span data-v={metric === "cost" ? "$0" : "0"} />
        </div>
        {avgPct > 3 && avgPct < 94 && Math.abs(avgPct - 50) > 10 && (
          <div class="days-avg" style={{ bottom: `calc(22px + ${(avgPct * PLOT_BAR_PX / 100).toFixed(1)}px)` }} title={"Daily average: " + formatMetric(avg, metric)}>
            <span>avg {formatMetric(avg, metric)}</span>
          </div>
        )}
        <ol class={"days-cols" + (wide ? " wide" : "")} aria-label={label}>
          {days.map((d, i) => {
            const t = totals[i];
            const showTick = !wide || i === days.length - 1 || i === 0 || (days.length - 1 - i) % 5 === 0;
            const said = DAY(d.at, "long") + ": " + (t ? formatMetric(t, metric) + " " + metricNoun : "nothing");
            const segments = ais.length > 1 ? ais.map((id) => ({ id, v: metricValue(d.by[id], metric) })).filter((s) => s.v > 0) : [];
            return (
              <li
                key={d.at}
                class={"days-col" + (i === days.length - 1 ? " today" : "") + (i === at ? " on" : "")}
                tabindex={0}
                aria-label={said}
                onMouseEnter={() => setAt(i)}
                onFocus={() => setAt(i)}
                onBlur={() => setAt(-1)}
              >
                <span class="days-bar" style={{ height: (t / top) * 100 + "%" }}>
                  {segments.map((seg) => (
                    <i key={seg.id} class="days-seg" style={{ height: (seg.v / t) * 100 + "%", background: aiColor(seg.id) }} />
                  ))}
                </span>
                <small aria-hidden="true">{showTick ? (i === days.length - 1 ? "Today" : DAY(d.at, wide ? "short" : "narrow")) : ""}</small>
              </li>
            );
          })}
        </ol>
        {tip && (
          <div
            class="days-tip"
            role="presentation"
            style={{ left: `calc(48px + (100% - 48px) * ${(at + 0.5) / days.length})` }}
            data-side={at >= days.length * 0.52 ? "left" : "right"}
          >
            <b>{at === days.length - 1 ? "Today" : DAY(tip.at, "long")}</b>
            <span class="days-tip-n">{totals[at] ? formatMetric(totals[at], metric) + (metric === "cost" || metric === "turns" ? "" : " " + metricNoun) : "Nothing used"}</span>
            {tipTurns > 0 && metric !== "turns" && (
              <span class="days-tip-sub">
                {tipTurns} {tipTurns === 1 ? "turn" : "turns"}
                {tipCost > 0 && metric !== "cost" ? " · $" + tipCost.toFixed(2) : ""}
              </span>
            )}
            {ais.length > 1 &&
              ais
                .filter((id) => metricValue(tip.by[id], metric) > 0)
                .map((id) => (
                  <span key={id} class="days-tip-row">
                    <i class="us-sw" style={{ background: aiColor(id) }} />
                    {aiName(id)}
                    <em>{formatMetric(metricValue(tip.by[id], metric), metric)}</em>
                  </span>
                ))}
          </div>
        )}
      </div>
    </div>
  );
}
