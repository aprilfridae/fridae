/* One library, grouped by delivery state. The player opens over the selected tile,
   so browsing and closing never change the grid or its scroll position. */
import { useEffect, useRef } from "preact/hooks";
import { host } from "../host";
import { useStore } from "../store";
import { openSetup } from "../windows";
import { fmtCount } from "../usage/socialStats";
import { connections, schedule } from "./data";
import { loadEngine } from "./engine";
import { DeliveryCover } from "./Delivery";
import { backfill, restoreDrafts } from "./drafts";
import { nameOf } from "../remote/route";
import { Inspector } from "./Inspector";
import { Focus } from "./Focus";
import { checkMissing, libraryError, libraryLoading, loadPaired, loadPromos, syncDrafts, promoLen, promoName, promoSrc, promoWhen, useGallery } from "./lib";
import { dayTime, dayTimeShort, hush, notice, postsOf, postTotals, shelf, shortsAccount, shortsOpen, shortsQuery, shortsSeek, whenOf, type Entry, type ShortState } from "./library";
import { PLATFORMS } from "./model";
import { PlatformIcon } from "./platforms";
import { loadVoice } from "./voice";
import { ago } from "../util";
import "./promos.css";
import "./shorts.css";

const WORD: Record<ShortState, string> = { drafts: "Drafts", paired:"On other devices", ready: "Ready", scheduled: "Scheduled", posted: "Posted" };
const STATES: ShortState[] = ["drafts", "ready", "scheduled", "posted", "paired"];

/* What a tile says under its name (and in full on hover), and the flag on its cover when something needs a look. */
function tileLine(e: Entry): [string, string?] {
  const p = e.posts;
  if (e.card.delivery) return [e.card.delivery.machine ? nameOf(e.card.delivery.machine) : "From chat"];
  if (e.card.remote) return [nameOf(e.card.remote.machine)];
  if (p.state === "posted") return [fmtCount(postTotals(p.posted).views) + " views"];
  if (p.state === "scheduled") {
    if (p.posting.length) return ["Posting now"];
    const next = Math.min(...p.scheduled.map(whenOf), Infinity);
    return Number.isFinite(next) ? [dayTimeShort(next), dayTime(next)] : ["Could not post"];
  }
  const made = promoWhen(e.card);
  return [made ? ago(made / 1000) : "Ready"];
}
/* The services a short is on, always in the same order. */
const marksOf = (e: Entry) => { const on = new Set(e.posts.all.map((x) => x.platform)); return [...PLATFORMS.filter((p) => on.has(p)), ...[...on].filter((p) => !PLATFORMS.includes(p))]; };
function tileFlag(e: Entry): { text: string; tone: string } | null {
  const p = e.posts;
  if (p.posting.length) return null;
  if (p.state === "posted" && p.posted.length < p.all.length) return { text: `${p.posted.length} of ${p.all.length}`, tone: p.failed.length ? "warn" : "" };
  if (p.failed.length) return { text: "Failed", tone: "warn" };
  return null;
}

function Tile({ e, on, pick }: { e: Entry; on: boolean; pick: (id: string) => void }) {
  const c = e.card, flag = tileFlag(e), marks = marksOf(e), [line, full] = tileLine(e);
  return (
    <button type="button" class={"sh-tile" + (on ? " on" : "")} data-id={c.id} data-state={e.posts.state} aria-haspopup="dialog" aria-expanded={on ? "true" : "false"} onClick={() => pick(c.id)}>
      <span class="sh-cover">
        {c.delivery ? <DeliveryCover key={c.delivery.url} c={c}/> :
          <img src={promoSrc(c, "cover")} onError={() => { if (c.remote || e.posts.state === "ready") void checkMissing(c); }} alt="" loading="lazy" draggable={false} />}
        {flag && <span class={"sh-flag " + flag.tone}>{flag.text}</span>}
        {!!c.duration && <span class="sh-len">{promoLen(c.duration)}</span>}
      </span>
      <span class="sh-name" title={promoName(c)}>{promoName(c)}</span>
      <span class="sh-meta"><span title={full}>{e.posts.posting.length > 0 && <span class="pr-spin" aria-hidden="true" />}{line}</span>{marks.length > 0 && <span class="sh-marks" aria-hidden="true">{marks.map((m) => <PlatformIcon key={m} id={m} size={12} />)}</span>}</span>
    </button>
  );
}

function Notice() {
  const n = notice.use();
  const kept = useRef(n); if (n) kept.current = n;
  const show = n || kept.current;
  return (
    <div class={"sh-toast" + (n ? " on" : "")} role="status" aria-live="polite" inert={!n}>
      {show && <><span>{show.text}</span>{show.undo && <button type="button" class="linkish" onClick={() => { const u = show.undo!; hush(); u(); }}>Undo</button>}</>}
    </div>
  );
}

