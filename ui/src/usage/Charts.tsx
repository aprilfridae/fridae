/* Stats' quota limit bars (LimitWindows, useNow) and the daily activity chart: DayChart draws any set of series
   (AIs in AI usage, services or accounts in Socials); Days is the AI-usage form of it. */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import type { UsageDay } from "../store";
import { aiName } from "../ai";
import { PACE, formatResetsAt, formatResetsIn, paceOf, paceRemainingPercent, remainingPercent, type Win } from "./limits";
import { formatMetric, metricValue, type UsageMetric } from "./usage";
import { stroke } from "../ui/icons";
import { dayAt, GAP, ring } from "./ring";
import { stage } from "./stage";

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

/* In usage.css, for dark and light: told apart with every kind of colour vision, which the theme's own accent was not. */
const AI_COLORS: Record<string, string> = {
  claude: "var(--ai-claude)", gemini: "var(--ai-gemini)", chatgpt: "var(--ai-chatgpt)", cursor: "var(--ai-cursor)", opencode: "var(--ai-opencode)",
};
export const aiColor = (id: string) => AI_COLORS[id] || "var(--dim)";
/* The same five colours by position, for series that are not AIs (services and accounts in Socials). */
export const SERIES_COLORS = [AI_COLORS.claude, AI_COLORS.gemini, AI_COLORS.chatgpt, AI_COLORS.cursor, AI_COLORS.opencode];
export const seriesColor = (i: number) => SERIES_COLORS[i % SERIES_COLORS.length];

const fmtDay = (at: number, mode: "short" | "long") => new Date(at * 1000).toLocaleDateString([],
  mode === "long" ? { weekday: "long", day: "numeric", month: "long" } : { month: "short", day: "numeric" });

const METRIC_NOUN: Record<UsageMetric, string> = { turns: "turns", cost: "est. API value", total: "total tokens", new: "new tokens" };
export type Series = { id: string; name: string; color: string; values: number[] };

/* The window's days as a ring (ring.ts), the sum in its middle and what each series has of it beside it. A day that is
   pointed at, or gone to with Left and Right, is shown instead of the sum everywhere. `note`: no ring, but a line of words.
   `ats` is each day's start, `sub` an optional second line for a day. `pick`: a series can be chosen, with what that does. */
