/* Human-friendly schedule builder for Routines (Interval, Daily, Weekly, Cron, Manual). */
import { useEffect, useState } from "preact/hooks";
import { Segmented } from "../ui/Segmented";
import { formatClockStamp, formatRelativeFuture, previewSchedule, type Schedule } from "./routines";

type Kind = Schedule["kind"];

const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"].map((name, d) => ({
  d, name, short: name.slice(0, 3),
}));

const INTERVAL_PRESETS: [number, string][] = [
  [1, "1m"], [5, "5m"], [15, "15m"], [30, "30m"], [60, "1h"], [120, "2h"], [360, "6h"], [720, "12h"], [1440, "1d"],
];

const KIND_OPTIONS: { value: Kind; label: string }[] = [
  { value: "interval", label: "Interval" },
  { value: "daily", label: "Daily" },
  { value: "weekly", label: "Weekly" },
  { value: "cron", label: "Cron" },
  { value: "once", label: "Once" },
  { value: "manual", label: "Manual" },
];

const QUICK_DAYS: [string, number[]][] = [
  ["Every day", [0, 1, 2, 3, 4, 5, 6]],
  ["Weekdays", [1, 2, 3, 4, 5]],
  ["Weekends", [0, 6]],
];

const DEFAULT_FOR_KIND = (kind: Kind): Schedule => {
  switch (kind) {
    case "interval": return { kind: "interval", every_minutes: 60 };
    case "daily": return { kind: "daily", hour: 9, minute: 0, days: [1, 2, 3, 4, 5] };
    case "weekly": return { kind: "weekly", hour: 10, minute: 0, days: [1] };
    case "cron": return { kind: "cron", expr: "0 9 * * 1-5" };
    case "once": return { kind: "once", at: Math.floor(Date.now() / 1000) + 1800 };
    default: return { kind: "manual" };
  }
};

const pad2 = (n: number) => String(Math.max(0, Math.floor(n))).padStart(2, "0");

export function SchedulePicker({ value, onChange }: { value: Schedule; onChange(next: Schedule): void }) {
  const [preview, setPreview] = useState<{ ok: boolean; label?: string; next?: number | null; err?: string }>({ ok: true });

  useEffect(() => {
    let alive = true;
    const t = setTimeout(async () => {
      const r = await previewSchedule(value);
      if (!alive) return;
      if (r && r.ok) setPreview({ ok: true, label: r.label, next: r.next_run_at });
      else setPreview({ ok: false, err: (r && r.error) || "Invalid schedule" });
    }, 120);
    return () => { alive = false; clearTimeout(t); };
  }, [JSON.stringify(value)]);

  const toggleDay = (d: number) => {
    if (value.kind !== "daily" && value.kind !== "weekly") return;
    const cur = new Set(value.days.length === 0 ? [0, 1, 2, 3, 4, 5, 6] : value.days);
    if (cur.has(d)) cur.delete(d); else cur.add(d);
    const sorted = [...cur].sort((a, b) => a - b);
    if (sorted.length) onChange({ ...value, days: sorted });
  };

  const setClock = (raw: string) => {
    if (value.kind !== "daily" && value.kind !== "weekly") return;
    const [hh, mm] = raw.split(":").map((x) => parseInt(x, 10));
    if (Number.isFinite(hh) && Number.isFinite(mm)) {
      onChange({ ...value, hour: Math.max(0, Math.min(23, hh)), minute: Math.max(0, Math.min(59, mm)) });
    }
  };

  const timeVal = value.kind === "daily" || value.kind === "weekly" ? `${pad2(value.hour)}:${pad2(value.minute)}` : "09:00";
  const onceLocalVal = value.kind === "once"
    ? (() => {
        const d = new Date(value.at * 1000);
        return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}T${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
      })()
    : "";

  return (
    <div class="rt-sched">
      <Segmented<Kind> label="Schedule frequency" pressed value={value.kind}
        onPick={(k) => { if (k !== value.kind) onChange(DEFAULT_FOR_KIND(k)); }} options={KIND_OPTIONS} />

      {value.kind === "interval" && (
        <div class="rt-sched-body">
          <div class="rt-chips" role="group" aria-label="Interval presets">
            {INTERVAL_PRESETS.map(([mins, label]) => (
              <button type="button" key={mins} aria-pressed={value.every_minutes === mins ? "true" : "false"}
                class={"rt-chip" + (value.every_minutes === mins ? " on" : "")}
                onClick={() => onChange({ kind: "interval", every_minutes: mins })}>{label}</button>
            ))}
          </div>
          <label class="rt-inline-num">
            <span>Every</span>
            <input type="number" class="field rt-num-in" min={1} max={43200} value={value.every_minutes}
              onInput={(e) => {
                const n = parseInt((e.target as HTMLInputElement).value, 10);
                if (Number.isFinite(n)) onChange({ kind: "interval", every_minutes: Math.max(1, Math.min(43200, n)) });
              }} />
            <span>minutes</span>
          </label>
        </div>
      )}

      {(value.kind === "daily" || value.kind === "weekly") && (
        <div class="rt-sched-body">
          <div class="rt-sched-row">
            <label class="rt-field-inline">
              <span>Run at</span>
              <input type="time" class="field rt-time-in" value={timeVal} onInput={(e) => setClock((e.target as HTMLInputElement).value)} />
            </label>
            <div class="rt-quick-days">
              {QUICK_DAYS.map(([label, days]) => (
                <button key={label} type="button" class="rt-link-btn" onClick={() => onChange({ ...value, days })}>{label}</button>
              ))}
            </div>
          </div>
          <div class="rt-chips" role="group" aria-label="Days of the week">
            {WEEKDAYS.map((w) => {
              const on = value.days.length === 0 || value.days.includes(w.d);
              return (
                <button type="button" key={w.d} aria-label={w.name} aria-pressed={on ? "true" : "false"}
                  class={"rt-chip" + (on ? " on" : "")} onClick={() => toggleDay(w.d)}>{w.short}</button>
              );
            })}
          </div>
        </div>
      )}

      {value.kind === "cron" && (
        <div class="rt-sched-body">
          <label class="rt-cron-wrap">
            <span class="rt-hint">5-field local cron (minute · hour · day · month · weekday)</span>
            <input type="text" class="field rt-mono-in" placeholder="0 9 * * 1-5" value={value.expr}
              onInput={(e) => onChange({ kind: "cron", expr: (e.target as HTMLInputElement).value })} />
          </label>
        </div>
      )}

      {value.kind === "once" && (
        <div class="rt-sched-body">
          <label class="rt-time-wrap">
            <span class="rt-hint">Run once at</span>
            <input type="datetime-local" class="field rt-time-in" value={onceLocalVal}
              onChange={(e) => {
                const ts = Math.floor(new Date((e.target as HTMLInputElement).value).getTime() / 1000);
                if (Number.isFinite(ts) && ts > 0) onChange({ kind: "once", at: ts });
              }} />
          </label>
        </div>
      )}

      {value.kind === "manual" && <p class="rt-hint">Runs only when you press <b>Run now</b>.</p>}

      <div class={"rt-sched-preview" + (preview.ok ? "" : " is-err")} role="status">
        {preview.ok ? (
          <>
            <span>{preview.label || ""}</span>
            {preview.next ? <span class="rt-preview-next">Next: {formatClockStamp(preview.next)} ({formatRelativeFuture(preview.next)})</span> : null}
          </>
        ) : (
          <span>{preview.err}</span>
        )}
      </div>
    </div>
  );
}
