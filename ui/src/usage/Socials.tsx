/* Socials inside Stats: the same header, Accounts list and Activity chart AI usage has, for the social accounts
   shorts are posted to. "All socials" compares the services; one service compares its accounts. */
import { useState } from "preact/hooks";
import { openSetup } from "../windows";
import { Group } from "../ui/Group";
import { Grow, hueOf, initialOf, MorphPane } from "../ui/MorphPane";
import { SlideTabs } from "../ui/SlideTabs";
import { ago } from "../util";
import { connections } from "../promos/data";
import { lib, promoName, promoSrc } from "../promos/lib";
import { openShort, openShorts } from "../promos/library";
import { connectionId, connectionReady, platformName, PLATFORMS, type Connection } from "../promos/model";
import { PlatformIcon } from "../promos/platforms";
import { DayChart, seriesColor, ShareBar, type Series } from "./Charts";
import {
  engagement, fmtCount, fmtRate, METRIC_WORD, setSocialMetric, socialMetric, socialPick, socialStats, socialUnavailable,
  summarizeSocials, type SocialMetric, type Tot,
} from "./socialStats";
import { usagePick, type WindowDays } from "./usage";

const ROW_CHEV = <svg class="us-chev" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4.2 2.5L7.8 6L4.2 9.5" /></svg>;
const METRIC_TABS: { id: SocialMetric; label: string }[] = [{ id: "views", label: "Views" }, { id: "likes", label: "Likes" }, { id: "posts", label: "Posts" }];
const NOUN: Record<SocialMetric, [string, string]> = { views: ["view", "views"], likes: ["like", "likes"], posts: ["post", "posts"] };
const count = (n: number, m: SocialMetric) => `${fmtCount(n)} ${NOUN[m][n === 1 ? 0 : 1]}`;
const TOP = 3;
export const who = (a: Connection) => a.handle || a.account_name || a.name;

/* A social account's place in the rail's numbers: views in the window, for the rows under Socials. */
export function socialNotes(accounts: Connection[], winDays: WindowDays) {
  const stats = socialStats.get();
  const sum = summarizeSocials(stats?.records || [], accounts, winDays, "", "views");
  return Object.fromEntries(sum.platforms.map(([p, t]) => [p, t.views])) as Record<string, number>;
}

const Stat = ({ label, value, tip }: { label: string; value: string; tip?: string }) =>
  <div class="us-stat" title={tip}><span class="us-stat-lbl">{label}</span><strong class="us-stat-val">{value}</strong></div>;

function AccountRow({ acc, tot, metric, winDays, showService, expanded, onToggle }: {
  acc: Connection; tot: Tot; metric: SocialMetric; winDays: WindowDays; showService: boolean; expanded: boolean; onToggle: () => void;
}) {
  const id = connectionId(acc), ready = connectionReady(acc), name = platformName(acc.platform);
  const sub = !ready ? (acc.expired ? "Sign-in expired" : "Not connected")
    : [showService ? name : acc.account_name, tot.posts ? `${tot.posts} ${tot.posts === 1 ? "post" : "posts"}` : "No posts yet"].filter(Boolean).join(" · ");
  const hasStats = !!(tot.views || tot.posts);
  const identity = <>
    {showService || !ready ? <span class="wg-mark us-mark"><PlatformIcon id={acc.platform} size={15} /></span>
      : <span class={"wg-av us-av " + hueOf(id)} aria-hidden="true">{initialOf(who(acc))}</span>}
    <span class="us-id"><strong class="us-who">{who(acc)}</strong><span class={"us-sub" + (acc.expired ? " warn" : "")}>{sub}</span></span>
  </>;
  const action = acc.expired ? "Reconnect" : "Connect";
  const connect = <button type="button" class="pill sm" aria-label={action + " " + who(acc)} onClick={() => openSetup("connections")}>{action}</button>;
  if (!ready && !hasStats) return (
    <div class="us-item" data-k={id}>
      <div class="us-row ss-connect">{identity}{connect}</div>
    </div>
  );
  return (
    <div class={"us-item" + (expanded ? " open" : "")} data-k={id}>
      <button type="button" class="us-row" aria-expanded={expanded ? "true" : "false"} title={[name + " " + who(acc), sub].join("\n")} onClick={onToggle}>
        {identity}
        <span class="us-right"><span class="us-pct">{count(tot[metric], metric)}</span>{ROW_CHEV}</span>
      </button>
      <Grow open={expanded} cls="us-grow">
        <div class="us-detail">
          {hasStats ? <dl class="ss-facts">
            <div><dt>Views</dt><dd>{fmtCount(tot.views)}</dd></div>
            <div><dt>Likes</dt><dd>{fmtCount(tot.likes)}</dd></div>
            <div><dt>Comments</dt><dd>{fmtCount(tot.comments)}</dd></div>
            <div><dt>Shares</dt><dd>{fmtCount(tot.shares)}</dd></div>
            <div><dt>Engagement</dt><dd>{fmtRate(engagement(tot))}</dd></div>
          </dl> : <p class="us-note">Nothing posted to {who(acc)} in the last {winDays} days.</p>}
          <div class="ss-meta">
            <p class="us-detail-meta">{[acc.account_name, name, hasStats ? `Last ${winDays} days` : ""].filter(Boolean).join(" · ")}</p>
            {!ready && connect}
          </div>
        </div>
      </Grow>
    </div>
  );
}

