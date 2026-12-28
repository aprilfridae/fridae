/* Stats' quota limit bars (LimitWindows, useNow) and the daily activity chart: DayChart draws any set of series
   (AIs in AI usage, services or accounts in Socials); Days is the AI-usage form of it. */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import type { UsageDay } from "../store";
import { aiName } from "../ai";
import { PACE, formatResetsAt, formatResetsIn, paceOf, paceRemainingPercent, remainingPercent, type Win } from "./limits";
import { formatMetric, metricValue, type UsageMetric } from "./usage";
import { stroke } from "../ui/icons";
import { clamp } from "../util";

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
      {stroke(14, 15, 1.4, <>{d.split("|").map((x) => <path d={x} />)}</>)}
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
/* The same five colours by position, for series that are not AIs (services and accounts in Socials). */
export const SERIES_COLORS = [AI_COLORS.claude, AI_COLORS.gemini, AI_COLORS.chatgpt, AI_COLORS.cursor, AI_COLORS.opencode];
export const seriesColor = (i: number) => SERIES_COLORS[i % SERIES_COLORS.length];

const fmtDay = (at: number, mode: "short" | "long") => new Date(at * 1000).toLocaleDateString([],
  mode === "long" ? { weekday: "long", day: "numeric", month: "long" } : { month: "short", day: "numeric" });

/* The axis: the smallest 1/2/5 x 10^n step that covers `max` in at most four intervals. Turns never step below 1. */
function axis(max: number, floor: number) {
  const raw = Math.max(max, floor) / 4;
  const p = Math.pow(10, Math.floor(Math.log10(raw))), f = raw / p;
  const step = Math.max(floor, (f <= 1 ? 1 : f <= 2 ? 2 : f <= 5 ? 5 : 10) * p), n = Math.max(2, Math.ceil(Math.max(max, floor) / step - 1e-9));
  return { top: step * n, ticks: Array.from({ length: n + 1 }, (_, i) => step * (n - i)) };
}

const VW = 1000, VH = 400;
/* A monotone cubic through the points (Fritsch-Carlson tangents as Bezier handles): it never dips under a day's value,
   so a quiet day stays on the baseline instead of swinging below zero. */
function curve(xs: number[], ys: number[], skip?: (i: number) => boolean): string {
  const n = xs.length;
  if (n < 2) return "";
  const d: number[] = [], m: number[] = new Array(n);
  for (let i = 0; i < n - 1; i++) d.push((ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i]));
  m[0] = d[0]; m[n - 1] = d[n - 2];
  for (let i = 1; i < n - 1; i++) m[i] = d[i - 1] * d[i] <= 0 ? 0 : (d[i - 1] + d[i]) / 2;
  for (let i = 0; i < n - 1; i++) {
    if (d[i] === 0) { m[i] = m[i + 1] = 0; continue; }
    const a = m[i] / d[i], b = m[i + 1] / d[i], h = Math.hypot(a, b);
    if (h > 3) { m[i] = (3 * a / h) * d[i]; m[i + 1] = (3 * b / h) * d[i]; }
  }
  const r = (v: number) => Math.round(v * 100) / 100;
  let out = "", pen = false;
  for (let i = 0; i < n - 1; i++) {
    if (skip?.(i)) { pen = false; continue; }
    const w = (xs[i + 1] - xs[i]) / 3;
    if (!pen) { out += `M${r(xs[i])},${r(ys[i])}`; pen = true; }
    out += `C${r(xs[i] + w)},${r(ys[i] + m[i] * w)} ${r(xs[i + 1] - w)},${r(ys[i + 1] - m[i + 1] * w)} ${r(xs[i + 1])},${r(ys[i + 1])}`;
  }
  return out;
}

const METRIC_NOUN: Record<UsageMetric, string> = { turns: "turns", cost: "est. API value", total: "total tokens", new: "new tokens" };
type Hover = { i: number; x: number; y: number; keys?: boolean };

export type Series = { id: string; name: string; color: string; values: number[] };

/* Each day of the window as a smooth line and a soft area per series, every one drawn from zero (not stacked). The
   crosshair snaps to the nearest day; Left and Right move it from the keyboard. `note` draws the empty frame with a
   line of words. `ats` is each day's start, `sub` an optional second line for a day's tooltip. */
