/* Stats: AI usage (unified across all computers: deduplicated Accounts quota bars + Activity chart) and Socials
   (how posted shorts did on each connected account, Socials.tsx) behind one rail. */
import { useEffect, useRef, useState } from "preact/hooks";
import { useStore } from "../store";
import { host } from "../host";
import { aiName, caps } from "../ai";
import { HERE } from "../remote/route";
import { openSetup } from "../windows";
import { AiLogo } from "../ui/AiLogo";
import { SideHead } from "../sidebar/SideHead";
import { Grip } from "../sidebar/Grip";
import { Group } from "../ui/Group";
import { Grow, hueOf, initialOf, MorphPane } from "../ui/MorphPane";
import { SlideTabs } from "../ui/SlideTabs";
import { navListKey, useNavSlide } from "../ui/slide";
import { Chevron, stroke } from "../ui/icons";
import { ago, fmtTokens } from "../util";
import { phone } from "../phone/mode";
import { RefreshIcon } from "../phone/icons";
import { aiColor, Days, LimitWindows, ShareBar, useNow } from "./Charts";
import { checkedLine, formatResetsIn, mergeLimitAccounts, overallLeft, type LimitSource, type MergedAccount } from "./limits";
import { emptySum, loadAllRemoteUsage, loadUsage, mergeUsageRecords, newTokens, remoteUsageCache, setUsageMetric, setUsageWindow, summarizeWindow, usageAis, usageId, usageMetric, usagePick, usageUnavailable, usageWindow, type UsageMetric, type WindowDays } from "./usage";
import { installs } from "../settings/catalog";
import { connections } from "../promos/data";
import { loadPromos } from "../promos/lib";
import { PLATFORMS, platformName } from "../promos/model";
import { PlatformIcon } from "../promos/platforms";
import { fmtCount, isSocialPick, loadSocialStats, pickPlatform, SOCIAL, socialPick, socialStats } from "./socialStats";
import { socialChecked, socialNotes, SocialsBody, Stat } from "./Socials";

const ALL_ICON = stroke(15, 16, 1.5, "M3 13.5V9M8 13.5V3M13 13.5V6.5");
const SOCIAL_ICON = stroke(15, 16, 1.5, <><circle cx="4" cy="8" r="1.8" /><circle cx="12" cy="3.8" r="1.8" /><circle cx="12" cy="12.2" r="1.8" /><path d="M5.6 7.2l4.8-2.6M5.6 8.8l4.8 2.6" /></>);
const ROW_CHEV = stroke(12, 12, 1.5, "M4.2 2.5L7.8 6L4.2 9.5", "us-chev");
const WIN_TABS = [{ id: "7", label: "7d" }, { id: "14", label: "14d" }, { id: "30", label: "30d" }];
const METRIC_TABS: { id: UsageMetric; label: string }[] = [{ id: "new", label: "Tokens" }, { id: "turns", label: "Turns" }];

function accountSubtitle(a: MergedAccount, showAi: boolean, now: number): string {
  const prefix = showAi ? aiName(a.aiId) + " · " : "";
  if (a.tightest) { const resets = formatResetsIn(a.tightest, now); return prefix + a.tightest.label + (resets ? " · " + resets : ""); }
  if (a.error) return prefix + (a.error.toLowerCase().includes("verif") ? "Verification needed" : "Issue checking limits");
  return prefix + (a.pending ? "Signed in · waiting for limits" : "No limits reported");
}