export function Promos() {
  const { items, loading } = schedule.use(), accounts = connections.use().items;
  const cards = useGallery(items);
  const seek = shortsSeek.use(), account = shortsAccount.use(), query = shortsQuery.use(), openId = shortsOpen.use();
  const libLoading = libraryLoading.use(), libError = libraryError.use();
  const projects = useStore((s) => s.projects), here = useStore((s) => s.nav.proj);
  const devices=useStore(s=>s.machines.filter(m=>m.online).map(m=>m.id).sort().join(","));
  useEffect(()=>{restoreDrafts(projects);syncDrafts();void backfill(syncDrafts);},[projects]);
  useEffect(()=>{void loadPaired();void backfill(syncDrafts);},[devices]);
  const root = useRef<HTMLDivElement>(null);
  const s = shelf(cards, items, account, query);
  const shown = s.all, inOrder = STATES.flatMap(k=>s[k]);
  const open = openId ? shown.find((e) => e.card.id === openId) : undefined;
  useEffect(() => {
    if (!seek || !shown.length) return;
    root.current?.querySelector("#sh-h-" + seek)?.scrollIntoView({ block: "start" });
    shortsSeek.set("");
  }, [seek, shown.length]);
  const pick = (id: string) => shortsOpen.set(id);
  const index = inOrder.findIndex(e => e === open);
  const step = (offset: number) => pick(inOrder[(index + offset + inOrder.length) % inOrder.length].card.id);
  const paired = !s.drafts.length && !s.paired.length && s.ready.length > 0 && s.scheduled.length > 0 && s.ready.length + s.scheduled.length <= 6;
  const readyColumns = Math.min(6 - s.scheduled.length, Math.max(3, s.ready.length));
  const grid = (list: Entry[]) => <div class="sh-grid">{list.map((e) => <Tile key={e.card.id} e={e} on={e.card.id === openId} pick={pick} />)}</div>;
  const home = projects.find((p) => p.path === here && p.shorts) || projects.find((p) => p.shorts);
  const acct = accounts.find((a) => (a.id || a.platform) === account);
  const empty = query.trim() ? `No shorts match “${query.trim()}”.`
    : acct ? `No shorts for ${acct.handle || acct.name} yet.` : "No shorts yet.";
  return (
    <div class="sh" ref={root}>
      <div class={"sh-lib" + (paired ? " paired" : "")} style={paired ? { "--ready-columns": String(readyColumns), "--scheduled-columns": String(6 - readyColumns) } : undefined}>
        {libError && !libLoading && !cards.size ? <p class="sh-empty" role="alert">{libError} <button type="button" class="linkish" onClick={() => void loadPromos()}>Retry</button></p>
          : !shown.length ? <div class="sh-empty">
            <p>{(libLoading || loading) && !cards.size ? "Loading shorts…" : empty}</p>
            {!cards.size && !libLoading && <>
              <p class="sub">Shorts are made in the chats of a Shorts project. Videos shared by your assistant appear here as drafts. Finished Shorts exports are ready to schedule.</p>
              <div class="act">{home ? <button type="button" class="pill" onClick={() => host.newChat(home.path)}>New chat in {home.name}</button>
                : <button type="button" class="pill" onClick={() => host.showNewProject()}>New Shorts project</button>}
                {!accounts.length && <button type="button" class="pill" onClick={() => openSetup("connections")}>Connect accounts</button>}</div>
            </>}
          </div>
          : STATES.filter((k) => s[k].length).map((k) => (
            <section class={"sh-sec sh-" + k} key={k} aria-labelledby={"sh-h-" + k}>
              <div class="st-sec-head"><h2 id={"sh-h-" + k}>{WORD[k]}</h2><div class="st-sec-act"><span class="us-sec-aside">{s[k].length}</span></div></div>
              {grid(s[k])}
            </section>
          ))}
      </div>
      {open ? <Focus id={open.card.id} root={root} step={inOrder.length > 1 ? step : undefined} notice={<Notice />}>
        {(details, showDetails, close) => <Inspector key={open.card.id} c={open.card} posts={postsOf(items, open.card.id)} preset={account}
          details={details} showDetails={showDetails} close={close} />}
      </Focus> : <Notice />}
    </div>
  );
}

export const promos = {
  async open() {
    await Promise.all([loadEngine(), loadVoice(), host.loadProjects(), loadPromos(), connections.request(), schedule.request()]);
  },
  /* From a chat's "Open in Shorts": the panel opens on that short. */
  show(id: string, _agent?: string) {
    shortsAccount.set(""); shortsQuery.set(""); shortsOpen.set(id);
    host.setView("promos");
  },
};