export function DayChart({ ats, series, k, label, note, format, noun, floor = 1, sub, quiet = "Nothing used" }: {
  ats: number[]; series: Series[]; k: string; label: string; note?: string; format: (v: number) => string; noun: string;
  floor?: number; sub?: (i: number) => string; quiet?: string;
}) {
  const [hov, setHov] = useState<Hover | null>(null);
  const plot = useRef<HTMLDivElement>(null), tipEl = useRef<HTMLDivElement>(null);
  const n = ats.length, idle = !!note || !n;
  const vals = series.map((s) => s.values);
  const totals = ats.map((_, i) => vals.reduce((a, v) => a + (v[i] || 0), 0));
  const peak = Math.max(0, ...vals.map((v) => Math.max(0, ...v)));
  const { top, ticks } = axis(peak, floor);
  const xOf = (i: number) => (n > 1 ? i / (n - 1) : 0.5), yOf = (v: number) => 1 - v / top;
  const xs = ats.map((_, i) => xOf(i) * VW);
  /* the tallest series goes down first, so a small one is never buried under a big one's area */
  const order = series.map((s, j) => ({ id: s.id, color: s.color, v: vals[j], peak: Math.max(0, ...vals[j]) })).sort((a, b) => b.peak - a.peak);
  const at = hov && hov.i >= 0 && hov.i < n ? hov.i : -1, tipSub = at >= 0 && sub ? sub(at) : "";
  const dayName = (i: number, mode: "short" | "long") => (i === n - 1 ? "Today" : fmtDay(ats[i], mode));
  const said = (i: number) => `${dayName(i, "long")}: ${totals[i] ? `${format(totals[i])} ${noun}` : "nothing"}`;

  const near = (ev: PointerEvent) => {
    const r = plot.current!.getBoundingClientRect(), rel = clamp((ev.clientX - r.left) / Math.max(1, r.width));
    setHov({ i: n > 1 ? Math.round(rel * (n - 1)) : 0, x: ev.clientX - r.left, y: ev.clientY - r.top });
  };
  const onKey = (ev: KeyboardEvent) => {
    const step = ev.key === "ArrowLeft" ? -1 : ev.key === "ArrowRight" ? 1 : 0;
    if (ev.key === "Escape") { if (hov) { ev.stopPropagation(); setHov(null); } return; }
    const to = ev.key === "Home" ? 0 : ev.key === "End" ? n - 1 : step ? Math.min(n - 1, Math.max(0, (at < 0 ? (step > 0 ? -1 : n) : at) + step)) : -1;
    if (to < 0 || idle) return;
    ev.preventDefault();
    setHov({ i: to, x: xOf(to) * plot.current!.clientWidth, y: 0, keys: true });
  };
  /* 12px off the pointer, flipped to the other side when it would leave the plot */
  useLayoutEffect(() => {
    const t = tipEl.current, p = plot.current;
    if (!t || !p || !hov) return;
    const w = t.offsetWidth, h = t.offsetHeight, pw = p.clientWidth, ph = p.clientHeight;
    const x = hov.x + 12 + w > pw ? hov.x - 12 - w : hov.x + 12, y = hov.keys ? 0 : Math.min(hov.y + 12, ph - h);
    t.style.transform = `translate(${Math.round(Math.min(Math.max(0, x), Math.max(0, pw - w)))}px,${Math.round(Math.max(-8, y))}px)`;
  }, [hov, k, n]);

  const mid = n > 2 ? Math.floor((n - 1) / 2) : -1;
  return (
    <div class={"uc" + (idle ? " idle" : "")}>
      <div class="uc-frame">
        <div class="uc-grid" aria-hidden="true">
          {(idle ? [3, 2, 1, 0] : ticks).map((v) => <span key={v} data-v={idle ? "" : format(v)} />)}
        </div>
        {idle ? <p class="uc-note" role="status">{note || "Nothing to show yet."}</p> : (
          <div class="uc-plot" ref={plot} tabindex={0} role="group" aria-label={label + ". Left and Right arrows read each day."}
            onPointerMove={near} onPointerDown={near} onPointerLeave={(ev) => { if (ev.pointerType === "mouse") setHov(null); }}
            onKeyDown={onKey} onBlur={() => setHov(null)}>
            {/* the areas on their own: they are seen through dots (dither.css), and the lines are not */}
            {["areas", "lines"].map((part) => (
              <svg class={"uc-svg " + part} key={k + n + part} viewBox={`0 0 ${VW} ${VH}`} preserveAspectRatio="none" aria-hidden="true">
                {order.map(({ id, color, v }) => {
                  const ys = v.map((y) => yOf(y) * VH), fill = part === "areas" && curve(xs, ys);
                  /* a stretch with nothing used is left to the baseline, so idle series do not pile their colours on it */
                  const d = part === "areas" ? fill && `${fill}L${VW},${VH}L0,${VH}Z` : curve(xs, ys, (i) => !v[i] && !v[i + 1]);
                  return d && <path key={id} class={part === "areas" ? "uc-area" : "uc-line"} style={{ "--c": color }} d={d} vector-effect={part === "lines" ? "non-scaling-stroke" : undefined} />;
                })}
              </svg>
            ))}
            {n === 1 && order.map(({ id, color, v }) => <i key={id} class="uc-dot" style={{ left: "50%", top: yOf(v[0]) * 100 + "%", background: color }} />)}
            {at >= 0 && <>
              <span class="uc-cross" style={{ left: xOf(at) * 100 + "%" }} />
              {order.filter(({ v }) => v[at] > 0).map(({ id, color, v }) => <i key={id} class="uc-dot" style={{ left: xOf(at) * 100 + "%", top: yOf(v[at]) * 100 + "%", background: color }} />)}
              <div class="uc-tip" ref={tipEl} role="presentation">
                <b>{dayName(at, "long")}</b>
                {tipSub && <span class="uc-tip-sub">{tipSub}</span>}
                {!totals[at] && <span class="uc-tip-sub">{quiet}</span>}
                {series.filter((_, j) => vals[j][at] > 0).map((s, _j) => (
                  <span key={s.id} class="uc-tip-row"><i class="us-sw" style={{ background: s.color }} />{s.name}<em>{format(s.values[at])}</em></span>
                ))}
                {series.length > 1 && totals[at] > 0 && <span class="uc-tip-row total">Total<em>{format(totals[at])}</em></span>}
              </div>
            </>}
            <span class="uc-sr" aria-live="polite">{at >= 0 && hov?.keys ? said(at) : ""}</span>
          </div>
        )}
      </div>
      <div class="uc-x" aria-hidden="true">
        {!idle && n > 0 && <span>{dayName(0, "short")}</span>}
        {!idle && mid > 0 && <span class="mid" style={{ left: xOf(mid) * 100 + "%" }}>{dayName(mid, "short")}</span>}
        {!idle && n > 1 && <span class="today">Today</span>}
      </div>
      {!idle && <div class="uc-sr"><table>
        <caption>{label}</caption>
        <thead><tr><th scope="col">Day</th>{series.map((s) => <th scope="col" key={s.id}>{s.name}</th>)}{series.length > 1 && <th scope="col">Total</th>}</tr></thead>
        <tbody>{ats.map((t, i) => <tr key={t}><th scope="row">{dayName(i, "long")}</th>{series.map((s) => <td key={s.id}>{format(s.values[i])}</td>)}{series.length > 1 && <td>{format(totals[i])}</td>}</tr>)}</tbody>
      </table></div>}
    </div>
  );
}

