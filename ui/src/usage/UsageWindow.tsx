/* Usage: unified across all computers (no per-device tabs). Calm 2-section layout reusing Group, .sg,
   MorphPane, SlideTabs, useSlide, .wg-grow, LimitWindows, and Days:
   1) Accounts — deduplicated accounts across all computers with sleek quota bars & click-to-expand details.
   2) Activity — Today + window summary strip with hover details, morphing daily chart (Tokens | Turns),
      and compact clickable AI legend when viewing All. */
import { useEffect, useRef, useState } from "preact/hooks";
import { useStore } from "../store";
import { host } from "../host";
import { aiName, caps } from "../ai";
import { HERE } from "../remote/route";
import { openSetup } from "../windows";
import { AiLogo } from "../ui/AiLogo";
import { Brand } from "../ui/Brand";
import { Grip } from "../sidebar/Grip";
import { Group } from "../ui/Group";
import { MorphPane } from "../ui/MorphPane";
import { SlideTabs } from "../ui/SlideTabs";
import { useNavSlide } from "../ui/slide";
import { Chevron } from "../ui/icons";
import { ago, fmtTokens } from "../util";
import { LimitWindows, useNow } from "./Bars";
import { aiColor, Days } from "./Charts";
import { checkedLine, formatResetsIn, mergeLimitAccounts, overallLeft, type LimitSource, type MergedAccount } from "./limits";
import {
  loadAllRemoteUsage,
  loadUsage,
  mergeUsageRecords,
  newTokens,
  remoteUsageCache,
  setUsageMetric,
  setUsageWindow,
  summarizeWindow,
  usageAis,
  usageId,
  usageMetric,
  usagePick,
  usageWindow,
  type UsageMetric,
  type WindowDays,
} from "./usage";

const ALL_ICON = (
  <svg width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true">
    <path d="M3 13.5V9M8 13.5V3M13 13.5V6.5" />
  </svg>
);

const ROW_CHEV = (
  <svg class="us-chev" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <path d="M4.2 2.5L7.8 6L4.2 9.5" />
  </svg>
);

const HUES = ["a1", "a2", "a3", "a4"];
const hueOf = (k: string) => HUES[[...k].reduce((n, c) => (n * 31 + c.charCodeAt(0)) >>> 0, 7) % HUES.length];
const initialOf = (who: string) => (who.match(/[a-z0-9]/i) || ["?"])[0].toUpperCase();

function Grow({ open, children }: { open: boolean; children: any }) {
  const kept = useRef<any>(null);
  const [, redo] = useState(0);
  if (open) kept.current = children;
  const shut = (e: TransitionEvent) => {
    if (e.target === e.currentTarget && !open && kept.current) {
      kept.current = null;
      redo((n) => n + 1);
    }
  };
  return (
    <div class={"wg-grow us-grow" + (open ? " open" : "")} onTransitionEnd={shut}>
      <div class="wg-grow-in">{open ? children : kept.current}</div>
    </div>
  );
}

function accountSubtitle(a: MergedAccount, showAi: boolean, now: number): string {
  const prefix = showAi ? aiName(a.aiId) + " · " : "";
  if (a.tightest) {
    const resets = formatResetsIn(a.tightest, now);
    return prefix + a.tightest.label + (resets ? " · " + resets : "");
  }
  if (a.error) {
    return prefix + (a.error.toLowerCase().includes("verif") ? "Verification needed" : "Issue checking limits");
  }
  if (a.pending) return prefix + "Signed in · waiting for limits";
  return prefix + "No limits reported";
}