function AccountRow({ acc, showAi, expanded, onToggle, now }: { acc: MergedAccount; showAi: boolean; expanded: boolean; onToggle: () => void; now: number }) {
  const low = acc.remaining !== null && acc.remaining <= 20, hasBar = acc.windows.length > 0 && acc.remaining !== null;
  const meta = [checkedLine(acc), acc.sources.length ? "On " + acc.sources.join(", ") : ""].filter(Boolean).join(" · ");
  const fullTip = [acc.label, acc.tightest ? `${acc.tightest.label}: ${acc.remaining}% left` : acc.error || "", meta].filter(Boolean).join("\n");
  return (
    <div class={"us-item" + (expanded ? " open" : "")} data-k={acc.key}>
      <button type="button" class="us-row" aria-expanded={expanded} title={fullTip} onClick={onToggle}>
        {showAi ? <span class="wg-mark us-mark"><AiLogo ai={acc.aiId} size={15} /></span> : <span class={"wg-av us-av " + hueOf(acc.key)} aria-hidden="true">{initialOf(acc.who)}</span>}
        <span class="us-id"><strong class="us-who">{acc.who}</strong><span class={"us-sub" + (acc.error && !hasBar ? " warn" : "")}>{accountSubtitle(acc, showAi, now)}</span></span>
        <span class="us-right">
          {hasBar ? <><span class="us-meter" aria-hidden="true"><span class={"us-meter-fill" + (low ? " low" : "")} style={{ width: acc.remaining + "%" }} /></span><span class={"us-pct" + (low ? " low" : "")}>{acc.remaining}% left</span></>
            : acc.error ? <span class="us-pill warn">{acc.error.toLowerCase().includes("verif") ? "Verify" : "Issue"}</span>
            : <span class="us-pct muted">–</span>}
          {ROW_CHEV}
        </span>
      </button>
      <Grow open={expanded} cls="us-grow">
        <div class="us-detail">
          {acc.windows.length > 0 && <LimitWindows windows={acc.windows} now={now} compact />}
          {acc.error && <div class="us-detail-err"><span>{acc.error}</span><button type="button" class="pill sm" onClick={() => openSetup("ais")}>Open AIs</button></div>}
          {!acc.windows.length && !acc.error && <p class="us-note">Signed in. Quota windows appear after your next turn or limit refresh.</p>}
          {meta && <p class="us-detail-meta">{meta}</p>}
        </div>
      </Grow>
    </div>
  );
}