/* AI usage: one series per AI, with the day's turns and cost as the tooltip's second line. */
export function Days({ days, ais, metric, label, note }: { days: UsageDay[]; ais: string[]; metric: UsageMetric; label: string; note?: string }) {
  const series: Series[] = ais.map((id) => ({ id, name: aiName(id), color: aiColor(id), values: days.map((d) => metricValue(d.by[id], metric)) }));
  const sub = (i: number) => {
    const turns = ais.reduce((a, id) => a + (days[i].by[id]?.turns || 0), 0), cost = ais.reduce((a, id) => a + (days[i].by[id]?.cost || 0), 0);
    return turns > 0 && metric !== "turns" ? `${turns} ${turns === 1 ? "turn" : "turns"}${cost > 0 && metric !== "cost" ? " · $" + cost.toFixed(2) : ""}` : "";
  };
  return <DayChart ats={days.map((d) => d.at)} series={series} k={metric} label={label} note={note} format={(v) => formatMetric(v, metric)}
    noun={METRIC_NOUN[metric]} floor={metric === "cost" ? 0.01 : 1} sub={sub} />;
}

/* Each part's share of the window as one segmented bar; the legend under it is its key. A part is an AI unless it
   brings its own name and colour (a service or an account in Socials). */
export function ShareBar({ parts, label }: { parts: { id: string; value: number; said: string; name?: string; color?: string }[]; label: string }) {
  const sum = parts.reduce((a, p) => a + p.value, 0);
  if (!(sum > 0)) return null;
  const name = (p: { id: string; name?: string }) => p.name || aiName(p.id);
  return (
    <div class="us-share" role="img" aria-label={label + ": " + parts.filter((p) => p.value > 0).map((p) => `${name(p)} ${Math.round((p.value / sum) * 100)}%`).join(", ")}>
      {parts.filter((p) => p.value > 0).map((p) => <i key={p.id} style={{ flex: `${(p.value / sum) * 100} 1 0`, background: p.color || aiColor(p.id) }} title={`${name(p)} · ${p.said} · ${Math.round((p.value / sum) * 100)}%`} />)}
    </div>
  );
}
