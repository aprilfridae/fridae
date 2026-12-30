/* Settings, System, Cleanup: disk usage by category, safe cleanup with confirmation,
   opt-in categories (with per-worktree ticks for dirty/unpushed trees), and automatic 5-day / low-disk schedule. */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell } from "../store";
import { ago, quiet } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { Fold } from "./Fold";
import { whenShown } from "./state";
import { ModalShell } from "../sidebar/DeleteChat";

export type DiskInfo = { free_bytes: number; total_bytes: number; used_bytes: number; mount: string };
export type CleanupItem = {
  id: string;
  label: string;
  detail: string;
  path: string;
  bytes: number;
  kind: "path" | "worktree" | "docker_image";
  dirty: boolean;
  unpushed_commits: number;
  needs_individual_tick: boolean;
  warning?: string;
};
export type CategoryReport = {
  id: string;
  title: string;
  desc: string;
  safe: boolean;
  available: boolean;
  note?: string;
  bytes: number;
  default_bytes: number;
  item_count: number;
  skipped_count: number;
  items: CleanupItem[];
};
export type CleanupSettings = {
  auto_enabled: boolean;
  interval_days: number;
  low_disk_gb: number;
  last_run_at: number | null;
  last_freed_bytes: number;
  last_trigger: string | null;
};
export type CleanupLogEntry = {
  timestamp: number;
  trigger: string;
  dry_run: boolean;
  categories: string[];
  freed_bytes: number;
  removed_count: number;
  skipped_count: number;
  errors: string[];
};
export type ScanResponse = {
  ok: boolean;
  dry_run: boolean;
  scanned_at: number;
  disk: DiskInfo;
  safe_total_bytes: number;
  opt_in_total_bytes: number;
  categories: CategoryReport[];
  settings: CleanupSettings;
  recent_logs: CleanupLogEntry[];
};

type State = {
  data: ScanResponse | null;
  loading: boolean;
  err: string;
  notice: string;
};

const state = cell<State>({ data: null, loading: false, err: "", notice: "" });
let asked = false;

export function fmtBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let v = bytes, i = 0;
  while (v >= 1024 && i < units.length - 1) { v /= 1024; i++; }
  return `${v >= 100 || i === 0 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2)} ${units[i]}`;
}

function triggerLabel(t: string | null | undefined): string {
  if (t === "scheduled") return "Scheduled";
  if (t === "low_disk") return "Low disk";
  if (t === "manual") return "Manual";
  return t || "Automatic";
}

function plural(n: number, one: string, many = one + "s"): string {
  return `${n} ${n === 1 ? one : many}`;
}

async function scan(keepNotice = false) {
  const cur = state.get();
  state.set({ ...cur, loading: true, err: "", notice: keepNotice ? cur.notice : "" });
  const r = await quiet("/api/cleanup/scan");
  if (r && r.ok && Array.isArray(r.categories)) {
    state.set({ ...state.get(), data: r as ScanResponse, loading: false, err: "" });
  } else {
    state.set({
      ...state.get(),
      loading: false,
      err: r?.error || "Could not scan disk usage right now.",
    });
  }
}

whenShown(["cleanup"], () => void scan(true));

type ConfirmMode = null | "safe" | "optin";

