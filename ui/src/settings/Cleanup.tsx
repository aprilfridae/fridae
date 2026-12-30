/* Settings, System, Cleanup: disk usage summary, aligned safe & opt-in category rows,
   per-worktree individual confirmation for dirty/unpushed trees, and automatic safe-cleanup schedule. */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell } from "../store";
import { ago, quiet } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { Chevron } from "../ui/icons";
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

const SHORT_DESC: Record<string, string> = {
  cli_logs: "Raw Codex and Claude logs from closed chats. Transcripts stay in chats.db.",
  old_releases: "Old release folders and past deploy copies.",
  build_caches: "Cargo targets, codemap, uv, pnpm, and Playwright caches.",
  turns_closed: "Per-turn undo snapshots (work/turns).",
  stale_worktrees: "Closed-chat folders in work/trees.",
  old_weights: "Cached and local trained model weights.",
  docker_images: "Images not used by any container.",
};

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

function shortWarn(it: CleanupItem): string {
  if (it.dirty && it.unpushed_commits > 0) return `Uncommitted · ${it.unpushed_commits} unpushed`;
  if (it.dirty) return "Uncommitted changes";
  if (it.unpushed_commits > 0) return `${it.unpushed_commits} unpushed`;
  return it.warning || "Needs review";
}

