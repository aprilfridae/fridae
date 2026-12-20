/* The Shorts panel: which account is in view, what is searched, which short is open, and the state of each
   short worked out from where it has been sent. */
import { cell } from "../store";
import { host } from "../host";
import { goScreen } from "../screen";
import { closeRoutines, closeSetup, closeUsage } from "../windows";
import { promoName, promoWhen, type Card } from "./lib";
import type { Schedule } from "./model";

export const shortsAccount = cell("");            /* "" is every account */
export const shortsQuery = cell("");
export const shortsOpen = cell("");               /* the short in the inspector, "" when it is shut */
export const shortsSeek = cell<ShortState | "">("");  /* a section to bring into view once the panel is up, "" when there is none */

/* A short is in exactly one section. Live anywhere: Posted. Otherwise queued, sending or failed anywhere: Scheduled.
   Otherwise it has been sent nowhere yet: Ready. */
export type ShortState = "drafts" | "paired" | "ready" | "scheduled" | "posted";
export type Posts = { all: Schedule[]; posted: Schedule[]; scheduled: Schedule[]; posting: Schedule[]; failed: Schedule[]; state: ShortState };
export function postsOf(items: Schedule[], shortId: string): Posts {
  const all = items.filter((x) => x.short_id === shortId);
  const of = (s: string) => all.filter((x) => x.status === s);
  const posted = of("posted"), scheduled = of("scheduled"), posting = of("posting"), failed = of("failed");
  return { all, posted, scheduled, posting, failed, state: posted.length ? "posted" : all.length ? "scheduled" : "ready" };
}
export const postTotals = (list: Schedule[]) => list.reduce((a, x) => {
  a.views += x.stats?.views || 0; a.likes += x.stats?.likes || 0; a.comments += x.stats?.comments || 0; a.shares += x.stats?.shares || 0;
  return a;
}, { views: 0, likes: 0, comments: 0, shares: 0, posts: list.length });
export const whenOf = (x: Schedule) => Date.parse(x.posted_at || x.publish_at || "") || 0;

/* Everything the panel lists, for one account and search. With an account chosen, a short counts by what happened on
   that account; shorts sent nowhere yet stay in, since they can still go to it. */
export type Entry = { card: Card; posts: Posts };
export function shelf(cards: Map<string, Card>, items: Schedule[], account: string, query: string) {
  const q = query.trim().toLowerCase(), all: Entry[] = [];
  const newest = [...cards.values()].sort((a, b) => promoWhen(b) - promoWhen(a) || (b.mtime || 0) - (a.mtime || 0));
  for (const card of newest) {
    if (q && ![promoName(card), card.caption_text, card.guide_name].some((t) => (t || "").toLowerCase().includes(q))) continue;
    if (card.delivery || card.remote) {
      if (!account) all.push({card,posts:{...postsOf([],card.id),state:card.delivery?"drafts":"paired"}});
      continue;
    }
    const every = postsOf(items, card.id);
    if (!account || every.state === "ready") { all.push({ card, posts: every }); continue; }
    const here = postsOf(items.filter((x) => x.account === account), card.id);
    if (here.all.length) all.push({ card, posts: here });
  }
  const next = (e: Entry) => Math.min(...e.posts.all.filter((x) => x.status !== "posted").map(whenOf), Infinity);
  const last = (e: Entry) => Math.max(...e.posts.posted.map(whenOf), 0);
  return {
    all,
    drafts: all.filter(e => e.posts.state === "drafts"),
    paired: all.filter(e => e.posts.state === "paired"),
    ready: all.filter((e) => e.posts.state === "ready"),
    scheduled: all.filter((e) => e.posts.state === "scheduled").sort((a, b) => next(a) - next(b)),
    posted: all.filter((e) => e.posts.state === "posted").sort((a, b) => last(b) - last(a)),
  };
}

/* A day and time the way the panel says them: "Today 4:30 PM", "Tomorrow 8:30 AM", "Sat 20 Dec, 8:30 AM". */
export function dayTime(ms: number) {
  if (!ms) return "";
  const d = new Date(ms), now = new Date(), day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const gap = Math.round((day(d) - day(now)) / 86400000), time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  const name = gap === 0 ? "Today" : gap === 1 ? "Tomorrow" : gap === -1 ? "Yesterday"
    : d.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" }) + ",";
  return name + " " + time;
}

/* The same words inside a sentence: "Scheduled for tomorrow 9:00 AM". */
export const dayTimeIn = (ms: number) => dayTime(ms).replace(/^(Today|Tomorrow|Yesterday)\b/, (w) => w.toLowerCase());

/* The same moment in the little room under a tile, beside up to three platform marks: "Today 8:30 PM", the weekday
   for the six days after ("Sat 8:30 AM"; "Tomorrow" spelled out would be cut at the hour), then "Dec 28, 4:30 PM".
   The tile's tooltip and the inspector say it in full. shorts.css sizes a tile for the widest of these. */
export function dayTimeShort(ms: number) {
  if (!ms) return "";
  const d = new Date(ms), now = new Date(), day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const gap = Math.round((day(d) - day(now)) / 86400000), time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (gap === 0) return "Today " + time;
  return (gap > 0 && gap < 7 ? d.toLocaleDateString([], { weekday: "short" }) : d.toLocaleDateString([], { day: "numeric", month: "short" }) + ",") + " " + time;
}

/* A day gone by in a word or two: "today", "yesterday", "Dec 16". The hour stays in the tooltip. */
export function dayOf(ms: number) {
  if (!ms) return "";
  const d = new Date(ms), now = new Date(), day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const gap = Math.round((day(d) - day(now)) / 86400000);
  return gap === 0 ? "today" : gap === -1 ? "yesterday" : d.toLocaleDateString([], { day: "numeric", month: "short" });
}

/* A short line the Shorts panel shows after an action, with a way back when there is one. */
export type Notice = { text: string; undo?: () => void; n: number };
export const notice = cell<Notice | null>(null);
let noticeT = 0, noticeN = 0;
export function say(text: string, undo?: () => void) {
  const n = ++noticeN;
  notice.set({ text, undo, n });
  clearTimeout(noticeT); noticeT = setTimeout(() => { if (notice.get()?.n === n) notice.set(null); }, undo ? 8000 : 5000) as unknown as number;
}
export const hush = () => { clearTimeout(noticeT); notice.set(null); };

/* Open the Shorts panel on one short, from a chat line or from Stats. */
const toPanel = () => goScreen(() => { closeSetup(); closeUsage(); closeRoutines(); host.setView("promos"); });
export function openShort(id: string) {
  shortsAccount.set(""); shortsQuery.set(""); shortsOpen.set(id);
  toPanel();
}
/* Open the panel, on one of its sections when asked ("All posted" in Stats). */
export function openShorts(section: ShortState | "" = "") { shortsOpen.set(""); shortsSeek.set(section); toPanel(); }
