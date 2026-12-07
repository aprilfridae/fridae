/* Human-friendly schedule builder for Routines (Interval, Daily, Weekly, Cron, Manual). */
import { useEffect, useState } from "preact/hooks";
import { Segmented } from "../ui/Segmented";
import { formatClockStamp, formatRelativeFuture, previewSchedule, type Schedule } from "./routines";

const WEEKDAYS = [
  { d: 0, short: "Sun", name: "Sunday" },
  { d: 1, short: "Mon", name: "Monday" },
  { d: 2, short: "Tue", name: "Tuesday" },
  { d: 3, short: "Wed", name: "Wednesday" },
  { d: 4, short: "Thu", name: "Thursday" },
  { d: 5, short: "Fri", name: "Friday" },
  { d: 6, short: "Sat", name: "Saturday" },
];

const INTERVAL_PRESETS = [
  { mins: 1, label: "1m" },
  { mins: 5, label: "5m" },
  { mins: 15, label: "15m" },
  { mins: 30, label: "30m" },
  { mins: 60, label: "1h" },
  { mins: 120, label: "2h" },
  { mins: 360, label: "6h" },
  { mins: 720, label: "12h" },
  { mins: 1440, label: "1d" },
];

type Kind = Schedule["kind"];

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

  const switchKind = (kind: Kind) => {
    if (kind === value.kind) return;
    if (kind === "interval") onChange({ kind: "interval", every_minutes: 60 });
    else if (kind === "daily") onChange({ kind: "daily", hour: 9, minute: 0, days: [1, 2, 3, 4, 5] });
    else if (kind === "weekly") onChange({ kind: "weekly", hour: 10, minute: 0, days: [1] });
    else if (kind === "cron") onChange({ kind: "cron", expr: "0 9 * * 1-5" });
    else if (kind === "once") onChange({ kind: "once", at: Math.floor(Date.now() / 1000) + 1800 });
    else onChange({ kind: "manual" });
  };

  const toggleDay = (d: number) => {
    if (value.kind !== "daily" && value.kind !== "weekly") return;
    const cur = new Set(value.days.length === 0 ? [0, 1, 2, 3, 4, 5, 6] : value.days);
    if (cur.has(d)) cur.delete(d); else cur.add(d);
    const sorted = [...cur].sort((a, b) => a - b);
    if (sorted.length === 0) return;
    onChange({ ...value, days: sorted });
  };

  const timeVal = (value.kind === "daily" || value.kind === "weekly") ? `${pad2(value.hour)}:${pad2(value.minute)}` : "09:00";
  const onceLocalVal = (() => {
    if (value.kind !== "once") return "";
    const d = new Date(value.at * 1000);
    return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}T${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
  })();
  const setClock = (raw: string) => {
    if (value.kind !== "daily" && value.kind !== "weekly") return;
    const [hh, mm] = raw.split(":").map((x) => parseInt(x, 10));
    if (Number.isFinite(hh) && Number.isFinite(mm)) {
      onChange({ ...value, hour: Math.max(0, Math.min(23, hh)), minute: Math.max(0, Math.min(59, mm)) });
    }
  };

  return (
    <div class="rt-sched">
      <Segmented<Kind>
        label="Schedule frequency"
        pressed
        value={value.kind}
        onPick={switchKind}
        options={[
          { value: "interval", label: "Interval" },
          { value: "daily", label: "Daily" },
          { value: "weekly", label: "Weekly" },
          { value: "cron", label: "Cron" },
          { value: "once", label: "Once" },
          { value: "manual", label: "Manual" },
        ]}
      />

      {value.kind === "interval" && (
        <div class="rt-sched-body">
          <div class="rt-chips" role="group" aria-label="Interval presets">
            {INTERVAL_PRESETS.map((p) => (
              <button
                type="button"
                key={p.mins}
                aria-pressed={value.every_minutes === p.mins ? "true" : "false"}
                class={"rt-chip" + (value.every_minutes === p.mins ? " on" : "")}
                onClick={() => onChange({ kind: "interval", every_minutes: p.mins })}
              >{p.label}</button>
            ))}
          </div>
          <label class="rt-inline-num">
            <span>Every</span>
            <input
              type="number"
              class="field rt-num-in"
              min={1}
              max={43200}
              value={value.every_minutes}
              onInput={(e) => {
                const n = parseInt((e.target as HTMLInputElement).value, 10);
                if (Number.isFinite(n)) onChange({ kind: "interval", every_minutes: Math.max(1, Math.min(43200, n)) });
              }}
            />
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
              <button type="button" class="rt-link-btn" onClick={() => onChange({ ...value, days: [0, 1, 2, 3, 4, 5, 6] })}>Every day</button>
              <button type="button" class="rt-link-btn" onClick={() => onChange({ ...value, days: [1, 2, 3, 4, 5] })}>Weekdays</button>
              <button type="button" class="rt-link-btn" onClick={() => onChange({ ...value, days: [0, 6] })}>Weekends</button>
            </div>
          </div>
          <div class="rt-chips" role="group" aria-label="Days of the week">
            {WEEKDAYS.map((w) => {
              const all = value.days.length === 0;
              const on = all || value.days.includes(w.d);
              return (
                <button
                  type="button"
                  key={w.d}
                  aria-label={w.name}
                  aria-pressed={on ? "true" : "false"}
                  class={"rt-chip" + (on ? " on" : "")}
                  onClick={() => toggleDay(w.d)}
                >{w.short}</button>
              );
            })}
          </div>
        </div>
      )}

      {value.kind === "cron" && (
        <div class="rt-sched-body">
          <label class="rt-cron-wrap">
            <span class="rt-hint">5-field local cron (minute · hour · day · month · weekday)</span>
            <input
              type="text"
              class="field rt-mono-in"
              placeholder="0 9 * * 1-5"
              value={value.expr}
              onInput={(e) => onChange({ kind: "cron", expr: (e.target as HTMLInputElement).value })}
            />
          </label>
        </div>
      )}

      {value.kind === "once" && (
        <div class="rt-sched-body">
          <label class="rt-time-wrap">
            <span class="rt-hint">Run once at</span>
            <input
              type="datetime-local"
              class="field rt-time-in"
              value={onceLocalVal}
              onChange={(e) => {
                const ts = Math.floor(new Date((e.target as HTMLInputElement).value).getTime() / 1000);
                if (Number.isFinite(ts) && ts > 0) onChange({ kind: "once", at: ts });
              }}
            />
          </label>
        </div>
      )}

      {value.kind === "manual" && (
        <p class="rt-hint">Runs only when you press <b>Run now</b>.</p>
      )}

      <div class={"rt-sched-preview" + (preview.ok ? "" : " is-err")} role="status">
        {preview.ok
          ? (
            <>
              <span>{preview.label || ""}</span>
              {preview.next ? <span class="rt-preview-next">Next: {formatClockStamp(preview.next)} ({formatRelativeFuture(preview.next)})</span> : null}
            </>
          )
          : <span>{preview.err}</span>}
      </div>
    </div>
  );
}
