/* Usage's pictures: a ring for how much of a limit is left, a multi-metric daily activity bar chart with stacked AI
   shares and average reference line, and T3-style proportional breakdown bars. All theme-variable safe across every
   light & dark palette. */
import { useState } from "preact/hooks";
import type { Sum, UsageDay } from "../store";
import { aiName } from "../ai";
import { formatResetsAt, formatResetsIn, paceOf, remainingPercent, type Win } from "./limits";
import { Pace } from "./Bars";
import { formatMetric, metricValue, type UsageMetric } from "./usage";

/* Distinct harmonious provider colors anchored to theme CSS variables where appropriate */
export const AI_COLORS: Record<string, string> = {
  claude: "var(--accent)",
  gemini: "oklch(0.67 0.145 242)",
  chatgpt: "oklch(0.69 0.145 156)",
  cursor: "oklch(0.67 0.155 278)",
  opencode: "oklch(0.70 0.145 316)",
};
export const aiColor = (id: string) => AI_COLORS[id] || "var(--dim)";

/* how much of one limit is left, as a ring that empties as it is used */
export function Ring({ w, now }: { w: Win; now: number }) {
  const left = remainingPercent(w), low = left <= 20, pace = paceOf(w, now);
  const R = 42, C = 2 * Math.PI * R, resetsIn = formatResetsIn(w, now), resetsAt = formatResetsAt(w, now);
  const said = w.label + ": " + left + "% left" + (resetsIn ? ", " + resetsIn : "") + (low ? ". Running low." : "");
  return (
    <figure class={"ring" + (low ? " low" : "")} role="img" aria-label={said} title={resetsAt ? "Resets " + resetsAt + (resetsIn ? " · " + resetsIn : "") : undefined}>
      <svg viewBox="0 0 100 100" aria-hidden="true">
        <circle class="ring-track" cx="50" cy="50" r={R} />
        {left > 0 && <circle class="ring-fill" cx="50" cy="50" r={R} style={{ stroke: low ? "var(--warn)" : "var(--accent)", strokeDasharray: (C * left) / 100 + " " + C }} />}
      </svg>
      <div class="ring-mid"><b>{left}%</b><span>left</span></div>
      <figcaption><b>{w.label}</b><span>{low && <em class="ring-low">Low · </em>}{resetsIn || "No reset time reported"}</span>{pace && <Pace pace={pace} words />}</figcaption>
    </figure>
  );
}

const DAY = (at: number, mode: "narrow" | "short" | "long") => {
  const d = new Date(at * 1000);
  if (mode === "long") return d.toLocaleDateString([], { weekday: "long", day: "numeric", month: "long" });
  if (mode === "short") return d.toLocaleDateString([], { month: "numeric", day: "numeric" });
  return d.toLocaleDateString([], { weekday: "narrow" });
};

/* a round top for the axis: 1, 2 or 5 times a power of ten */
function nice(n: number) { if (n <= 0) return 1; const p = Math.pow(10, Math.floor(Math.log10(n))), f = n / p; return (f <= 1 ? 1 : f <= 2 ? 2 : f <= 5 ? 5 : 10) * p; }

