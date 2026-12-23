/* Socials: how posted shorts did on each connected account. POST /api/shorts/stats answers with one row per
   account, short and day, the same shape /api/usage uses for AI turns, so Stats can window and sum both alike. */
import { api } from "../api";
import { cell } from "../store";
import { connectionId, PLATFORMS, type Connection } from "../promos/model";
import { dayIndex, dayStarts, readPref, type WindowDays } from "./usage";
import { remember } from "../saved";

/* Picks in the Stats rail: "social" is All socials, "social:youtube" one service. */
export const SOCIAL = "social";
export const socialPick = (platform: string) => SOCIAL + ":" + platform;
export const isSocialPick = (pick: string) => pick === SOCIAL || pick.startsWith(SOCIAL + ":");
export const pickPlatform = (pick: string) => (pick.startsWith(SOCIAL + ":") ? pick.slice(SOCIAL.length + 1) : "");

export type SocialMetric = "views" | "likes" | "posts";
export type SocialRecord = { t: number; account: string; short: string; views: number; likes: number; comments: number; shares: number; posts: number };
export type Tot = { views: number; likes: number; comments: number; shares: number; posts: number };
export const emptyTot = (): Tot => ({ views: 0, likes: 0, comments: 0, shares: 0, posts: 0 });
const add = (a: Tot, x: Partial<Tot>) => {
  a.views += x.views || 0; a.likes += x.likes || 0; a.comments += x.comments || 0; a.shares += x.shares || 0; a.posts += x.posts || 0;
};
const addTo = (map: Record<string, Tot>, key: string, x: Partial<Tot>) => add((map[key] ||= emptyTot()), x);

export const socialMetric = cell<SocialMetric>(readPref("stats_social_metric", ["views", "likes", "posts"], "views"));
export const setSocialMetric = (m: SocialMetric) => { socialMetric.set(m); remember("stats_social_metric", m); };
export const METRIC_WORD: Record<SocialMetric, string> = { views: "Views", likes: "Likes", posts: "Posts" };

/* 12,482 reads 12.5k: a view count keeps one more figure than a token count does. */
export function fmtCount(n: number) {
  const v = Math.round(n);
  if (v < 1000) return String(v);
  if (v < 99950) return (v / 1e3).toFixed(1).replace(/\.0$/, "") + "k";
  if (v < 999500) return Math.round(v / 1e3) + "k";
  return (v / 1e6).toFixed(v >= 1e7 ? 0 : 1).replace(/\.0$/, "") + "M";
}
/* Likes, comments and shares for every hundred views. */
export const engagement = (t: Tot) => (t.views > 0 ? ((t.likes + t.comments + t.shares) / t.views) * 100 : null);
export const fmtRate = (r: number | null) => (r === null ? "–" : (r >= 10 ? r.toFixed(0) : r.toFixed(1)) + "%");

export const socialStats = cell<{ checked: number; records: SocialRecord[] } | null>(null);
export const socialUnavailable = cell(false);
let seq = 0;
export async function loadSocialStats(refresh = false) {
  const id = ++seq;
  try {
    const r = await api("/api/shorts/stats", { since: dayStarts(30)[0], refresh });
    if (id !== seq) return;
    if (r?.ok === false || !Array.isArray(r?.records)) throw new Error("stats unavailable");
    socialStats.set({ checked: Number(r.checked) || 0, records: r.records });
    socialUnavailable.set(false);
  } catch { if (id === seq) socialUnavailable.set(true); }
}

/* The window for one pick. Series are services for All socials and accounts inside one service. Services and shorts
   come ordered by the metric in view, largest first. */
export function summarizeSocials(records: SocialRecord[], accounts: Connection[], windowDays: WindowDays, platform: string, metric: SocialMetric) {
  const starts = dayStarts(windowDays), since = starts[0], today = starts[starts.length - 1];
  const byId = new Map(accounts.map((a) => [connectionId(a), a]));
  const mine = accounts.filter((a) => !platform || a.platform === platform);
  const days: Record<string, Tot>[] = starts.map(() => ({}));
  const all = emptyTot(), now = emptyTot(), byPlatform: Record<string, Tot> = {}, byAccount: Record<string, Tot> = {}, byShort: Record<string, Tot> = {};
  const shortAccounts: Record<string, Set<string>> = {};
  for (const x of records) {
    if (!x || x.t < since) continue;
    const a = byId.get(x.account);
    if (!a || (platform && a.platform !== platform)) continue;
    add(all, x); addTo(byPlatform, a.platform, x); addTo(byAccount, x.account, x); addTo(byShort, x.short, x);
    (shortAccounts[x.short] ||= new Set()).add(x.account);
    if (x.t >= today) add(now, x);
    addTo(days[dayIndex(x.t, starts)], platform ? x.account : a.platform, x);
  }
  const rank = (list: [string, Tot][]) => list.sort((p, q) => q[1][metric] - p[1][metric] || q[1].views - p[1].views);
  const activeDays = days.filter((d) => Object.values(d).some((t) => t.views > 0 || t.posts > 0)).length;
  return {
    starts, days, all, today: now, activeDays,
    platforms: rank(PLATFORMS.filter((p) => byPlatform[p]).map((p) => [p, byPlatform[p]] as [string, Tot])),
    /* accounts keep the order they are listed in everywhere else: by service, then as connected */
    accounts: PLATFORMS.flatMap((p) => mine.filter((a) => a.platform === p)).concat(mine.filter((a) => !PLATFORMS.includes(a.platform)))
      .map((a) => [connectionId(a), byAccount[connectionId(a)] || emptyTot()] as [string, Tot]),
    shorts: rank(Object.entries(byShort)).map(([id, tot]) => ({ id, tot, accounts: [...(shortAccounts[id] || [])] })),
  };
}