export function DayChart({ ats, series, k, label, note, format, noun, sub, quiet = "Nothing used", pick, pickTip }: {
  ats: number[]; series: Series[]; k: string; label: string; note?: string; format: (v: number) => string; noun: string;
  sub?: (i: number) => string; quiet?: string; pick?: (id: string) => void; pickTip?: (name: string) => string;
}) {
  const [day, setDay] = useState(-1), [keys, setKeys] = useState(false);
  const canvas = useRef<HTMLCanvasElement>(null), live = useRef<ReturnType<typeof stage> | null>(null);
  const n = ats.length, idle = !!note || !n, at = day < n ? day : -1;
  /* the biggest is at the root on every day, and first beside the ring */
  const rows = series.map((s) => ({ ...s, all: s.values.reduce((a, b) => a + b, 0) })).filter((s) => s.all > 0).sort((a, b) => b.all - a.all);
  const totals = ats.map((_, i) => rows.reduce((a, s) => a + (s.values[i] || 0), 0)), all = totals.reduce((a, b) => a + b, 0);
  const peak = Math.max(0, ...totals), peakAt = totals.indexOf(peak), used = totals.filter((v) => v > 0).length;
  const dayName = (i: number, mode: "short" | "long") => (i === n - 1 ? "Today" : fmtDay(ats[i], mode));
  const said = (i: number) => `${dayName(i, "long")}: ${totals[i] ? `${format(totals[i])} ${noun}` : "nothing"}`;
  const now = at >= 0 ? totals[at] : all, more = at >= 0 && sub ? sub(at) : "";

  useLayoutEffect(() => {
    if (!canvas.current) return;
    const l = (live.current = stage(canvas.current, ring));
    return () => { l.leave(); live.current = null; };
  }, [idle]);
  const drawn = JSON.stringify([k, peak, rows.map((r) => [r.color, r.values])]);
  useLayoutEffect(() => { if (!idle) live.current?.show({ values: rows.map((r) => r.values), colors: rows.map((r) => r.color), top: peak || 1 }); }, [drawn, idle]);

  const go = (i: number, x = 0, y = 0, byKeys = false) => { setDay(i); setKeys(byKeys); live.current?.point(i, x, y); };
  const near = (ev: PointerEvent) => {
    const r = canvas.current!.getBoundingClientRect(), x = ev.clientX - r.left - r.width / 2, y = ev.clientY - r.top - r.height / 2;
    const i = Math.hypot(x, y) < 14 ? -1 : Math.floor(dayAt(Math.atan2(y, x), n));
    go(i, x, y);
  };
  const onKey = (ev: KeyboardEvent) => {
    const step = ev.key === "ArrowLeft" ? -1 : ev.key === "ArrowRight" ? 1 : 0;
    if (ev.key === "Escape") { if (at >= 0) { ev.stopPropagation(); go(-1); } return; }
    const to = ev.key === "Home" ? 0 : ev.key === "End" ? n - 1 : step ? Math.min(n - 1, Math.max(0, (at < 0 ? (step > 0 ? -1 : n) : at) + step)) : -1;
    if (to < 0 || idle) return;
    ev.preventDefault();
    const a = -Math.PI / 2 + GAP / 2 + ((Math.PI * 2 - GAP) * (to + 0.5)) / n;
    go(to, Math.cos(a) * 100, Math.sin(a) * 100, true);
  };
  if (idle) return <div class="ur idle"><p class="uc-note" role="status">{note || "Nothing to show yet."}</p></div>;
  const facts: [string, string, string][] = [
    ["Biggest day", format(peak), dayName(peakAt, "short")],
    ["A day, on average", format(Math.round(all / Math.max(1, used))), "when used"],
    ["Days used", `${used}`, `of ${n}`],
  ];
  return (
    <div class="ur">
      <div class="ur-ring" tabindex={0} role="group" aria-label={label + ". Left and Right arrows read each day."}
        onPointerMove={near} onPointerDown={near} onPointerLeave={(ev) => { if (ev.pointerType === "mouse") go(-1); }} onKeyDown={onKey} onBlur={() => go(-1)}>
        <canvas ref={canvas} aria-hidden="true" />
        <span class="ur-ends" aria-hidden="true"><i>Today</i><i>{dayName(0, "short")}</i></span>
        <div class="ur-mid" aria-hidden="true"><b>{now || at < 0 ? format(now) : "0"}</b><span>{at >= 0 ? (at === n - 1 ? "Today" : fmtDay(ats[at], "short")) : `last ${n} days`}</span></div>
        <span class="uc-sr" aria-live="polite">{at >= 0 && keys ? said(at) : ""}</span>
      </div>
      <div class="ur-side">
        {rows.length > 1 && <ul class="ur-rows" aria-label={label}>{rows.map((r) => {
          const v = at >= 0 ? r.values[at] || 0 : r.all, share = now ? v / now : 0;
          const inside = <><i class="us-sw" style={{ background: r.color }} aria-hidden="true" /><span>{r.name}</span><span class="ur-bar" aria-hidden="true"><i style={{ width: share * 100 + "%", "--c": r.color }} /></span><em>{v ? format(v) : "–"}</em></>;
          return <li key={r.id} class={v ? "" : "off"}>{pick ? <button type="button" title={pickTip?.(r.name)} onClick={() => pick(r.id)}>{inside}</button> : <div>{inside}</div>}</li>;
        })}</ul>}
        <dl class="ur-facts">{facts.map(([name, v, small]) => <div key={name}><dt>{name}</dt><dd>{v}<small>{small}</small></dd></div>)}</dl>
        <p class="ur-day">{at >= 0 ? (totals[at] ? more : quiet) : ""}</p>
      </div>
      <div class="uc-sr"><table>
        <caption>{label}</caption>
        <thead><tr><th scope="col">Day</th>{series.map((s) => <th scope="col" key={s.id}>{s.name}</th>)}{series.length > 1 && <th scope="col">Total</th>}</tr></thead>
        <tbody>{ats.map((t, i) => <tr key={t}><th scope="row">{dayName(i, "long")}</th>{series.map((s) => <td key={s.id}>{format(s.values[i])}</td>)}{series.length > 1 && <td>{format(totals[i])}</td>}</tr>)}</tbody>
      </table></div>
    </div>
  );
}

/* AI usage: one series per AI, with the day's turns and cost as the tooltip's second line. */
export function Days({ days, ais, metric, label, note, pick }: { days: UsageDay[]; ais: string[]; metric: UsageMetric; label: string; note?: string; pick?: (id: string) => void }) {
  const series: Series[] = ais.map((id) => ({ id, name: aiName(id), color: aiColor(id), values: days.map((d) => metricValue(d.by[id], metric)) }));
  const sub = (i: number) => {
    const turns = ais.reduce((a, id) => a + (days[i].by[id]?.turns || 0), 0), cost = ais.reduce((a, id) => a + (days[i].by[id]?.cost || 0), 0);
    return turns > 0 && metric !== "turns" ? `${turns} ${turns === 1 ? "turn" : "turns"}${cost > 0 && metric !== "cost" ? " · $" + cost.toFixed(2) : ""}` : "";
  };
  return <DayChart ats={days.map((d) => d.at)} series={series} k={metric} label={label} note={note} format={(v) => formatMetric(v, metric)}
    noun={METRIC_NOUN[metric]} sub={sub} pick={pick} pickTip={(name) => `Show ${name} only`} />;
}