function AccountRow({
  acc,
  showAi,
  expanded,
  onToggle,
  now,
}: {
  acc: MergedAccount;
  showAi: boolean;
  expanded: boolean;
  onToggle: () => void;
  now: number;
}) {
  const low = acc.remaining !== null && acc.remaining <= 20;
  const hasBar = acc.windows.length > 0 && acc.remaining !== null;
  const sub = accountSubtitle(acc, showAi, now);
  const meta = [checkedLine(acc), acc.sources.length ? "On " + acc.sources.join(", ") : ""].filter(Boolean).join(" · ");
  const fullTip = [acc.label, acc.tightest ? `${acc.tightest.label}: ${acc.remaining}% left` : acc.error || "", meta].filter(Boolean).join("\n");

  return (
    <div class={"us-item" + (expanded ? " open" : "")} data-k={acc.key}>
      <button
        type="button"
        class="us-row"
        aria-expanded={expanded ? "true" : "false"}
        title={fullTip}
        onClick={onToggle}
      >
        {showAi ? (
          <span class="wg-mark us-mark">
            <AiLogo ai={acc.aiId} size={15} />
          </span>
        ) : (
          <span class={"wg-av us-av " + hueOf(acc.key)} aria-hidden="true">
            {initialOf(acc.who)}
          </span>
        )}
        <span class="us-id">
          <strong class="us-who">{acc.who}</strong>
          <span class={"us-sub" + (acc.error && !hasBar ? " warn" : "")}>{sub}</span>
        </span>
        <span class="us-right">
          {hasBar ? (
            <>
              <span class="us-meter" aria-hidden="true">
                <span class={"us-meter-fill" + (low ? " low" : "")} style={{ width: acc.remaining + "%" }} />
              </span>
              <span class={"us-pct" + (low ? " low" : "")}>{acc.remaining}%</span>
            </>
          ) : acc.error ? (
            <span class="us-pill warn">{acc.error.toLowerCase().includes("verif") ? "Verify" : "Issue"}</span>
          ) : (
            <span class="us-pct muted">–</span>
          )}
          {ROW_CHEV}
        </span>
      </button>
      <Grow open={expanded}>
        <div class="us-detail">
          {acc.windows.length > 0 && <LimitWindows windows={acc.windows} now={now} compact />}
          {acc.error && (
            <div class="us-detail-err">
              <span>{acc.error}</span>
              <button type="button" class="pill sm" onClick={() => openSetup("connections")}>
                Open Connections
              </button>
            </div>
          )}
          {!acc.windows.length && !acc.error && (
            <p class="us-note">Signed in. Quota windows appear after your next turn or limit refresh.</p>
          )}
          {meta && <p class="us-detail-meta">{meta}</p>}
        </div>
      </Grow>
    </div>
  );
}

