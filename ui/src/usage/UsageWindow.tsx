/* Usage: each AI's plan limits, hero KPI strip, interactive 7d/14d/30d activity chart, token-mix / AI / project
   breakdowns, and today's snapshot. Everything stays truthful to actual numbers recorded in work/usage.jsonl. */
import { useEffect, useState } from "preact/hooks";
import { useStore, type Sum } from "../store";
import { host } from "../host";
import { aiName, caps } from "../ai";
import { More } from "../ui/More";
import { AiLogo } from "../ui/AiLogo";
import { SlideTabs } from "../ui/SlideTabs";
import { Chevron } from "../ui/icons";
import { ago, fmtTokens } from "../util";
import { LimitWindows, useNow } from "./Bars";
import { aiColor, Days, Ring, ShareBar, type ShareSeg } from "./Charts";
import { checkedLine, limitAccounts, overallLeft, type Account } from "./limits";
import {
  emptySum, formatMetric, learningIn, loadUsage, newTokens, setUsageMetric, setUsageWindow,
  summarizeWindow, usageAis, usageId, usageMetric, usagePick, usageWindow,
  type UsageMetric, type WindowDays,
} from "./usage";
import { Brand } from "../ui/Brand";

const ALL_ICON = <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="M3 13.5V9M8 13.5V3M13 13.5V6.5" /></svg>;

const metricTile = (label: string, value: string, sub?: string) => (
  <div class="us-tile">
    <dt>{label}</dt>
    <dd>{value}</dd>
    {sub && <span class="us-tile-sub">{sub}</span>}
  </div>
);

function Today({ s, first }: { s: Sum; first?: boolean }) {
  const newTok = first ? "…" : fmtTokens(newTokens(s));
  return (
    <div class="us-card">
      <dl class="us-metrics">
        {metricTile("New tokens", newTok)}
        {metricTile("Fresh input", fmtTokens(s.input))}
        {metricTile("Written", fmtTokens(s.output))}
        {metricTile("Cache write", fmtTokens(s.cacheWrite))}
        {metricTile("Read from cache", fmtTokens(s.cached))}
        {metricTile("About, at API prices", s.cost ? "$" + s.cost.toFixed(2) : "–")}
      </dl>
      <p class="us-note us-today-note">
        {s.turns + (s.turns === 1 ? " turn" : " turns") + (s.quiet ? " · " + s.quiet + " not reported" : "") + ". New tokens, as each AI reports them: a guide, not a bill."}
      </p>
    </div>
  );
}

const plural = (n: number, w: string) => n + w + (n === 1 ? "" : "s");
/* "3 notes · 1 rule · 2 skills · About you": what was learned, by kind */
function learnedLine(l: ReturnType<typeof learningIn>) {
  const parts = [l.notes ? plural(l.notes, " note") : "", l.rules ? plural(l.rules, " rule") : "", l.skills ? plural(l.skills, " skill") : "", l.profile ? "About you" + (l.profile > 1 ? " ×" + l.profile : "") : ""].filter(Boolean);
  return parts.length ? parts.join(" · ") : "Nothing new yet";
}