function splitLabel(label: string): [string, string] {
  const slash = label.lastIndexOf("/");
  if (slash <= 0) return [label, ""];
  return [label.slice(slash + 1), label.slice(0, slash)];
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
  const [warnedOpen, setWarnedOpen] = useState(false);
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
      setSchedNote("Enter 1 to 90 days.");
      if (settings) setIntervalInput(String(settings.interval_days));
      return;
    }
    if (settings && n === settings.interval_days) return;
    void saveSchedule({ interval_days: n });
  };

  const commitLowDisk = () => {
    const n = parseFloat(lowDiskInput);
    if (!Number.isFinite(n) || n < 1 || n > 50) {
      setSchedNote("Enter 1 to 50 GB.");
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
              ? plural(c.items.filter((i) => !i.needs_individual_tick).length, "clean worktree")
              : plural(c.item_count, "item"),
            bytes: c.id === "stale_worktrees" ? c.default_bytes : c.bytes,
          }))
          .filter((r) => r.bytes > 0),
        ...selectedWarnedWts.map((w) => ({
          label: splitLabel(w.label)[0],
          detail: shortWarn(w),
          bytes: w.bytes,
        })),
      ];

  const lastRunHint = settings?.last_run_at
    ? `${ago(settings.last_run_at)} · ${triggerLabel(settings.last_trigger)} · ${fmtBytes(settings.last_freed_bytes)}`
    : "Never";

  return <>
    <Group
      id="set-cleanup-disk"
      find="cleanup disk space storage leftovers free"
      title="Storage"
      act={
        <button type="button" class="pill sm" id="dc-rescan" disabled={st.loading || running} onClick={() => void scan()}>
          {st.loading ? "Scanning…" : "Rescan"}
        </button>
      }
    >
      <div class="dc-hero">
        <div class="dc-hero-top">
          <div class={"dc-hero-free" + (isLowDisk ? " is-low" : "")}>
            <strong id="dc-free-val">{disk ? `${fmtBytes(freeDisk)} free` : "Scanning…"}</strong>
            {disk && disk.total_bytes > 0 && <span>of {fmtBytes(disk.total_bytes)}</span>}
          </div>
          <button
            type="button"
            class="pill main"
            id="dc-clean-safe"
            disabled={st.loading || running || safeTotal === 0}
            onClick={() => openConfirm("safe")}
          >
            {safeTotal > 0 ? `Clean up · ${fmtBytes(safeTotal)}` : "Clean up"}
          </button>
        </div>

        <div
          class="dc-bar"
          role="img"
          aria-label={disk ? `Disk usage: ${fmtBytes(freeDisk)} free, ${fmtBytes(safeTotal)} safe leftovers, ${fmtBytes(optTotal)} optional` : "Disk usage"}
        >
          {disk && disk.total_bytes > 0 && <>
            {otherUsed > 0 && <span class="dc-seg-used" style={{ width: `${otherPct.toFixed(2)}%` }} />}
            {safeTotal > 0 && <span class="dc-seg-safe" style={{ width: `${Math.max(safePct, 1.2).toFixed(2)}%` }} />}
            {optTotal > 0 && <span class="dc-seg-opt" style={{ width: `${Math.max(optPct, 1.2).toFixed(2)}%` }} />}
          </>}
        </div>

        <div class="dc-legend">
          <span><i class="dc-sw-safe" />Safe <b id="dc-safe-val">{data ? fmtBytes(safeTotal) : "—"}</b></span>
          <span><i class="dc-sw-opt" />Optional <b id="dc-opt-val">{data ? fmtBytes(optTotal) : "—"}</b></span>
          {disk && disk.total_bytes > 0 && <span><i class="dc-sw-used" />Other <b>{fmtBytes(otherUsed)}</b></span>}
          {disk && disk.total_bytes > 0 && <span><i class="dc-sw-free" />Free <b>{fmtBytes(freeDisk)}</b></span>}
        </div>

        {st.notice && <p class="dc-feedback" role="status">{st.notice}</p>}
        {st.err && <p class="sub sk-err dc-feedback" role="alert">{st.err}</p>}
      </div>
    </Group>

    <Group
      id="set-cleanup-safe"
      find="safe logs releases deploy caches cargo uv pnpm playwright codemap"
      title="Safe to remove"
      act={data ? <span class="dc-sec-total">{fmtBytes(safeTotal)}</span> : undefined}
    >
      {!data && st.loading && <div class="sr"><p class="sub" role="status">Scanning fridae folders…</p></div>}
      {safeCats.map((cat) => {
        const open = !!expanded[cat.id];
        const canOpen = cat.item_count > 0;
        return (
          <div class={"dc-cat" + (open ? " open" : "")} key={cat.id} data-cat={cat.id}>
            <button
              type="button"
              class={"dc-row dc-row-btn" + (!canOpen ? " still" : "")}
              aria-expanded={canOpen ? open : undefined}
              disabled={!canOpen}
              onClick={() => canOpen && toggleExpand(cat.id)}
            >
              <span class="dc-row-text">
                <b>{cat.title}</b>
                <small>{SHORT_DESC[cat.id] || cat.desc}</small>
              </span>
              <span class="dc-row-meta">{cat.item_count ? plural(cat.item_count, "item") : "Clean"}</span>
              <span class="dc-row-size">{fmtBytes(cat.bytes)}</span>
              <span class={"dc-chev" + (!canOpen ? " ghost" : "")} aria-hidden="true">{Chevron}</span>
            </button>
            {canOpen && (
              <div class={"wg-grow" + (open ? " open" : "")} {...({ inert: !open } as any)}>
                <div class="wg-grow-in">
                  <ul class="dc-sublist">
                    {cat.items.slice(0, 40).map((it) => (
                      <li key={it.id} title={it.detail}>
                        <span class="dc-sub-name">{it.label}</span>
                        <span class="dc-sub-size">{fmtBytes(it.bytes)}</span>
                      </li>
                    ))}
                    {cat.items.length > 40 && <li class="dc-sub-more">and {cat.items.length - 40} more…</li>}
                  </ul>
                </div>
              </div>
            )}
          </div>
        );
      })}
    </Group>
    <p class="st-note dc-under-note">Music &amp; audio, open chats, chats.db, attachments, the live install, and the newest rollback are always protected.</p>

    <Group
      id="set-cleanup-optin"
      find="optional turns undo worktrees weights docker images"
      title="Optional cleanup"
      act={data ? <span class="dc-sec-total">{fmtBytes(optTotal)}</span> : undefined}
    >
      {optCats.map((cat) => {
        const isWt = cat.id === "stale_worktrees";
        const cleanItems = isWt ? cat.items.filter((i) => !i.needs_individual_tick) : cat.items;
        const warnedItems = isWt ? cat.items.filter((i) => i.needs_individual_tick) : [];
        const canTickCat = cat.available && cleanItems.length > 0;
        const canOpen = cleanItems.length > 0;
        const open = !!expanded[cat.id];
        const warnedTickedCount = warnedItems.filter((w) => wtPicked[w.id]).length;
        const rowDesc = !cat.available
          ? (cat.note || SHORT_DESC[cat.id] || cat.desc)
          : isWt && warnedItems.length > 0
            ? `${plural(cleanItems.length, "clean worktree")} (${fmtBytes(cat.default_bytes)}) · ${warnedItems.length} need review below.`
            : (SHORT_DESC[cat.id] || cat.desc);

        return (
          <div class="dc-opt-unit" key={cat.id} data-cat={cat.id}>
            <div class={"dc-cat" + (open ? " open" : "")}>
              <div class={"dc-row" + (!canTickCat ? " muted" : "")}>
                <label class="dc-check-hit">
                  <input
                    type="checkbox"
                    id={"dc-opt-" + cat.id}
                    checked={!!optPicked[cat.id]}
                    disabled={!canTickCat || running}
                    onChange={(ev) => toggleOpt(cat.id, (ev.currentTarget as HTMLInputElement).checked)}
                  />
                  <span class="dc-row-text">
                    <b>{cat.title}</b>
                    <small>{rowDesc}</small>
                  </span>
                </label>
                <span class="dc-row-meta">
                  {!cat.available ? "Unavailable" : cat.item_count ? plural(cat.item_count, "item") : "None"}
                </span>
                <span class="dc-row-size">{cat.available ? fmtBytes(cat.bytes) : "—"}</span>
                {canOpen ? (
                  <button
                    type="button"
                    class="dc-chev-btn"
                    aria-label={open ? `Hide ${cat.title} items` : `Show ${cat.title} items`}
                    aria-expanded={open}
                    onClick={() => toggleExpand(cat.id)}
                  >
                    <span class="dc-chev" aria-hidden="true">{Chevron}</span>
                  </button>
                ) : (
                  <span class="dc-chev ghost" aria-hidden="true">{Chevron}</span>
                )}
              </div>

              {canOpen && (
                <div class={"wg-grow" + (open ? " open" : "")} {...({ inert: !open } as any)}>
                  <div class="wg-grow-in">
                    <ul class="dc-sublist">
                      {cleanItems.slice(0, 40).map((it) => (
                        <li key={it.id} title={it.detail}>
                          <span class="dc-sub-name">{it.label}</span>
                          <span class="dc-sub-size">{fmtBytes(it.bytes)}</span>
                        </li>
                      ))}
                      {cleanItems.length > 40 && <li class="dc-sub-more">and {cleanItems.length - 40} more…</li>}
                    </ul>
                  </div>
                </div>
              )}
            </div>

            {isWt && warnedItems.length > 0 && (
              <div class={"dc-warn-disclosure" + (warnedOpen ? " open" : "")}>
                <button
                  type="button"
                  class="dc-warn-head"
                  id="dc-warned-toggle"
                  aria-expanded={warnedOpen}
                  onClick={() => setWarnedOpen((o) => !o)}
                >
                  <span class="dot miss" aria-hidden="true" />
                  <span class="dc-warn-title">
                    {plural(warnedItems.length, "worktree")} with uncommitted or unpushed work
                  </span>
                  <span class={"dc-warn-state" + (warnedTickedCount > 0 ? " on" : "")}>
                    {warnedTickedCount > 0 ? `${warnedTickedCount} ticked` : "Skipped"}
                  </span>
                  <span class="dc-chev" aria-hidden="true">{Chevron}</span>
                </button>
                <div class={"wg-grow" + (warnedOpen ? " open" : "")} {...({ inert: !warnedOpen } as any)}>
                  <div class="wg-grow-in">
                    <div class="dc-wt-list" role="group" aria-label="Worktrees needing individual confirmation">
                      {warnedItems.map((it) => {
                        const [leaf, parent] = splitLabel(it.label);
                        return (
                          <label class="dc-wt-row" key={it.id} title={it.detail}>
                            <input
                              type="checkbox"
                              checked={!!wtPicked[it.id]}
                              disabled={running}
                              onChange={(ev) => toggleWt(it.id, (ev.currentTarget as HTMLInputElement).checked)}
                            />
                            <span class="dc-wt-name">
                              <b>{leaf}</b>
                              {parent && <small>{parent}</small>}
                            </span>
                            <span class="dc-wt-warn">{shortWarn(it)}</span>
                            <span class="dc-sub-size">{fmtBytes(it.bytes)}</span>
                          </label>
                        );
                      })}
                    </div>
                  </div>
                </div>
              </div>
            )}
          </div>
        );
      })}

      <div class={"wg-grow dc-opt-bar-wrap" + (selectedOptItems > 0 ? " open" : "")} {...({ inert: selectedOptItems === 0 } as any)}>
        <div class="wg-grow-in">
          <div class="dc-opt-bar">
            <span class="dc-opt-bar-text">
              {plural(selectedOptItems, "item")} selected · <b>{fmtBytes(selectedOptBytes)}</b>
            </span>
            <div class="dc-opt-bar-acts">
              <button
                type="button"
                class="pill sm"
                disabled={running}
                onClick={() => { setOptPicked({}); setWtPicked({}); }}
              >
                Clear
              </button>
              <button
                type="button"
                class="pill main"
                id="dc-clean-opt"
                disabled={st.loading || running || selectedOptItems === 0}
                onClick={() => openConfirm("optin")}
              >
                Remove selected · {fmtBytes(selectedOptBytes)}
              </button>
            </div>
          </div>
        </div>
      </div>
    </Group>
    <p class="st-note dc-under-note">Optional items are never removed automatically.</p>

    <Group id="set-cleanup-auto" find="automatic schedule interval days low disk log" title="Automatic cleanup">
      <SettingsRow
        id="dc-auto-row"
        labelFor="dc-auto"
        title="Clean up safe leftovers automatically"
        desc="Runs on a schedule and early when disk space is low. Never touches optional items."
        ctl={
          <Switch
            id="dc-auto"
            label="Clean up safe leftovers automatically"
            on={settings ? settings.auto_enabled : true}
            onChange={(on) => void saveSchedule({ auto_enabled: on })}
          />
        }
      />
      <SettingsRow
        id="dc-interval-row"
        labelFor="dc-interval"
        title="Run every"
        desc="Default is 5 days."
        ctl={
          <label class="dc-unit-field">
            <input
              type="number"
              id="dc-interval"
              min={1}
              max={90}
              value={intervalInput}
              disabled={savingSched}
              onInput={(ev) => setIntervalInput((ev.currentTarget as HTMLInputElement).value)}
              onBlur={commitInterval}
              onKeyDown={(ev) => { if (ev.key === "Enter") commitInterval(); }}
            />
            <span>days</span>
          </label>
        }
      />
      <SettingsRow
        id="dc-lowdisk-row"
        labelFor="dc-lowdisk"
        title="Run early below"
        desc="Free disk threshold for an early safe cleanup."
        ctl={
          <label class="dc-unit-field">
            <input
              type="number"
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
            <span>GB</span>
          </label>
        }
      >
        {schedNote && <p class="sr-status" role="status">{schedNote}</p>}
      </SettingsRow>
      <Fold id="dc-log-fold" title="Last cleanup" hint={lastRunHint}>
        {!logs.length ? (
          <p class="sub dc-log-empty">No cleanup runs yet. Automatic and manual runs are logged here.</p>
        ) : (
          <ul class="dc-sublist dc-log-list">
            {logs.map((entry, idx) => (
              <li key={`${entry.timestamp}-${idx}`}>
                <span class="dc-log-main">
                  <b>{triggerLabel(entry.trigger)} · {ago(entry.timestamp)}</b>
                  <small>
                    {entry.categories.length ? entry.categories.join(", ") : "no categories"} · {plural(entry.removed_count, "item")} removed
                    {entry.skipped_count ? `, ${entry.skipped_count} skipped` : ""}
                    {entry.errors.length ? ` · ${plural(entry.errors.length, "error")}` : ""}
                  </small>
                </span>
                <span class="dc-sub-size">{fmtBytes(entry.freed_bytes)}</span>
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
      title={confirmMode === "safe" ? `Clean up ${fmtBytes(confirmBytes)}?` : `Remove ${fmtBytes(confirmBytes)}?`}
      err={confirmErr}
      descId="dc-confirm-desc"
      okLabel={running ? "Cleaning…" : confirmMode === "safe" ? `Clean up` : `Remove`}
      onClose={() => { if (!running) setConfirmMode(null); }}
      onConfirm={() => void runConfirmed()}
      wrapRef={modalWrap}
      getStops={() => [document.getElementById("dc-confirm-no"), document.getElementById("dc-confirm-go")]}
    >
      <p class="sub" id="dc-confirm-desc">
        {confirmMode === "safe"
          ? "Removes safe leftovers only. Transcripts, attachments, audio, open chats, and the newest rollback are never touched."
          : `Permanently removes ${plural(selectedOptItems, "selected optional item")}. This cannot be undone.`}
      </p>
      {confirmRows.length > 0 && (
        <ul class="dc-confirm-list">
          {confirmRows.map((row) => (
            <li key={row.label + row.detail}>
              <span class="dc-confirm-label"><b>{row.label}</b><small>{row.detail}</small></span>
              <span class="dc-sub-size">{fmtBytes(row.bytes)}</span>
            </li>
          ))}
        </ul>
      )}
    </ModalShell>
  </>;
}