/* The line beside the crumb: when the numbers were last read from the services. */
export const socialChecked = () => { const s = socialStats.get(); return s?.checked ? "Checked " + ago(s.checked) : ""; };

export function SocialsBody({ platform, winDays }: { platform: string; winDays: WindowDays }) {
  const { items } = connections.watch(), stats = socialStats.use(), unavailable = socialUnavailable.use(), cards = lib.use();
  const metric = socialMetric.use();
  const [expanded, setExpanded] = useState<Record<string, boolean>>({}), [more, setMore] = useState(false);
  const all = !platform, name = platform ? platformName(platform) : "";
  const sum = summarizeSocials(stats?.records || [], items, winDays, platform, metric);
  const accounts = sum.accounts.map(([id, tot]) => ({ acc: items.find((a) => connectionId(a) === id)!, tot })).filter((x) => x.acc);
  const activity = accounts.some(({ acc, tot }) => connectionReady(acc) || tot.posts || tot.views);
  const attention = accounts.filter((x) => x.acc.expired).length;
  const aside = attention ? `${attention} ${attention === 1 ? "needs" : "need"} attention` : accounts.length > 1 ? String(accounts.length) : undefined;
  const toggle = (id: string) => setExpanded((p) => ({ ...p, [id]: !p[id] }));

  /* All socials draws one line per service; one service draws one per account. */
  const series: Series[] = all
    ? PLATFORMS.map((p, i) => ({ id: p, name: platformName(p), color: seriesColor(i), values: sum.days.map((d) => d[p]?.[metric] || 0) })).filter((s) => items.some((a) => a.platform === s.id))
    : accounts.map(({ acc }, i) => ({ id: connectionId(acc), name: who(acc), color: seriesColor(i), values: sum.days.map((d) => d[connectionId(acc)]?.[metric] || 0) }));
  const parts = series.map((s) => ({ id: s.id, name: s.name, color: s.color, value: s.values.reduce((a, b) => a + b, 0) }))
    .map((p) => ({ ...p, said: count(p.value, metric) })).filter((p) => p.value > 0).sort((a, b) => b.value - a.value);
  const note = !accounts.length ? (all ? "Connect an account to see how your shorts do." : `No ${name} account connected.`)
    : !stats ? (unavailable ? "Stats unavailable. Try refreshing." : "Loading stats…")
    : !sum.all.posts && !sum.all.views ? `Nothing posted in the last ${winDays} days.`
    : !sum.all[metric] ? `No ${NOUN[metric][1]} in the last ${winDays} days.` : "";
  const rate = engagement(sum.all);
  const tip = (t: Tot) => `${fmtCount(t.views)} views · ${fmtCount(t.likes)} likes · ${fmtCount(t.comments)} comments · ${fmtCount(t.shares)} shares`;
  const tops = sum.shorts.filter((s) => s.tot.views > 0 || s.tot.posts > 0), shown = more ? tops : tops.slice(0, TOP);
  /* Where a short did this: the services for All socials, the accounts inside one service. */
  const where = (ids: string[]) => {
    const on = ids.map((id) => items.find((a) => connectionId(a) === id)).filter(Boolean) as Connection[];
    return all ? PLATFORMS.filter((p) => on.some((a) => a.platform === p)).map(platformName).join(", ") : on.map(who).join(", ");
  };

  return (
    <>
      <Group id="us-sec-accts" title="Accounts" titleId="us-h-limits" act={aside ? <span class="us-sec-aside">{aside}</span> : undefined}>
        <MorphPane k={"social:" + platform} cls="us-accts-pane">
          {accounts.length > 0 ? accounts.map(({ acc, tot }) => (
            <AccountRow key={connectionId(acc)} acc={acc} tot={tot} metric={metric} winDays={winDays} showService={all} expanded={!!expanded[connectionId(acc)]} onToggle={() => toggle(connectionId(acc))} />
          )) : <div class="us-empty ss-empty" data-k={"empty:" + platform}>
            <span>{all ? "No social accounts connected. Connect YouTube, Instagram or TikTok to see how your shorts do." : `No ${name} account connected.`}</span>
            <button type="button" class="pill sm" onClick={() => openSetup("connections")}>Open Connections</button>
          </div>}
        </MorphPane>
      </Group>
      {activity && <Group id="us-sec-activity" title="Activity" titleId="us-h-days" act={<SlideTabs<SocialMetric> id="us-social-seg" cls="compact us-metric-seg" label="Activity metric" value={metric} onChange={setSocialMetric} items={METRIC_TABS} />}>
        {unavailable && stats && <p class="us-empty coffee-inline" role="status">Refresh failed. Showing the last numbers loaded.</p>}
        {accounts.length > 0 && stats && <div class="us-summary">
          <Stat label="Today" value={fmtCount(sum.today[metric])} tip={tip(sum.today)} />
          <Stat label={`Last ${winDays}d`} value={fmtCount(sum.all[metric])} tip={tip(sum.all)} />
          <Stat label="Engagement" value={fmtRate(rate)} tip="Likes, comments and shares for every 100 views" />
        </div>}
        <div class="us-chart-wrap">
          <DayChart ats={sum.starts} series={series} k={metric + ":" + platform} note={note || undefined} format={fmtCount} noun={NOUN[metric][1]}
            quiet="Nothing that day" label={METRIC_WORD[metric] + " each day" + (all ? "" : ", " + name)} />
          {!note && parts.length > 1 && <>
            <ShareBar label={METRIC_WORD[metric] + (all ? " by service" : " by account")} parts={parts} />
            <ul class="us-legend" aria-label={all ? "Filter by service" : "Accounts"}>
              {parts.map((p) => <li key={p.id}><button type="button" class="us-leg-btn" title={all ? `Show ${p.name} only` : `Show ${p.name}`}
                onClick={() => (all ? usagePick.set(socialPick(p.id)) : setExpanded((e) => ({ ...e, [p.id]: true })))}>
                <i class="us-sw" style={{ background: p.color }} aria-hidden="true" /><span>{p.name}</span><em>{fmtCount(p.value)}</em>
              </button></li>)}
            </ul>
          </>}
        </div>
      </Group>}
      {tops.length > 0 && <Group id="us-sec-shorts" title="Top shorts" act={<button type="button" class="us-sec-link" onClick={() => openShorts("posted")}>All posted</button>}>
        <MorphPane k={"tops:" + platform + metric + (more ? 1 : 0)} cls="ss-tops">
          {shown.map((s) => {
            const c = cards.get(s.id), title = c ? promoName(c) : "Short";
            return (
              <button type="button" class="us-row ss-short" key={s.id} data-k={s.id} title={`Open ${title} in Shorts`} onClick={() => openShort(s.id)}>
                <span class="ss-thumb" aria-hidden="true">{c && <img src={promoSrc(c, "cover")} alt="" loading="lazy" draggable={false} />}</span>
                <span class="us-id"><strong class="us-who">{title}</strong><span class="us-sub">{where(s.accounts)}</span></span>
                <span class="us-right"><span class="us-pct">{count(s.tot[metric], metric)}</span>{ROW_CHEV}</span>
              </button>
            );
          })}
          {tops.length > TOP && <button type="button" class="us-row ss-more" data-k="more" aria-expanded={more ? "true" : "false"} onClick={() => setMore(!more)}>
            {more ? "Show fewer" : `Show ${tops.length - TOP} more`}
          </button>}
        </MorphPane>
      </Group>}
    </>
  );
}
