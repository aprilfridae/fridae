/* Usage's pictures: a ring for how much of a limit is left, and the last 14 days as columns (one AI, or every AI
   added up, with each AI's share in the column's numbers). All in the theme's accent; a limit running low turns the
   warning colour and says so in words. Every column can be pointed at or reached with the keyboard for its numbers, and the days are also there
   as a table. */
import { useState } from "preact/hooks";
import type { UsageDay } from "../store";
import { aiName } from "../ai";
import { fmtTokens } from "../util";
import { formatResetsAt, formatResetsIn, paceOf, remainingPercent, type Win } from "./limits";
import { Pace } from "./Bars";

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

const DAY = (at: number, long?: boolean) => new Date(at * 1000).toLocaleDateString([], long ? { weekday: "long", day: "numeric", month: "long" } : { weekday: "narrow" });
/* a round top for the axis: 1, 2 or 5 times a power of ten */
function nice(n: number) { if (n <= 0) return 1; const p = Math.pow(10, Math.floor(Math.log10(n))), f = n / p; return (f <= 1 ? 1 : f <= 2 ? 2 : f <= 5 ? 5 : 10) * p; }

/* the last 14 days as columns, today's last. `ais`: the AIs added up in each (more than one: each one's share is in
   the column's numbers) */
export function Days({ days, ais, label }: { days: UsageDay[]; ais: string[]; label: string }) {
  const [at, setAt] = useState(-1);
  const totals = days.map((d) => ais.reduce((a, id) => a + (d.by[id] || 0), 0)), top = nice(Math.max(...totals, 1));
  const tip = at >= 0 ? days[at] : null;
  return (
    <div class="days">
      <div class="days-plot" onMouseLeave={() => setAt(-1)}>
        <div class="days-grid" aria-hidden="true"><span data-v={fmtTokens(top)} /><span data-v={fmtTokens(top / 2)} /><span data-v="0" /></div>
        <ol class="days-cols" aria-label={label}>
          {days.map((d, i) => {
            const t = totals[i], said = DAY(d.at, true) + ": " + (t ? fmtTokens(t) + " tokens" + (ais.length > 1 ? ais.filter((id) => d.by[id]).map((id) => ", " + aiName(id) + " " + fmtTokens(d.by[id])).join("") : "") : "nothing used");
            return (
              <li class={"days-col" + (i === days.length - 1 ? " today" : "") + (i === at ? " on" : "")} style={"--i: " + i} tabindex={0} aria-label={said} onMouseEnter={() => setAt(i)} onFocus={() => setAt(i)} onBlur={() => setAt(-1)}>
                <span class="days-bar" style={{ height: (t / top) * 100 + "%" }} />
                <small aria-hidden="true">{i === days.length - 1 ? "Today" : DAY(d.at)}</small>
              </li>
            );
          })}
        </ol>
        {tip && (
          <div class="days-tip" role="presentation" style={{ left: ((at + 0.5) / days.length) * 100 + "%" }} data-side={at > days.length / 2 ? "left" : "right"}>
            <b>{at === days.length - 1 ? "Today" : DAY(tip.at, true)}</b>
            <span class="days-tip-n">{totals[at] ? fmtTokens(totals[at]) + " tokens" : "Nothing used"}</span>
            {ais.length > 1 && ais.filter((id) => tip.by[id]).map((id) => <span class="days-tip-row">{aiName(id)}<em>{fmtTokens(tip.by[id])}</em></span>)}
          </div>
        )}
      </div>
      <details class="days-table">
        <summary>As a table</summary>
        <table>
          <thead><tr><th scope="col">Day</th>{ais.map((id) => <th scope="col">{aiName(id)}</th>)}{ais.length > 1 && <th scope="col">In all</th>}</tr></thead>
          <tbody>{days.map((d, i) => <tr><th scope="row">{DAY(d.at, true)}</th>{ais.map((id) => <td>{fmtTokens(d.by[id] || 0)}</td>)}{ais.length > 1 && <td>{fmtTokens(totals[i])}</td>}</tr>)}</tbody>
        </table>
      </details>
    </div>
  );
}