export function UsageWindow() {
  const status = useStore((s) => s.status);
  const ais = useStore((s) => s.ais);
  const usage = useStore((s) => s.usage);
  const projects = useStore((s) => s.projects);
  const machines = useStore((s) => s.machines);
  const hereName = useStore((s) => s.here) || HERE;
  const open = useStore((s) => s.usageOpen);
  const now = useNow(open);
  const remCache = remoteUsageCache.use();

  const pick = usagePick.use();
  const winDays = usageWindow.use();
  const rawMetric = usageMetric.use();
  const metric: UsageMetric = rawMetric === "turns" ? "turns" : "new";
  const [busy, setBusy] = useState(false);
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});

  const navWrap = useRef<HTMLDivElement>(null);
  const navPill = useRef<HTMLSpanElement>(null);

  const onlineIdsKey = machines
    .filter((m) => m.online)
    .map((m) => m.id)
    .sort()
    .join(",");

  useEffect(() => {
    if (!open) return;
    void loadAllRemoteUsage(machines);
  }, [open, onlineIdsKey]);

  const limitSources: LimitSource[] = [
    { machineId: "", machineName: hereName, status },
    ...machines.map((m) => ({
      machineId: m.id,
      machineName: m.name,
      status: remCache[m.id]?.status || null,
    })),
  ];
  const mergedAccounts = mergeLimitAccounts(limitSources);

  const usageSources = [
    { machineId: "", usage },
    ...machines.map((m) => ({
      machineId: m.id,
      usage: remCache[m.id]?.usage || null,
    })),
  ];
  const mergedUsage = mergeUsageRecords(usageSources);

  const offeredAll = [
    ...ais.map((a) => a[0]),
    ...machines.flatMap((m) => {
      const o = remCache[m.id]?.status?.ai?.offered;
      return Array.isArray(o) ? (o as string[]) : [];
    }),
  ];
  const list = usageAis(
    offeredAll,
    mergedAccounts.map((a) => a.aiId),
    mergedUsage.days.flatMap((d) => Object.keys(d.by)),
  );
  const here = pick !== "all" && list.includes(pick) ? pick : "all";

  useNavSlide(navWrap, navPill, "button.on", here, { open, freshKey: list.join(",") });

  useEffect(() => {
    if (open) host.panelOpened(document.querySelector("#us-list button.on") as HTMLElement);
  }, [open]);

  if (!open) return null;

  const again = async () => {
    setBusy(true);
    try {
      await Promise.all([host.refresh(), loadUsage(), loadAllRemoteUsage(machines)]);
    } finally {
      setBusy(false);
    }
  };

  const navKey = (e: KeyboardEvent) => {
    const t = e.target;
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || !(t instanceof HTMLElement) || !t.matches("[data-u]")) return;
    const all = [...navWrap.current!.querySelectorAll<HTMLElement>("[data-u]")];
    const i = all.indexOf(t);
    const next =
      e.key === "ArrowDown"
        ? Math.min(i + 1, all.length - 1)
        : e.key === "ArrowUp"
          ? Math.max(i - 1, 0)
          : e.key === "Home"
            ? 0
            : e.key === "End"
              ? all.length - 1
              : -1;
    if (next < 0) return;
    e.preventDefault();
    all[next].scrollIntoView({ block: "nearest" });
    all[next].focus({ preventScroll: true });
  };

  const row = (id: string, name: string, icon: any, note: string, low?: boolean) => (
    <li key={id}>
      <button
        type="button"
        data-u={id}
        class={here === id ? "on" : ""}
        aria-current={here === id ? "page" : undefined}
        onClick={() => usagePick.set(id)}
      >
        {icon}
        <span>{name}</span>
        {note && <small class={"us-left" + (low ? " low" : "")}>{note}</small>}
      </button>
    </li>
  );

  const visibleAccounts = here === "all" ? mergedAccounts : mergedAccounts.filter((a) => a.aiId === here);
  const newest = Math.max(0, ...visibleAccounts.map((a) => a.checked));
  const errCount = visibleAccounts.filter((a) => a.error && !a.windows.length).length;
  const accountsAside = visibleAccounts.length
    ? errCount
      ? `${visibleAccounts.length} · ${errCount} need attention`
      : String(visibleAccounts.length)
    : undefined;

  const syncedNames = [hereName, ...machines.filter((m) => m.online && remCache[m.id]).map((m) => m.name)];
  const offlineNames = machines.filter((m) => !m.online).map((m) => m.name);
  const refreshTitle =
    "Check all accounts" +
    (syncedNames.length ? " · Synced: " + syncedNames.join(", ") : "") +
    (offlineNames.length ? " · Offline: " + offlineNames.join(", ") : "");

  const win = summarizeWindow(mergedUsage.records, winDays, projects, here);
  const avgDailyNew = newTokens(win.all) / Math.max(win.activeDays || 1, 1);
  const todaySum = here === "all" ? mergedUsage.all : mergedUsage.today[here] || { total: 0, input: 0, output: 0, cached: 0, cacheWrite: 0, cost: 0, turns: 0, quiet: 0 };
  const cachePct = win.cacheHitRate !== null ? Math.round(win.cacheHitRate * 100) + "%" : "–";
  const chartAis = here === "all" ? win.byAi.map(([id]) => id) : [here];

  const todayTip = [
    todaySum.turns + (todaySum.turns === 1 ? " turn" : " turns"),
    fmtTokens(todaySum.input) + " fresh in",
    fmtTokens(todaySum.output) + " written",
    todaySum.cached ? fmtTokens(todaySum.cached) + " cached" : "",
    todaySum.cost > 0 ? "About $" + todaySum.cost.toFixed(2) + " at API prices" : "",
  ]
    .filter(Boolean)
    .join(" · ");

  const winTip = [
    win.activeDays ? fmtTokens(Math.round(avgDailyNew)) + "/active day" : "No activity yet",
    `${win.activeDays}/${winDays} active days`,
    win.chats ? win.chats + (win.chats === 1 ? " chat" : " chats") : "",
    cachePct !== "–" ? "Cache hit " + cachePct : "",
  ]
    .filter(Boolean)
    .join(" · ");

  const toggleExpanded = (key: string) => setExpanded((prev) => ({ ...prev, [key]: !prev[key] }));

  return (
    <>
      <nav class="st-nav us-nav" aria-label="Usage by AI">
        <div class="side-head" data-drag>
          <Brand />
        </div>
        <div class="st-nav-in" id="us-list">
          <div class="us-nav-wrap" ref={navWrap} onKeyDown={navKey}>
            <span class="slide-hi" ref={navPill} aria-hidden="true"></span>
            <ul class="st-menu">{row("all", "All accounts", ALL_ICON, "")}</ul>
            <div class="st-group">
              <h3 id="us-g-ais">Your AIs</h3>
              <ul class="st-menu" role="group" aria-labelledby="us-g-ais">
                {list.map((id) => {
                  const left = overallLeft(mergedAccounts, id, (ai) => usageId(ai));
                  return row(
                    id,
                    aiName(id),
                    <span class="us-dot">
                      <AiLogo ai={id} size={14} />
                    </span>,
                    left === null ? "" : left + "%",
                    left !== null && left <= 20,
                  );
                })}
              </ul>
            </div>
          </div>
        </div>
        <Grip />
      </nav>
      <div class="st-main">
        <header class="st-head" data-drag>
          <nav aria-label="Usage breadcrumb">
            <ol class="st-crumb">
              <li>Usage</li>
              <li aria-hidden="true" class="st-sep">
                {Chevron}
              </li>
              <li aria-current="page">{here === "all" ? "All accounts" : aiName(here)}</li>
            </ol>
          </nav>
          <span class="st-head-note" id="us-checked" title={syncedNames.length > 1 ? "Synced across " + syncedNames.join(", ") : undefined}>
            {newest ? "Checked " + ago(newest) : ""}
          </span>
          <span class="grow"></span>
          <SlideTabs<string>
            id="us-win-seg"
            cls="compact us-win-seg"
            label="Time window"
            value={String(winDays)}
            onChange={(v) => setUsageWindow(Number(v) as WindowDays)}
            items={[
              { id: "7", label: "7d" },
              { id: "14", label: "14d" },
              { id: "30", label: "30d" },
            ]}
          />
          <button
            type="button"
            class={"icon" + (busy ? " busy" : "")}
            id="us-refresh"
            aria-label="Check again"
            title={refreshTitle}
            onClick={again}
          >
            <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
              <path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9" />
              <path d="M13.5 2.5v3h-3" />
            </svg>
          </button>
        </header>
        <div class="su-body" id="us-body">
          <div class="st-page us-page">
            <Group
              id="us-sec-accts"
              title="Accounts"
              titleId="us-h-limits"
              act={accountsAside ? <span class="us-sec-aside">{accountsAside}</span> : undefined}
            >
              <MorphPane k={here} cls="us-accts-pane">
                {visibleAccounts.length > 0 ? (
                  visibleAccounts.map((acc) => (
                    <AccountRow
                      key={acc.key}
                      acc={acc}
                      showAi={here === "all"}
                      expanded={!!expanded[acc.key]}
                      onToggle={() => toggleExpanded(acc.key)}
                      now={now}
                    />
                  ))
                ) : (
                  <p class="us-empty" data-k={"empty:" + here}>
                    {here !== "all" && caps(here).limits === false
                      ? aiName(here) + " does not report plan limits."
                      : here === "all"
                        ? "Signed-in account quotas appear here after a turn or refresh."
                        : "Quota windows for " + aiName(here) + " appear after its next turn."}
                  </p>
                )}
              </MorphPane>
            </Group>

            <Group
              id="us-sec-activity"
              title="Activity"
              titleId="us-h-days"
              act={
                <SlideTabs<UsageMetric>
                  id="us-metric-seg"
                  cls="compact us-metric-seg"
                  label="Activity metric"
                  value={metric}
                  onChange={setUsageMetric}
                  items={[
                    { id: "new", label: "Tokens" },
                    { id: "turns", label: "Turns" },
                  ]}
                />
              }
            >
              <div class="us-summary">
                <div class="us-stat" title={todayTip}>
                  <span class="us-stat-lbl">Today</span>
                  <strong class="us-stat-val">
                    {metric === "turns" ? String(todaySum.turns) : mergedUsage.first ? "…" : fmtTokens(newTokens(todaySum))}
                  </strong>
                </div>
                <div class="us-stat" title={winTip}>
                  <span class="us-stat-lbl">Last {winDays}d</span>
                  <strong class="us-stat-val">
                    {metric === "turns" ? String(win.all.turns) : fmtTokens(newTokens(win.all))}
                  </strong>
                </div>
                {win.all.cost > 0 ? (
                  <div
                    class="us-stat"
                    title={`${win.activeDays}/${winDays} active days · Today $${todaySum.cost.toFixed(2)} (reported at API rates)`}
                  >
                    <span class="us-stat-lbl">Est. API value</span>
                    <strong class="us-stat-val">${win.all.cost.toFixed(2)}</strong>
                  </div>
                ) : (
                  <div class="us-stat" title={`${win.chats} chats · ${win.all.turns} turns across ${win.activeDays} active days`}>
                    <span class="us-stat-lbl">Active days</span>
                    <strong class="us-stat-val">
                      {win.activeDays}/{winDays}
                    </strong>
                  </div>
                )}
              </div>
              <div class="us-chart-wrap">
                <Days
                  days={win.days}
                  ais={chartAis}
                  metric={metric}
                  label={(metric === "turns" ? "Turns" : "Tokens") + " each day" + (here === "all" ? "" : ", " + aiName(here))}
                />
                {here === "all" && win.byAi.length > 1 && (
                  <ul class="us-legend" aria-label="Filter by AI">
                    {win.byAi.map(([id, s]) => (
                      <li key={id}>
                        <button type="button" class="us-leg-btn" onClick={() => usagePick.set(id)} title={`Show ${aiName(id)} only`}>
                          <i class="us-sw" style={{ background: aiColor(id) }} aria-hidden="true" />
                          <span>{aiName(id)}</span>
                          <em>{metric === "turns" ? String(s.turns) : fmtTokens(newTokens(s))}</em>
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
            </Group>
          </div>
        </div>
      </div>
    </>
  );
}