/* The last N days as columns, today's last, supporting new tokens, total tokens, turns, or API cost. */
export function Days({ days, ais, metric, label }: { days: UsageDay[]; ais: string[]; metric: UsageMetric; label: string }) {
  const [at, setAt] = useState(-1);
  const valOf = (d: UsageDay) => ais.reduce((a, id) => a + metricValue(d.by[id], metric), 0);
  const totals = days.map(valOf);
  const maxVal = Math.max(...totals, 0);
  const top = metric === "turns" ? Math.max(nice(maxVal), 1) : metric === "cost" ? Math.max(Math.ceil(maxVal * 10) / 10, 0.1) : nice(Math.max(maxVal, 1));
  const avg = totals.length ? totals.reduce((a, b) => a + b, 0) / totals.length : 0;
  const avgPct = maxVal > 0 ? Math.min(100, (avg / top) * 100) : 0;
  const tip = at >= 0 ? days[at] : null;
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
        {avgPct > 2 && avgPct < 96 && (
          <div class="days-avg" style={{ bottom: `calc(22px + ${(avgPct * (200 - 22) / 100).toFixed(1)}px)` }} title={"Daily average: " + formatMetric(avg, metric)}>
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
              <li class={"days-col" + (i === days.length - 1 ? " today" : "") + (i === at ? " on" : "")} style={"--i: " + i} tabindex={0} aria-label={said} onMouseEnter={() => setAt(i)} onFocus={() => setAt(i)} onBlur={() => setAt(-1)}>
                <span class="days-bar" style={{ height: (t / top) * 100 + "%" }}>
                  {segments.length > 0 && segments.map((seg) => (
                    <i class="days-seg" style={{ height: (seg.v / t) * 100 + "%", background: aiColor(seg.id) }} />
                  ))}
                </span>
                <small aria-hidden="true">{showTick ? (i === days.length - 1 ? "Today" : DAY(d.at, wide ? "short" : "narrow")) : ""}</small>
              </li>
            );
          })}
        </ol>
        {tip && (
          <div class="days-tip" role="presentation" style={{ left: `calc(48px + (100% - 48px) * ${(at + 0.5) / days.length})` }} data-side={at > days.length / 2 ? "left" : "right"}>
            <b>{at === days.length - 1 ? "Today" : DAY(tip.at, "long")}</b>
            <span class="days-tip-n">{totals[at] ? formatMetric(totals[at], metric) + (metric === "cost" || metric === "turns" ? "" : " " + metricNoun) : "Nothing used"}</span>
            {tipTurns > 0 && metric !== "turns" && <span class="days-tip-sub">{tipTurns} {tipTurns === 1 ? "turn" : "turns"}{tipCost > 0 && metric !== "cost" ? " · $" + tipCost.toFixed(2) : ""}</span>}
            {ais.length > 1 && ais.filter((id) => metricValue(tip.by[id], metric) > 0).map((id) => (
              <span class="days-tip-row"><i class="us-sw" style={{ background: aiColor(id) }} />{aiName(id)}<em>{formatMetric(metricValue(tip.by[id], metric), metric)}</em></span>
            ))}
          </div>
        )}
      </div>
      <details class="days-table">
        <summary>As a table</summary>
        <table>
          <thead><tr><th scope="col">Day</th>{ais.map((id) => <th scope="col">{aiName(id)}</th>)}{ais.length > 1 && <th scope="col">In all</th>}</tr></thead>
          <tbody>{days.map((d, i) => <tr><th scope="row">{DAY(d.at, "long")}</th>{ais.map((id) => <td>{formatMetric(metricValue(d.by[id], metric), metric)}</td>)}{ais.length > 1 && <td>{formatMetric(totals[i], metric)}</td>}</tr>)}</tbody>
        </table>
      </details>
    </div>
  );
}

export type ShareSeg = { label: string; value: number; color: string; id?: string };

/* Proportional horizontal stacked bar + legend, adapted from T3 Code's UsageShareBar */
export function ShareBar({ label, aside, segments, format, onPick }: {
  label: string;
  aside?: string;
  segments: ShareSeg[];
  format: (v: number) => string;
  onPick?: (id: string) => void;
}) {
  const visible = segments.filter((s) => s.value > 0);
  const total = visible.reduce((a, s) => a + s.value, 0);
  if (total <= 0) return null;
  return (
    <div class="us-share">
      <div class="us-share-head"><h3>{label}</h3>{aside && <span>{aside}</span>}</div>
      <div class="us-share-bar" aria-hidden="true">
        {visible.map((s) => {
          const pct = Math.round((s.value / total) * 100);
          return <div class="us-share-seg" style={{ flex: `${s.value} 1 0`, background: s.color }} title={`${s.label} · ${format(s.value)} (${pct}%)`} />;
        })}
      </div>
      <ul class="us-share-leg" aria-label={label}>
        {visible.map((s) => {
          const pct = Math.round((s.value / total) * 100);
          const content = (
            <>
              <i class="us-sw" style={{ background: s.color }} aria-hidden="true" />
              <span class="us-share-lbl">{s.label}</span>
              <span class="us-share-val">{format(s.value)}</span>
              <span class="us-share-pct">{pct}%</span>
            </>
          );
          return (
            <li>
              {onPick && s.id ? <button type="button" class="us-share-btn" onClick={() => onPick(s.id!)}>{content}</button> : content}
            </li>
          );
        })}
      </ul>
    </div>
  );
}