export function UsageWindow() {
  const status = useStore((s) => s.status), ais = useStore((s) => s.ais), usage = useStore((s) => s.usage), projects = useStore((s) => s.projects), open = useStore((s) => s.usageOpen), now = useNow(open);
  const pick = usagePick.use(), winDays = usageWindow.use(), metric = usageMetric.use(), [busy, setBusy] = useState(false);
  const accounts = limitAccounts(status), newest = Math.max(0, ...accounts.map((a) => a.checked));
  const records = usage ? usage.records : [];
  const today = usage ? usage.today : {};
  const list = usageAis(ais.map((a) => a[0]), accounts.map((a) => a.ai), (usage ? usage.days : []).flatMap((d) => Object.keys(d.by)));
  const here = pick !== "all" && list.includes(pick) ? pick : "all";
  /* opened: the keyboard is on the page in the list */
  useEffect(() => { if (open) host.panelOpened(document.querySelector("#us-list button.on") as HTMLElement); }, [open]);
  if (!open) return null;

  const again = async () => { setBusy(true); try { await Promise.all([host.refresh(), loadUsage()]); } finally { setBusy(false); } };
  const row = (id: string, name: string, icon: any, note: string, low?: boolean) => (
    <li><button data-u={id} class={here === id ? "on" : ""} aria-current={here === id ? "page" : undefined} onClick={() => usagePick.set(id)}>
      {icon}<span>{name}</span>{note && <small class={"us-left" + (low ? " low" : "")}>{note}</small>}</button></li>
  );

  const win = summarizeWindow(records, winDays, projects, here);
  const avgDailyNew = newTokens(win.all) / Math.max(win.activeDays || 1, 1);
  const todaySum = here === "all" ? (usage ? usage.all : emptySum()) : (today[here] || emptySum());
  const learn = learningIn(records, (usage && usage.learned) || [], winDays, here);
  const cachePct = win.cacheHitRate !== null ? Math.round(win.cacheHitRate * 100) + "%" : "–";

  const chartAis = here === "all" ? win.byAi.map(([id]) => id) : [here];
  const chartTotal = win.byAi.reduce((acc, [, s]) => acc + (metric === "new" ? newTokens(s) : metric === "total" ? s.total : metric === "turns" ? s.turns : s.cost), 0);

  const tokenMix: ShareSeg[] = [
    { label: "Fresh input", value: win.all.input, color: "var(--accent)" },
    { label: "Written output", value: win.all.output, color: "oklch(0.70 0.145 156)" },
    { label: "Cache write", value: win.all.cacheWrite, color: "oklch(0.72 0.145 72)" },
    { label: "Read from cache", value: win.all.cached, color: "color-mix(in srgb, var(--dim) 55%, transparent)" },
  ];

  const aiShare: ShareSeg[] = win.byAi.map(([id, s]) => ({
    id,
    label: aiName(id),
    value: newTokens(s),
    color: aiColor(id),
  }));

  const maxProjTokens = Math.max(...win.projects.map((p) => newTokens(p.sum)), 1);

  return (
    <>
      <nav class="st-nav us-nav" aria-label="Usage of each AI">
        <div class="side-head" data-drag><Brand /></div>
        <div class="st-nav-in" id="us-list">
          <ul class="st-menu">{row("all", "Every AI", ALL_ICON, "")}</ul>
          <div class="st-group"><h3 id="us-g-ais">Your AIs</h3>
            <ul class="st-menu" role="group" aria-labelledby="us-g-ais">
              {list.map((id) => { const left = overallLeft(accounts, id, usageId); return row(id, aiName(id), <span class="us-dot"><AiLogo ai={id} size={14} /></span>, left === null ? "" : left + "%", left !== null && left <= 20); })}
            </ul>
          </div>
        </div>
      </nav>
      <div class="st-main">
        <header class="st-head" data-drag>
          <nav aria-label="Usage breadcrumb"><ol class="st-crumb"><li>Usage</li><li aria-hidden="true" class="st-sep">{Chevron}</li><li aria-current="page">{here === "all" ? "Every AI" : aiName(here)}</li></ol></nav>
          <span class="st-head-note" id="us-checked">{newest ? "Limits checked " + ago(newest) : ""}</span>
          <span class="grow"></span>
          <SlideTabs<string>
            id="us-win-seg"
            cls="compact us-win-seg"
            label="Time window"
            value={String(winDays)}
            onChange={(v) => setUsageWindow(Number(v) as WindowDays)}
            items={[{ id: "7", label: "7d" }, { id: "14", label: "14d" }, { id: "30", label: "30d" }]}
          />
          <button class={"icon" + (busy ? " busy" : "")} id="us-refresh" aria-label="Check again" title="Check again" onClick={again}><svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9" /><path d="M13.5 2.5v3h-3" /></svg></button>
        </header>
        <div class="su-body" id="us-body"><div class="st-page wide us-page" key={here}>
          {here === "all" ? <Every accounts={accounts} list={list} now={now} /> : <One id={here} accounts={accounts.filter((a) => usageId(a.ai) === here)} now={now} />}

          {/* Hero KPI summary strip for the selected time window */}
          <section class="us-sec" aria-label={`Last ${winDays} days overview`}>
            <div class="us-kpis">
              <div class="us-kpi">
                <span class="us-kpi-lbl">New tokens · {winDays}d</span>
                <strong class="us-kpi-val">{fmtTokens(newTokens(win.all))}</strong>
                <span class="us-kpi-sub">{win.activeDays ? fmtTokens(Math.round(avgDailyNew)) + " / active day" : "No activity yet"}</span>
              </div>
              <div class="us-kpi">
                <span class="us-kpi-lbl">Turns &amp; chats</span>
                <strong class="us-kpi-val">{win.all.turns}</strong>
                <span class="us-kpi-sub">{win.chats ? win.chats + (win.chats === 1 ? " chat · " : " chats · ") : ""}{win.activeDays}/{winDays} active days</span>
              </div>
              <div class="us-kpi">
                <span class="us-kpi-lbl">Cache efficiency</span>
                <strong class="us-kpi-val">{cachePct}</strong>
                <span class="us-kpi-sub">{win.all.cached ? fmtTokens(win.all.cached) + " read from cache" : "No cached reads yet"}</span>
              </div>
              <div class="us-kpi">
                <span class="us-kpi-lbl">Est. API value</span>
                <strong class="us-kpi-val">{win.all.cost > 0 ? "$" + win.all.cost.toFixed(2) : "–"}</strong>
                <span class="us-kpi-sub">{todaySum.cost > 0 ? "Today $" + todaySum.cost.toFixed(2) : win.all.quiet ? win.all.quiet + " turns unreported" : "Estimated from reported cost"}</span>
              </div>
              <div class="us-kpi us-kpi-learn" id="us-learning">
                <span class="us-kpi-lbl">Learning · {winDays}d</span>
                <strong class="us-kpi-val">{learn.total}<small> learned</small></strong>
                <span class="us-kpi-sub">{learnedLine(learn)}</span>
                <span class="us-kpi-sub">{learn.reviews ? plural(learn.reviews, " review") + " · " + fmtTokens(learn.tokens) + " tokens" + (here === "all" && learn.byAi.length > 1 ? " · " + learn.byAi.map(([id, n]) => aiName(id) + " " + n).join(", ") : "") : "No reviews yet"}</span>
              </div>
            </div>
          </section>

          {/* Daily activity chart with metric switcher */}
          <section class="us-sec" aria-labelledby="us-h-days">
            <header class="us-sec-head">
              <h2 id="us-h-days">Last {winDays} days</h2>
              <SlideTabs<UsageMetric>
                id="us-metric-seg"
                cls="compact us-metric-seg"
                label="Chart metric"
                value={metric}
                onChange={setUsageMetric}
                items={[
                  { id: "new", label: "New tokens" },
                  { id: "total", label: "Total" },
                  { id: "turns", label: "Turns" },
                  { id: "cost", label: "API est." },
                ]}
              />
              <span class="us-big-n">{formatMetric(chartTotal, metric)}<small>{metric === "cost" ? " est." : metric === "turns" ? " turns" : metric === "total" ? " total" : " new tokens"}</small></span>
            </header>
            <div class="us-card">
              <Days days={win.days} ais={chartAis} metric={metric} label={(metric === "cost" ? "Estimated cost" : metric === "turns" ? "Turns" : "Tokens") + " each day" + (here === "all" ? "" : ", " + aiName(here))} />
            </div>
          </section>

          {/* Proportional Breakdowns: Token Mix, AI Share (on Every AI), and Top Projects */}
          {(win.all.total > 0 || win.projects.length > 0) && (
            <section class="us-sec" aria-label="Usage breakdowns">
              <div class="us-split">
                {win.all.total > 0 && (
                  <div class="us-card">
                    <ShareBar label="Token mix" aside={fmtTokens(win.all.total) + " total"} segments={tokenMix} format={fmtTokens} />
                  </div>
                )}
                {here === "all" && aiShare.length > 0 && (
                  <div class="us-card">
                    <ShareBar label="By AI" aside={win.byAi.length + (win.byAi.length === 1 ? " active AI" : " AIs")} segments={aiShare} format={fmtTokens} onPick={(id) => usagePick.set(id)} />
                  </div>
                )}
              </div>
              {win.projects.length > 0 && (
                <div class="us-card us-proj-card">
                  <div class="us-share-head"><h3>Top projects · {winDays}d</h3><span>{win.projects.length} {win.projects.length === 1 ? "project" : "projects"}</span></div>
                  <ul class="us-proj-list">
                    {win.projects.map((pr) => {
                      const val = newTokens(pr.sum);
                      const pct = Math.max(2, Math.round((val / maxProjTokens) * 100));
                      return (
                        <li class="us-proj-row" title={pr.path || "No project assigned"}>
                          <div class="us-proj-info">
                            <span class="us-proj-name">{pr.name}</span>
                            <span class="us-proj-meta">{pr.sum.turns} {pr.sum.turns === 1 ? "turn" : "turns"}{pr.sum.cost > 0 ? " · $" + pr.sum.cost.toFixed(2) : ""}</span>
                            <strong class="us-proj-val">{fmtTokens(val)}</strong>
                          </div>
                          <div class="us-proj-track" aria-hidden="true"><div class="us-proj-fill" style={{ width: pct + "%" }} /></div>
                        </li>
                      );
                    })}
                  </ul>
                </div>
              )}
            </section>
          )}

          <section class="us-sec" aria-labelledby="us-h-today">
            <h2 id="us-h-today">Today</h2>
            <Today s={todaySum} first={here === "all" && usage ? usage.first : false} />
            {here === "all" && <More>Tokens read, written and stored in cache are counted after every turn. Re-reads from cache are listed separately so your active prompt volume stands out. Cost is summed only where the AI reports it.</More>}
          </section>
        </div></div>
      </div>
    </>
  );
}