export function Cleanup() {
  const st = state.use();
  const data = st.data;
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [optPicked, setOptPicked] = useState<Record<string, boolean>>({});
  const [wtPicked, setWtPicked] = useState<Record<string, boolean>>({});
  const [confirmMode, setConfirmMode] = useState<ConfirmMode>(null);
  const [running, setRunning] = useState(false);
  const [confirmErr, setConfirmErr] = useState("");
  const [intervalInput, setIntervalInput] = useState("5");
  const [lowDiskInput, setLowDiskInput] = useState("5");
  const [savingSched, setSavingSched] = useState(false);
  const [schedNote, setSchedNote] = useState("");
  const modalWrap = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!asked) { asked = true; void scan(); }
  }, []);

  useEffect(() => {
    if (!data?.settings) return;
    setIntervalInput(String(data.settings.interval_days));
    setLowDiskInput(String(data.settings.low_disk_gb));
  }, [data?.settings?.interval_days, data?.settings?.low_disk_gb]);

  const safeCats = (data?.categories || []).filter((c) => c.safe);
  const optCats = (data?.categories || []).filter((c) => !c.safe);
  const disk = data?.disk;
  const settings = data?.settings;
  const logs = data?.recent_logs || [];

  const safeTotal = data?.safe_total_bytes || 0;
  const optTotal = data?.opt_in_total_bytes || 0;

  // Compute exact selected opt-in summary (category ticks cover clean items; warned worktrees need individual ticks).
  const selectedOptCats: string[] = [];
  const selectedWarnedWts: CleanupItem[] = [];
  let selectedOptBytes = 0;
  let selectedOptItems = 0;

  for (const cat of optCats) {
    if (!cat.available) continue;
    const catOn = !!optPicked[cat.id];
    if (cat.id === "stale_worktrees") {
      if (catOn) {
        selectedOptCats.push(cat.id);
        for (const it of cat.items) {
          if (!it.needs_individual_tick) {
            selectedOptBytes += it.bytes;
            selectedOptItems += 1;
          }
        }
      }
      for (const it of cat.items) {
        if (it.needs_individual_tick && wtPicked[it.id]) {
          selectedWarnedWts.push(it);
          selectedOptBytes += it.bytes;
          selectedOptItems += 1;
        }
      }
    } else if (catOn && cat.item_count > 0) {
      selectedOptCats.push(cat.id);
      selectedOptBytes += cat.bytes;
      selectedOptItems += cat.item_count;
    }
  }

  const toggleExpand = (id: string) => setExpanded((m) => ({ ...m, [id]: !m[id] }));
  const toggleOpt = (id: string, on: boolean) => setOptPicked((m) => ({ ...m, [id]: on }));
  const toggleWt = (id: string, on: boolean) => setWtPicked((m) => ({ ...m, [id]: on }));

  const saveSchedule = async (patch: Partial<{ auto_enabled: boolean; interval_days: number; low_disk_gb: number }>) => {
    setSavingSched(true);
    setSchedNote("");
    let r: any = null;
    try { r = await api("/api/cleanup/settings", patch); } catch {}
    setSavingSched(false);
    if (!r?.ok) {
      setSchedNote(r?.error || "Could not save cleanup schedule.");
      return;
    }
    if (data && r.settings) {
      state.set({ ...state.get(), data: { ...data, settings: r.settings } });
    }
    setSchedNote("Saved.");
  };

  const commitInterval = () => {
    const n = parseInt(intervalInput, 10);
    if (!Number.isFinite(n) || n < 1 || n > 90) {
      setSchedNote("Enter an interval between 1 and 90 days.");
      if (settings) setIntervalInput(String(settings.interval_days));
      return;
    }
    if (settings && n === settings.interval_days) return;
    void saveSchedule({ interval_days: n });
  };

  const commitLowDisk = () => {
    const n = parseFloat(lowDiskInput);
    if (!Number.isFinite(n) || n < 1 || n > 50) {
      setSchedNote("Enter a low-disk threshold between 1 and 50 GB.");
      if (settings) setLowDiskInput(String(settings.low_disk_gb));
      return;
    }
    const rounded = Math.round(n * 10) / 10;
    if (settings && rounded === settings.low_disk_gb) return;
    void saveSchedule({ low_disk_gb: rounded });
  };

  const openConfirm = (mode: ConfirmMode) => {
    setConfirmErr("");
    setConfirmMode(mode);
  };

  const runConfirmed = async () => {
    if (!confirmMode || running) return;
    setRunning(true);
    setConfirmErr("");
    const payload = confirmMode === "safe"
      ? { dry_run: false, confirm: "cleanup", include_safe: true, opt_in: [], approved_worktrees: [] }
      : {
          dry_run: false,
          confirm: "cleanup",
          include_safe: false,
          opt_in: selectedOptCats,
          approved_worktrees: selectedWarnedWts.map((w) => w.id),
        };
    let r: any = null;
    try { r = await api("/api/cleanup/run", payload); } catch {}
    setRunning(false);
    if (!r || (r.ok === false && !r.removed_count)) {
      setConfirmErr(r?.error || (Array.isArray(r?.errors) && r.errors[0]) || "Cleanup could not finish.");
      return;
    }
    setConfirmMode(null);
    if (confirmMode === "optin") {
      setOptPicked({});
      setWtPicked({});
    }
    const msg = `Freed ${fmtBytes(Number(r.freed_bytes) || 0)} (${plural(Number(r.removed_count) || 0, "item")} removed${r.skipped_count ? `, ${r.skipped_count} skipped` : ""}).`;
    state.set({ ...state.get(), notice: msg });
    await scan(true);
  };

  // Storage bar proportions
  const totalDisk = Math.max(disk?.total_bytes || 0, 1);
  const freeDisk = disk?.free_bytes || 0;
  const usedDisk = disk?.used_bytes || 0;
  const safePct = Math.min(100, (safeTotal / totalDisk) * 100);
  const optPct = Math.min(100 - safePct, (optTotal / totalDisk) * 100);
  const otherUsed = Math.max(0, usedDisk - safeTotal - optTotal);
  const otherPct = Math.min(100 - safePct - optPct, (otherUsed / totalDisk) * 100);
  const lowDiskBytes = (settings?.low_disk_gb ?? 5) * 1_000_000_000;
  const isLowDisk = disk ? freeDisk > 0 && freeDisk < lowDiskBytes : false;

  const confirmBytes = confirmMode === "safe" ? safeTotal : selectedOptBytes;
  const confirmRows = confirmMode === "safe"
    ? safeCats.filter((c) => c.item_count > 0).map((c) => ({ label: c.title, detail: plural(c.item_count, "item"), bytes: c.bytes }))
    : [
        ...optCats
          .filter((c) => selectedOptCats.includes(c.id))
          .map((c) => ({
            label: c.title,
            detail: c.id === "stale_worktrees"
              ? `${plural(c.items.filter((i) => !i.needs_individual_tick).length, "clean worktree")}`
              : plural(c.item_count, "item"),
            bytes: c.id === "stale_worktrees" ? c.default_bytes : c.bytes,
          }))
          .filter((r) => r.bytes > 0),
        ...selectedWarnedWts.map((w) => ({
          label: w.label,
          detail: w.warning || "Individually ticked worktree",
          bytes: w.bytes,
        })),
      ];

  return <>
    <Group
      id="set-cleanup-disk"
      find="cleanup disk space storage leftovers free"
      title="Disk space"
      act={<button type="button" class="pill sm" id="dc-rescan" disabled={st.loading || running} onClick={() => void scan()}>{st.loading ? "Scanning…" : "Rescan"}</button>}
    >
      <div class="sr dc-summary">
        <div class="cl-counts" role="list">
          <div class={"cl-count" + (isLowDisk ? " dc-warn" : "")} role="listitem">
            <b id="dc-free-val">{disk ? fmtBytes(freeDisk) : "—"}</b>
            <span>{disk ? `free of ${fmtBytes(disk.total_bytes)}` : "free disk space"}</span>
          </div>
          <div class="cl-count" role="listitem">
            <b id="dc-safe-val">{data ? fmtBytes(safeTotal) : "—"}</b>
            <span>safe leftovers</span>
          </div>
          <div class="cl-count" role="listitem">
            <b id="dc-opt-val">{data ? fmtBytes(optTotal) : "—"}</b>
            <span>optional cleanup</span>
          </div>
        </div>
        {disk && disk.total_bytes > 0 && <>
          <div class="dc-bar" role="img" aria-label={`Disk usage: ${fmtBytes(freeDisk)} free, ${fmtBytes(safeTotal)} safe leftovers, ${fmtBytes(optTotal)} optional`}>
            <span class="dc-seg-used" style={{ width: `${otherPct.toFixed(2)}%` }} />
            {safeTotal > 0 && <span class="dc-seg-safe" style={{ width: `${Math.max(safePct, 0.8).toFixed(2)}%` }} />}
            {optTotal > 0 && <span class="dc-seg-opt" style={{ width: `${Math.max(optPct, 0.8).toFixed(2)}%` }} />}
          </div>
          <div class="dc-legend">
            <span><i class="dc-sw-used" />Other used</span>
            <span><i class="dc-sw-safe" />Safe leftovers</span>
            <span><i class="dc-sw-opt" />Optional</span>
            <span><i class="dc-sw-free" />Free</span>
          </div>
        </>}
      </div>
      <SettingsRow
        id="set-cleanup-safe-action"
        title="Clean up safe leftovers"
        desc="Removes only the safe categories below. Never deletes music or audio, open chats, chats.db, attachments, the live install, or the newest rollback."
        ctl={
          <button
            type="button"
            class="pill main"
            id="dc-clean-safe"
            disabled={st.loading || running || safeTotal === 0}
            onClick={() => openConfirm("safe")}
          >
            {safeTotal > 0 ? `Clean up (${fmtBytes(safeTotal)})` : "Clean up"}
          </button>
        }
      >
        {st.notice && <p class="sr-status" role="status">{st.notice}</p>}
        {st.err && <p class="sub sk-err" role="alert">{st.err}</p>}
      </SettingsRow>
    </Group>

    <Group id="set-cleanup-safe" find="safe logs releases deploy caches cargo uv pnpm playwright codemap" title="Safe to remove">
      {!data && st.loading && <div class="sr"><p class="sub" role="status">Scanning fridae folders (dry run)…</p></div>}
      {safeCats.map((cat) => {
        const open = !!expanded[cat.id];
        return (
          <div class="sr dc-cat" key={cat.id} data-cat={cat.id}>
            <div class="sr-in">
              <div class="sr-text">
                <h3>{cat.title}</h3>
                <p>{cat.desc}</p>
              </div>
              <div class="sr-ctl dc-cat-ctl">
                <span class="dc-size">{fmtBytes(cat.bytes)}</span>
                <span class="dc-meta">{cat.item_count ? plural(cat.item_count, "item") : "Clean"}</span>
                {cat.item_count > 0 && (
                  <button type="button" class="pill sm" aria-expanded={open} onClick={() => toggleExpand(cat.id)}>
                    {open ? "Hide" : "Details"}
                  </button>
                )}
              </div>
            </div>
            {open && cat.items.length > 0 && (
              <ul class="dc-items">
                {cat.items.slice(0, 40).map((it) => (
                  <li key={it.id}>
                    <div class="dc-item-info"><b>{it.label}</b><small>{it.detail}</small></div>
                    <span class="dc-item-size">{fmtBytes(it.bytes)}</span>
                  </li>
                ))}
                {cat.items.length > 40 && <li class="dc-more">and {cat.items.length - 40} more…</li>}
              </ul>
            )}
          </div>
        );
      })}
    </Group>

    <Group id="set-cleanup-optin" find="optional turns undo worktrees weights docker images" title="Optional cleanup">
      <div class="sr dc-opt-note">
        <p class="sub">Never removed automatically. Tick only what you want to remove.</p>
      </div>
      {optCats.map((cat) => {
        const isWt = cat.id === "stale_worktrees";
        const cleanItems = isWt ? cat.items.filter((i) => !i.needs_individual_tick) : cat.items;
        const warnedItems = isWt ? cat.items.filter((i) => i.needs_individual_tick) : [];
        const canTickCat = cat.available && cleanItems.length > 0;
        const open = !!expanded[cat.id];
        return (
          <div class="sr dc-cat" key={cat.id} data-cat={cat.id}>
            <div class="sr-in">
              <label class={"dc-check-row" + (!canTickCat ? " muted" : "")}>
                <input
                  type="checkbox"
                  id={"dc-opt-" + cat.id}
                  checked={!!optPicked[cat.id]}
                  disabled={!canTickCat || running}
                  onChange={(ev) => toggleOpt(cat.id, (ev.currentTarget as HTMLInputElement).checked)}
                />
                <div class="sr-text">
                  <h3>{cat.title}</h3>
                  <p>{cat.available ? cat.desc : (cat.note || cat.desc)}</p>
                  {isWt && warnedItems.length > 0 && (
                    <p class="dc-wt-hint">
                      {plural(cleanItems.length, "clean worktree")} ({fmtBytes(cat.default_bytes)}) covered by this box · {plural(warnedItems.length, "worktree")} with uncommitted changes or unpushed commits skipped unless ticked below.
                    </p>
                  )}
                </div>
              </label>
              <div class="sr-ctl dc-cat-ctl">
                <span class="dc-size">{cat.available ? fmtBytes(cat.bytes) : "—"}</span>
                <span class="dc-meta">{!cat.available ? "Unavailable" : cat.item_count ? plural(cat.item_count, "item") : "None"}</span>
                {cleanItems.length > 0 && (
                  <button type="button" class="pill sm" aria-expanded={open} onClick={() => toggleExpand(cat.id)}>
                    {open ? "Hide" : "Details"}
                  </button>
                )}
              </div>
            </div>

            {isWt && warnedItems.length > 0 && (
              <div class="dc-warned-box" role="group" aria-label="Worktrees needing individual confirmation">
                {warnedItems.map((it) => (
                  <label class="dc-warned-row" key={it.id}>
                    <input
                      type="checkbox"
                      checked={!!wtPicked[it.id]}
                      disabled={running}
                      onChange={(ev) => toggleWt(it.id, (ev.currentTarget as HTMLInputElement).checked)}
                    />
                    <div class="dc-item-info">
                      <b>
                        <span>{it.label}</span>
                        {it.warning && <span class="hi-flag">{it.warning}</span>}
                      </b>
                      <small>{it.detail}</small>
                    </div>
                    <span class="dc-item-size">{fmtBytes(it.bytes)}</span>
                  </label>
                ))}
              </div>
            )}

            {open && cleanItems.length > 0 && (
              <ul class="dc-items">
                {cleanItems.slice(0, 40).map((it) => (
                  <li key={it.id}>
                    <div class="dc-item-info"><b>{it.label}</b><small>{it.detail}</small></div>
                    <span class="dc-item-size">{fmtBytes(it.bytes)}</span>
                  </li>
                ))}
                {cleanItems.length > 40 && <li class="dc-more">and {cleanItems.length - 40} more…</li>}
              </ul>
            )}
          </div>
        );
      })}
      <SettingsRow
        id="set-cleanup-optin-action"
        title="Remove selected optional items"
        desc={selectedOptItems > 0
          ? `${plural(selectedOptItems, "item")} selected (${fmtBytes(selectedOptBytes)}). Confirm before anything is deleted.`
          : "Tick an optional category or warned worktree above to remove it."}
        ctl={
          <button
            type="button"
            class="pill"
            id="dc-clean-opt"
            disabled={st.loading || running || selectedOptItems === 0}
            onClick={() => openConfirm("optin")}
          >
            {selectedOptItems > 0 ? `Remove selected (${fmtBytes(selectedOptBytes)})` : "Remove selected"}
          </button>
        }
      />
    </Group>

    <Group id="set-cleanup-auto" find="automatic schedule interval days low disk log" title="Automatic cleanup">
      <SettingsRow
        id="dc-auto-row"
        labelFor="dc-auto"
        title="Automatic safe cleanup"
        desc="Removes only the safe categories on a schedule and early when free disk space drops below your threshold. Never deletes optional items."
        ctl={
          <Switch
            id="dc-auto"
            label="Automatic safe cleanup"
            on={settings ? settings.auto_enabled : true}
            onChange={(on) => void saveSchedule({ auto_enabled: on })}
          />
        }
      />
      <SettingsRow
        id="dc-interval-row"
        labelFor="dc-interval"
        title="Run every"
        desc="Default is 5 days. Applies to safe categories only."
        ctl={
          <div class="dc-num-ctl">
            <input
              type="number"
              class="field dc-num"
              id="dc-interval"
              min={1}
              max={90}
              value={intervalInput}
              disabled={savingSched}
              onInput={(ev) => setIntervalInput((ev.currentTarget as HTMLInputElement).value)}
              onBlur={commitInterval}
              onKeyDown={(ev) => { if (ev.key === "Enter") commitInterval(); }}
            />
            <span class="dc-unit">days</span>
          </div>
        }
      />
      <SettingsRow
        id="dc-lowdisk-row"
        labelFor="dc-lowdisk"
        title="Run early when free disk drops below"
        desc="Triggers an early safe cleanup if available disk space falls below this level."
        ctl={
          <div class="dc-num-ctl">
            <input
              type="number"
              class="field dc-num"
              id="dc-lowdisk"
              min={1}
              max={50}
              step={0.5}
              value={lowDiskInput}
              disabled={savingSched}
              onInput={(ev) => setLowDiskInput((ev.currentTarget as HTMLInputElement).value)}
              onBlur={commitLowDisk}
              onKeyDown={(ev) => { if (ev.key === "Enter") commitLowDisk(); }}
            />
            <span class="dc-unit">GB</span>
          </div>
        }
      >
        {schedNote && <p class="sr-status" role="status">{schedNote}</p>}
      </SettingsRow>
      <SettingsRow
        id="dc-lastrun"
        title="Last cleanup"
        desc={
          settings?.last_run_at
            ? `${ago(settings.last_run_at)} · ${triggerLabel(settings.last_trigger)} · freed ${fmtBytes(settings.last_freed_bytes)}`
            : "No cleanup run yet."
        }
      />
      <Fold id="dc-log-fold" title="Cleanup log" hint={logs.length ? plural(logs.length, "run") : "Empty"}>
        {!logs.length ? (
          <div class="sr"><p class="sub">Every automatic and manual cleanup run is logged here.</p></div>
        ) : (
          <ul class="dc-items dc-logs">
            {logs.map((entry, idx) => (
              <li key={`${entry.timestamp}-${idx}`}>
                <div class="dc-item-info">
                  <b>{triggerLabel(entry.trigger)} · {ago(entry.timestamp)}</b>
                  <small>
                    {entry.categories.length ? entry.categories.join(", ") : "no categories"} · {plural(entry.removed_count, "item")} removed{entry.skipped_count ? `, ${entry.skipped_count} skipped` : ""}
                    {entry.errors.length ? ` · ${plural(entry.errors.length, "error")}` : ""}
                  </small>
                </div>
                <span class="dc-item-size">{fmtBytes(entry.freed_bytes)}</span>
              </li>
            ))}
          </ul>
        )}
      </Fold>
    </Group>

    <ModalShell
      id="dc-confirm"
      on={confirmMode !== null}
      busy={running}
      title={confirmMode === "safe" ? "Clean up safe leftovers?" : "Remove selected optional items?"}
      err={confirmErr}
      descId="dc-confirm-desc"
      okLabel={running ? "Cleaning…" : `Clean up (${fmtBytes(confirmBytes)})`}
      onClose={() => { if (!running) setConfirmMode(null); }}
      onConfirm={() => void runConfirmed()}
      wrapRef={modalWrap}
      getStops={() => [document.getElementById("dc-confirm-no"), document.getElementById("dc-confirm-go")]}
    >
      <p class="sub" id="dc-confirm-desc">
        {confirmMode === "safe"
          ? `This will free about ${fmtBytes(confirmBytes)} from safe categories only. Transcripts in chats.db, attachments, music/audio, open chats, the live install, and the newest rollback are never touched.`
          : `This will permanently remove ${plural(selectedOptItems, "selected optional item")} and free about ${fmtBytes(confirmBytes)}. This cannot be undone.`}
      </p>
      {confirmRows.length > 0 && (
        <ul class="dc-confirm-list">
          {confirmRows.map((row) => (
            <li key={row.label + row.detail}>
              <span><b>{row.label}</b><small>{row.detail}</small></span>
              <span class="dc-item-size">{fmtBytes(row.bytes)}</span>
            </li>
          ))}
        </ul>
      )}
    </ModalShell>
  </>;
}
