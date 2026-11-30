/* Usage, laid out as Settings is: the sidebar turns into a list (every AI together, then each AI: its logo, its name
   and how much of its tightest limit is left), with a way back at its top, and the page takes the chat's place.
   Every AI together: each account's limits as bars, the last 14 days added up, and today in numbers. One AI:
   each of its limits as a ring, its last 14 days, and its day in numbers. The old page shows and hides it. */
import { useEffect, useState } from "preact/hooks";
import { useStore, type Sum } from "../store";
import { host } from "../host";
import { closeUsage } from "../windows";
import { aiName, caps } from "../ai";
import { More } from "../ui/More";
import { AiLogo } from "../ui/AiLogo";
import { Chevron, X } from "../ui/icons";
import { SideHead } from "../ui/SideHead";
import { ago, fmtTokens } from "../util";
import { LimitWindows, useNow } from "./Bars";
import { Days, Ring } from "./Charts";
import { checkedLine, limitAccounts, remainingPercent, type Account } from "./limits";
import { DAYS, loadUsage, usageAis, usageId, usagePick } from "./usage";

const NONE: Sum = { total: 0, input: 0, output: 0, cached: 0, cost: 0, turns: 0, quiet: 0 };
const ALL_ICON = <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><path d="M3 13.5V9M8 13.5V3M13 13.5V6.5" /></svg>;

const metric = (label: string, value: string) => <div><dt>{label}</dt><dd>{value}</dd></div>;
function Today({ s, first }: { s: Sum; first?: boolean }) {
  return (
    <>
      <dl class="us-metrics">
        {metric("New tokens", first ? "…" : fmtTokens(s.total - s.cached))}{metric("Read", fmtTokens(s.input))}{metric("Written", fmtTokens(s.output))}
        {metric("Read from cache", fmtTokens(s.cached))}{metric("About, at API prices", s.cost ? "$" + s.cost.toFixed(2) : "–")}
      </dl>
      <p class="us-note">{s.turns + (s.turns === 1 ? " turn" : " turns") + (s.quiet ? " · " + s.quiet + " not reported" : "") + ". New tokens, as each AI reports them: a guide, not a bill."}</p>
    </>
  );
}
/* the tightest limit an AI has left, over all its accounts */
function tightest(accounts: Account[], id: string) {
  const ws = accounts.filter((a) => usageId(a.ai) === id).flatMap((a) => a.windows);
  return ws.length ? Math.min(...ws.map(remainingPercent)) : null;
}

export function UsageWindow() {
  const status = useStore((s) => s.status), ais = useStore((s) => s.ais), usage = useStore((s) => s.usage), open = useStore((s) => s.usageOpen), now = useNow();
  const pick = usagePick.use(), [busy, setBusy] = useState(false);
  const accounts = limitAccounts(status), newest = Math.max(0, ...accounts.map((a) => a.checked));
  const days = usage ? usage.days : [], today = usage ? usage.today : {};
  const list = usageAis(ais.map((a) => a[0]), accounts.map((a) => a.ai), days.flatMap((d) => Object.keys(d.by)));
  const here = pick !== "all" && list.includes(pick) ? pick : "all";
  /* opened: the keyboard is on the page in the list */
  useEffect(() => { if (open) host.panelOpened(document.querySelector("#us-list button.on") as HTMLElement); }, [open]);
  const again = async () => { setBusy(true); try { await Promise.all([host.refresh(), loadUsage()]); } finally { setBusy(false); } };
  const row = (id: string, name: string, icon: any, note: string, low?: boolean) => (
    <li><button data-u={id} class={here === id ? "on" : ""} aria-current={here === id ? "page" : undefined} onClick={() => usagePick.set(id)}>
      {icon}<span>{name}</span>{note && <small class={"us-left" + (low ? " low" : "")}>{note}</small>}</button></li>
  );
  const sum14 = (id: string) => days.reduce((a, d) => a + (d.by[id] || 0), 0);

  return (
    <>
      <nav class="st-nav us-nav" aria-label="Usage of each AI">
        <SideHead title="Usage" back={() => closeUsage()} />
        <div class="st-nav-in" id="us-list">
          <ul class="st-menu">{row("all", "Every AI", ALL_ICON, "")}</ul>
          <div class="st-group"><h3 id="us-g-ais">Your AIs</h3>
            <ul class="st-menu" role="group" aria-labelledby="us-g-ais">
              {list.map((id) => { const left = tightest(accounts, id); return row(id, aiName(id), <span class="us-dot"><AiLogo ai={id} size={14} /></span>, left === null ? "" : left + "%", left !== null && left <= 20); })}
            </ul>
          </div>
        </div>
      </nav>
      <div class="st-main">
        <header class="st-head" data-drag>
          <nav aria-label="Usage breadcrumb"><ol class="st-crumb"><li>Usage</li><li aria-hidden="true" class="st-sep">{Chevron}</li><li aria-current="page">{here === "all" ? "Every AI" : aiName(here)}</li></ol></nav>
          <span class="st-head-note" id="us-checked">{newest ? "Limits checked " + ago(newest) : ""}</span>
          <span class="grow"></span>
          <button class={"icon" + (busy ? " busy" : "")} id="us-refresh" aria-label="Check again" title="Check again" onClick={again}><svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"><path d="M13.5 8a5.5 5.5 0 1 1-1.6-3.9" /><path d="M13.5 2.5v3h-3" /></svg></button>
          <button class="icon su-close" id="us-close" aria-label="Close" onClick={() => closeUsage()}>{X}</button>
        </header>
        <div class="su-body" id="us-body"><div class="st-page wide us-page" key={here}>
          {here === "all" ? <Every accounts={accounts} list={list} now={now} /> : <One id={here} accounts={accounts.filter((a) => usageId(a.ai) === here)} now={now} />}
          <section class="us-sec" aria-labelledby="us-h-days">
            <header class="us-sec-head"><h2 id="us-h-days">Last {DAYS} days</h2><span class="us-big-n">{fmtTokens(here === "all" ? list.reduce((a, id) => a + sum14(id), 0) : sum14(here))}<small> new tokens</small></span></header>
            <div class="us-card"><Days days={days} ais={here === "all" ? list.filter((id) => sum14(id) > 0) : [here]} label={"New tokens each day" + (here === "all" ? "" : ", " + aiName(here))} /></div>
          </section>
          <section class="us-sec" aria-labelledby="us-h-today">
            <h2 id="us-h-today">Today</h2>
            {here === "all" ? <Today s={usage ? usage.all : NONE} first={usage ? usage.first : false} /> : <Today s={today[here] || NONE} />}
            {here === "all" && <More>Tokens read, written and stored in cache are counted after every turn. Re-reads from cache are listed but not counted: they cost a fraction. Plans are limited by their own rules.</More>}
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