/* every AI together: each account's limits, small, as bars */
function Every({ accounts, list, now }: { accounts: Account[]; list: string[]; now: number }) {
  const quiet = list.filter((id) => !accounts.some((a) => usageId(a.ai) === id)).map(aiName);
  return (
    <section class="us-sec" aria-labelledby="us-h-limits">
      <h2 id="us-h-limits">How much is left</h2>
      {accounts.length ? (
        <div class="us-grid">
          {accounts.map((a) => (
            <article class="us-acct"><header><h3><span class="us-dot"><AiLogo ai={usageId(a.ai)} size={14} /></span>{a.label}</h3><span>{checkedLine(a)}</span></header>
              {a.windows.length > 0 ? <LimitWindows windows={a.windows} now={now} /> : <p class="us-note">{a.error || "No limits reported."}</p>}</article>
          ))}
        </div>
      ) : <p class="us-note">Shown after Claude’s next turn: it reports them each time it answers.</p>}
      {quiet.length > 0 && <p class="us-note">{quiet.join(", ").replace(/, ([^,]*)$/, " and $1") + (quiet.length > 1 ? " do not report their limits." : " does not report its limits.")}</p>}
    </section>
  );
}

/* one AI: each of its limits as a ring, account by account */
function One({ id, accounts, now }: { id: string; accounts: Account[]; now: number }) {
  return (
    <section class="us-sec" aria-labelledby="us-h-limits">
      <h2 id="us-h-limits">How much is left</h2>
      {accounts.length ? accounts.map((a) => (
        <div class="us-card us-rings-card">
          {(accounts.length > 1 || a.checked) && <header class="us-card-head"><h3>{a.label}</h3><span>{checkedLine(a)}</span></header>}
          {a.windows.length ? <div class="us-rings">{a.windows.map((w) => <Ring w={w} now={now} />)}</div> : <p class="us-note">{a.error || "No limits reported."}</p>}
        </div>
      )) : <p class="us-note">{caps(id).limits === false ? aiName(id) + " does not report its limits, so only what it used is shown." : "Shown after " + aiName(id) + "’s next turn: it reports them each time it answers."}</p>}
    </section>
  );
}