export function UsageWindow() {
  const status = useStore("status"), ais = useStore("ais"), usage = useStore("usage");
  const projects = useStore("projects"), machines = useStore("machines"), hereName = useStore("here") || HERE;
  const open = useStore("usageOpen"), now = useNow(open), remCache = remoteUsageCache.use();
  const unavailable = usageUnavailable.use(), small = phone.use();
  const pick = usagePick.use(), winDays = usageWindow.use(), metric: UsageMetric = usageMetric.use() === "turns" ? "turns" : "new";
  const [busy, setBusy] = useState(false), [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const navWrap = useRef<HTMLDivElement>(null), navPill = useRef<HTMLSpanElement>(null);

  const onlineIdsKey = machines.filter((m) => m.online).map((m) => m.id).sort().join(",");
  useEffect(() => { if (open) void loadAllRemoteUsage(machines); }, [open, onlineIdsKey]);

  const limitSources: LimitSource[] = [{ machineId: "", machineName: hereName, status }, ...machines.map((m) => ({ machineId: m.id, machineName: m.name, status: remCache[m.id]?.status || null }))];
  const mergedAccounts = mergeLimitAccounts(limitSources);
  const mergedUsage = mergeUsageRecords([{ machineId: "", usage }, ...machines.map((m) => ({ machineId: m.id, usage: remCache[m.id]?.usage || null }))]);
  const offeredAll = [...ais.map((a) => a[0]), ...machines.flatMap((m) => { const o = remCache[m.id]?.status?.ai?.offered; return Array.isArray(o) ? (o as string[]) : []; })];
  const list = usageAis(offeredAll, mergedAccounts.map((a) => a.aiId), mergedUsage.days.flatMap((d) => Object.keys(d.by)));
  const shorts = installs.use().shorts==="on";
  const social = shorts && isSocialPick(pick) && (pick === SOCIAL || PLATFORMS.includes(pickPlatform(pick)));
  const here = social ? pick : pick !== "all" && list.includes(pick) ? pick : "all";
  const socialAccounts = connections.use(open && shorts).items; socialStats.use();
  /* Socials loads with the panel, so its rail rows have their numbers before the first click. */
  useEffect(() => { if (open && shorts) { void loadSocialStats(); void loadPromos(); } }, [open, shorts]);

  useNavSlide(navWrap, navPill, "button.on", here, { open, freshKey: list.join(",") });
  useEffect(() => { if (open && !small) host.panelOpened(document.querySelector("#us-list button.on") as HTMLElement); }, [open]);
  if (!open) return null;

  const again = async () => {
    setBusy(true);
    try {
      if (social) { await loadSocialStats(true); await connections.request(); }
      else await Promise.all([host.refresh(), loadUsage(), loadAllRemoteUsage(machines)]);
    } finally { setBusy(false); }
  };
  const views = socialNotes(socialAccounts, winDays);
  const row = (id: string, name: string, icon: any, note: string, low?: boolean, tip?: string) => (
    <li key={id}><button type="button" data-u={id} class={here === id ? "on" : ""} aria-current={here === id ? "page" : undefined} title={tip} onClick={() => usagePick.set(id)}>
      {icon}<span>{name}</span>{note && <small class={"us-left" + (low ? " low" : "")}>{note}</small>}
    </button></li>
  );

  const visibleAccounts = here === "all" ? mergedAccounts : mergedAccounts.filter((a) => a.aiId === here);
  const newest = Math.max(0, ...visibleAccounts.map((a) => a.checked));
  const errCount = visibleAccounts.filter((a) => a.error && !a.windows.length).length;
  const accountsAside = visibleAccounts.length ? (errCount ? `${visibleAccounts.length} · ${errCount} need attention` : String(visibleAccounts.length)) : undefined;
  const syncedNames = [hereName, ...machines.filter((m) => m.online && remCache[m.id]).map((m) => m.name)];
  const offlineNames = machines.filter((m) => !m.online).map((m) => m.name);
  const refreshTitle = social ? "Check every social account again"
    : "Check all accounts" + (syncedNames.length ? " · Synced: " + syncedNames.join(", ") : "") + (offlineNames.length ? " · Offline: " + offlineNames.join(", ") : "");
  const title = here === "all" ? "All AIs" : here === SOCIAL ? "All socials" : social ? platformName(pickPlatform(here)) : aiName(here);

  const win = summarizeWindow(mergedUsage.records, winDays, projects, here);
  const hasUsage = !!usage || machines.some((m) => remCache[m.id]?.usage);
  const activityNote = !hasUsage ? (unavailable ? "Activity unavailable. Try refreshing." : "Loading activity…")
    : !win.all.turns ? (mergedUsage.first ? "Waiting for the first turn…" : `No activity in the last ${winDays} days.`)
    : metric === "new" && !newTokens(win.all) ? (win.all.quiet ? "Token counts unavailable. Switch to Turns to see activity." : "No new tokens in this period.")
    : "";
  const tokenCount = (s: typeof win.all) => s.turns && s.turns === s.quiet ? "–" : fmtTokens(newTokens(s));
  const avgDailyNew = newTokens(win.all) / Math.max(win.activeDays || 1, 1);
  const todaySum = here === "all" ? mergedUsage.all : mergedUsage.today[here] || emptySum();
  const cachePct = win.cacheHitRate !== null ? Math.round(win.cacheHitRate * 100) + "%" : "–";
  const chartAis = here === "all" ? win.byAi.map(([id]) => id) : [here];
  const todayTip = [`${todaySum.turns} ${todaySum.turns === 1 ? "turn" : "turns"}`, `${fmtTokens(todaySum.input)} fresh in`, `${fmtTokens(todaySum.output)} written`, todaySum.cached ? `${fmtTokens(todaySum.cached)} cached` : "", todaySum.cost > 0 ? `About $${todaySum.cost.toFixed(2)} at API prices` : ""].filter(Boolean).join(" · ");
  const winTip = [win.activeDays ? `${fmtTokens(Math.round(avgDailyNew))}/active day` : "No activity yet", `${win.activeDays}/${winDays} active days`, win.chats ? `${win.chats} ${win.chats === 1 ? "chat" : "chats"}` : "", cachePct !== "–" ? "Cache hit " + cachePct : ""].filter(Boolean).join(" · ");

  const windowPick = <SlideTabs<string> id="us-win-seg" cls="compact us-win-seg" label="Time window" value={String(winDays)} onChange={(v) => setUsageWindow(Number(v) as WindowDays)} items={WIN_TABS} />;
  const chip = (id: string, name: string, icon?: any) => <button type="button" key={id} class="ph-chip" aria-pressed={here === id} onClick={() => usagePick.set(id)}>{icon}<span>{name}</span></button>;
  return (
    <>
      {!small && <nav class="st-nav us-nav" aria-label="Stats sections">
        <div class="side-head" data-drag><SideHead /></div>
        <div class="st-nav-in" id="us-list">
          <div class="us-nav-wrap" ref={navWrap} onKeyDown={navListKey(navWrap, "[data-u]")}>
            <span class="slide-hi" ref={navPill} aria-hidden="true" />
            <div class="st-group"><h3 id="us-g-ais">AI usage</h3>
              <ul class="st-menu" role="group" aria-labelledby="us-g-ais">
                {row("all", "All AIs", ALL_ICON, "")}
                {list.map((id) => { const left = overallLeft(mergedAccounts, id, usageId); return row(id, aiName(id), <span class="us-dot"><AiLogo ai={id} size={14} /></span>, left === null ? "" : left + "%", left !== null && left <= 20, left === null ? undefined : left + "% of the plan left"); })}
              </ul>
            </div>
            {shorts && <div class="st-group"><h3 id="us-g-social">Socials</h3>
              <ul class="st-menu" role="group" aria-labelledby="us-g-social">
                {row(SOCIAL, "All socials", SOCIAL_ICON, "")}
                {PLATFORMS.map((p) => row(socialPick(p), platformName(p), <span class="us-dot"><PlatformIcon id={p} size={14} /></span>, views[p] ? fmtCount(views[p]) : "", false, views[p] ? `${fmtCount(views[p])} views in the last ${winDays} days` : undefined))}
              </ul>
            </div>}
          </div>
        </div>
        <Grip />
      </nav>}
      <div class="st-main us-main">
        {small ? <>
          <header class="ph-head"><h1>Stats</h1><button type="button" class={"ph-ico" + (busy ? " busy" : "")} aria-label="Check again" onClick={again}>{RefreshIcon}</button></header>
          {(list.length > 1 || shorts) && <div class="ph-chips" role="group" aria-label="Show stats for">
            {chip("all", "All")}{list.map((id) => chip(id, aiName(id), <AiLogo ai={id} size={16} />))}
            {shorts && chip(SOCIAL, "Socials")}{shorts && PLATFORMS.filter((p) => views[p]).map((p) => chip(socialPick(p), platformName(p), <PlatformIcon id={p} size={15} />))}
          </div>}
        </> : <header class="st-head" data-drag>
          <nav aria-label="Stats breadcrumb"><ol class="st-crumb"><li>Stats</li><li aria-hidden="true" class="st-sep">{Chevron}</li><li aria-current="page">{title}</li></ol></nav>
          <div class="us-tools">
            <span class="st-head-note" id="us-checked" title={!social && syncedNames.length > 1 ? "Synced across " + syncedNames.join(", ") : undefined}>{social ? socialChecked() : newest ? "Checked " + ago(newest) : ""}</span>
            <span class="grow" />
            {windowPick}
            <button type="button" class={"icon" + (busy ? " busy" : "")} id="us-refresh" aria-label="Check again" title={refreshTitle} onClick={again}>
              {stroke(14, 16, 1.5, <><path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9" /><path d="M13.5 2.5v3h-3" /></>)}
            </button>
          </div>
        </header>}
        <div class="su-body" id="us-body"><div class="st-page us-page">
          {small && <div class="ph-window">{windowPick}</div>}
          {social ? <SocialsBody platform={pickPlatform(here)} winDays={winDays} /> : <>
          <Group id="us-sec-accts" title="Accounts" titleId="us-h-limits" act={accountsAside ? <span class="us-sec-aside">{accountsAside}</span> : undefined}>
            <MorphPane k={here} cls="us-accts-pane">
              {visibleAccounts.length > 0 ? visibleAccounts.map((acc) => (
                <AccountRow key={acc.key} acc={acc} showAi={here === "all"} expanded={!!expanded[acc.key]} onToggle={() => setExpanded((p) => ({ ...p, [acc.key]: !p[acc.key] }))} now={now} />
              )) : <p class="us-empty" data-k={"empty:" + here}>
                {here !== "all" && caps(here).limits === false ? aiName(here) + " does not report plan limits." : here === "all" ? "Signed-in account quotas appear here after a turn or refresh." : "Quota windows for " + aiName(here) + " appear after its next turn."}
              </p>}
            </MorphPane>
          </Group>
          <Group id="us-sec-activity" title="Activity" titleId="us-h-days" act={<SlideTabs<UsageMetric> id="us-metric-seg" cls="compact us-metric-seg" label="Activity metric" value={metric} onChange={setUsageMetric} items={METRIC_TABS} />}>
            {unavailable && hasUsage && <p class="us-empty coffee-inline" role="status">Refresh failed. Showing previously loaded activity.</p>}
            {hasUsage && <div class="us-summary">
              <Stat label="Today" value={metric === "turns" ? String(todaySum.turns) : mergedUsage.first ? "…" : tokenCount(todaySum)} tip={todayTip} />
              <Stat label={`Last ${winDays}d`} value={metric === "turns" ? String(win.all.turns) : tokenCount(win.all)} tip={winTip} />
              {win.all.cost > 0 ? <Stat label="Est. API value" value={`$${win.all.cost.toFixed(2)}`} tip={`${win.activeDays}/${winDays} active days · Today $${todaySum.cost.toFixed(2)} (reported at API rates)`} />
                : <Stat label="Active days" value={`${win.activeDays}/${winDays}`} tip={`${win.chats} chats · ${win.all.turns} turns across ${win.activeDays} active days`} />}
            </div>}
            <div class="us-chart-wrap">
              <Days days={win.days} ais={chartAis} metric={metric} note={activityNote || undefined} label={(metric === "turns" ? "Turns" : "Tokens") + " each day" + (here === "all" ? "" : ", " + aiName(here))} />
              {!activityNote && here === "all" && win.byAi.length > 1 && <>
                <ShareBar label={(metric === "turns" ? "Turns" : "Tokens") + " by AI"} parts={win.byAi.map(([id, s]) => ({ id, value: metric === "turns" ? s.turns : newTokens(s), said: metric === "turns" ? s.turns + " turns" : fmtTokens(newTokens(s)) }))} />
                <ul class="us-legend" aria-label="Filter by AI">
                  {win.byAi.map(([id, s]) => <li key={id}><button type="button" class="us-leg-btn" onClick={() => usagePick.set(id)} title={`Show ${aiName(id)} only`}>
                    <i class="us-sw" style={{ background: aiColor(id) }} aria-hidden="true" /><span>{aiName(id)}</span><em>{metric === "turns" ? String(s.turns) : fmtTokens(newTokens(s))}</em>
                  </button></li>)}
                </ul>
              </>}
            </div>
          </Group>
          </>}
        </div></div>
      </div>
    </>
  );
}
