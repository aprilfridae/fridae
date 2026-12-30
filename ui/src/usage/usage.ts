/* Tokens used: POST /api/usage across this computer and online paired computers, merged & deduplicated into one unified activity view. */
import { api } from "../api";
import { cell, store, type Learned, type Machine, type Project, type Sum, type UsageDay } from "../store";
import { host } from "../host";
import { aiName } from "../ai";
import { at, bare } from "../remote/route";
import { fmtTokens } from "../util";
import { remember, remembered } from "../saved";

/* What the Stats panel shows: "all" or an AI's id for AI usage; "social" or "social:<platform>" for Socials (socialStats.ts). */
export const usagePick = cell("all");
export type WindowDays = 7 | 14 | 30;
export type UsageMetric = "new" | "total" | "turns" | "cost";

export const readPref = <T extends string>(k: string, ok: readonly T[], def: T): T => {
  const v = remembered(k) as T | null;
  return v && ok.includes(v) ? v : def;
};

export const usageWindow = cell<WindowDays>(Number(readPref("usage_days", ["7", "14", "30"], "14")) as WindowDays);
export const usageMetric = cell<UsageMetric>(readPref("usage_metric", ["new", "turns"], "new"));
export const setUsageWindow = (d: WindowDays) => { usageWindow.set(d); remember("usage_days", d); };
export const setUsageMetric = (m: UsageMetric) => { const n: UsageMetric = m === "turns" ? "turns" : "new"; usageMetric.set(n); remember("usage_metric", n); };

const AI_ORDER = ["claude", "gemini", "chatgpt", "cursor", "opencode", "grokbot"];
export const aiRank = (id: string) => { const i = AI_ORDER.indexOf(id); return i < 0 ? 99 : i; };
const MAX_DAYS = 30;
export const usageId = (ai: string) => (ai === "codex" ? "chatgpt" : ai);
/* OpenCode reports no plan limits, so Accounts leaves out limit bars for it, while Activity still includes its tokens and estimated API cost. */
export const hasLimitBars = (ai: string) => usageId(ai) !== "opencode";
export const inStats = (ai: string) => Boolean(usageId(ai));
export function usageAis(ais: string[], limited: string[], ran: string[]) {
  return [...new Set([...ais, ...limited, ...ran].filter(inStats).map(usageId))].sort((a, b) => aiRank(a) - aiRank(b) || a.localeCompare(b));
}

export const emptySum = (): Sum => ({ total: 0, input: 0, output: 0, cached: 0, cacheWrite: 0, cost: 0, costed: 0, turns: 0, quiet: 0 });
const addRec = (a: Sum, x: any) => {
  a.total += x.total || 0; a.input += x.input || 0; a.output += x.output || 0;
  a.cached += x.cache_read || 0; a.cacheWrite += x.cache_write || 0;
  if (typeof x.cost === "number" && Number.isFinite(x.cost)) { a.cost += x.cost; a.costed += 1; }
  a.turns += 1; if (x.unreported) a.quiet += 1;
};
const addTo = (map: Record<string, Sum>, key: string, x: any) => addRec((map[key] ||= emptySum()), x);
const sumRecs = (list: any[]): Sum => { const a = emptySum(); for (const x of list) addRec(a, x); return a; };
export const newTokens = (s: Sum) => Math.max(0, s.total - s.cached);
export const metricValue = (s: Sum | undefined, m: UsageMetric) => !s ? 0 : m === "new" ? newTokens(s) : m === "total" ? s.total : m === "turns" ? s.turns : s.cost;
export const formatMetric = (v: number, m: UsageMetric) =>
  m === "cost" ? (v > 0 ? (v < 0.01 ? "<$0.01" : "$" + (v >= 100 ? v.toFixed(0) : v.toFixed(2))) : "$0") : m === "turns" ? String(Math.round(v)) : fmtTokens(Math.round(v));

const turnsText = (n: number) => n + (n === 1 ? " turn" : " turns");
const said = (id: string, s: Sum) => [
  s.turns > s.quiet ? `${turnsText(s.turns - s.quiet)} · ${fmtTokens(s.input)} in, ${fmtTokens(s.output)} out${s.cached ? `, ${fmtTokens(s.cached)} read from cache` : ""}${s.cost ? ` · about $${s.cost.toFixed(2)} at API prices` : ""}` : "",
  s.quiet ? `${turnsText(s.quiet)} not reported by ${aiName(id)} over this connection` : "",
].filter(Boolean).join(" · ");

const todaySec = () => { const d = new Date(); d.setHours(0, 0, 0, 0); return d.getTime() / 1000; };
export const dayStarts = (n: number) => {
  const day = new Date(); day.setHours(0, 0, 0, 0);
  return Array.from({ length: n }, (_, i) => { const d = new Date(day); d.setDate(d.getDate() - (n - 1 - i)); return d.getTime() / 1000; });
};
export const dayIndex = (t: number, starts: number[]) => { let i = starts.length - 1; while (i > 0 && t < starts[i]) i--; return i; };
function bucketDays(recs: any[], starts: number[]): UsageDay[] {
  const days: UsageDay[] = starts.map((atSec) => ({ at: atSec, by: {} }));
  for (const x of recs) { const id = usageId(String(x.ai || "")); if (id) addTo(days[dayIndex(x.t, starts)].by, id, x); }
  return days;
}
function sumByAi(recs: any[]): Record<string, Sum> {
  const out: Record<string, Sum> = {};
  for (const x of recs) addTo(out, usageId(String(x.ai || "")), x);
  return out;
}
const bareChat = (chat: any) => { const s = String(chat || ""), i = s.lastIndexOf("~"); return i >= 0 ? s.slice(i + 1) : bare(s); };
const projectName = (path: string, known: Project[]) => !path ? "Unassigned" : known.find((p) => p.path === path)?.name || path.split(/[\\/]/).filter(Boolean).pop() || path;

export function summarizeWindow(records: any[], windowDays: WindowDays, knownProjects: Project[], filterAi: string) {
  const starts = dayStarts(windowDays), since = starts[0], days: UsageDay[] = starts.map((atSec) => ({ at: atSec, by: {} }));
  const all = emptySum(), byAiMap: Record<string, Sum> = {}, projMap: Record<string, Sum> = {}, chats = new Set<string>();
  for (const x of records) {
    if (!x || x.t < since) continue;
    const id = usageId(String(x.ai || ""));
    if (!id || (filterAi !== "all" && id !== filterAi)) continue;
    addRec(all, x); addTo(byAiMap, id, x); addTo(projMap, String(x.project || ""), x);
    if (x.chat) chats.add(bareChat(x.chat));
    addTo(days[dayIndex(x.t, starts)].by, id, x);
  }
  const activeDays = days.filter((d) => Object.values(d.by).some((s) => s.turns > 0)).length;
  const byNew = (a: Sum, b: Sum) => newTokens(b) - newTokens(a) || b.turns - a.turns;
  const byAi = Object.entries(byAiMap).sort((a, b) => byNew(a[1], b[1]));
  const projects = Object.entries(projMap).map(([path, sum]) => ({ path, name: projectName(path, knownProjects), sum })).sort((a, b) => byNew(a.sum, b.sum)).slice(0, 6);
  const promptTotal = all.input + all.cached + all.cacheWrite;
  return { days, all, byAi, projects, chats: chats.size, activeDays, cacheHitRate: promptTotal > 0 ? all.cached / promptTotal : null };
}

function buildUsage(r: any, aisList: string[], anyBusy: boolean) {
  if (r?.ok === false || !Array.isArray(r?.records)) throw new Error("Usage records unavailable");
  const today = todaySec(), starts = dayStarts(MAX_DAYS);
  const recs = r.records.filter((x: any) => x.t >= starts[0]), now = recs.filter((x: any) => x.t >= today);
  const ran = [...new Set(aisList.concat(now.map((x: any) => x.ai).filter(Boolean)))];
  const rows = ran.map((id) => [id, sumRecs(now.filter((x: any) => x.ai === id))] as [string, Sum]).filter(([, s]) => s.turns)
    .map(([id, s]) => [id, s, s.quiet === s.turns ? "–" : fmtTokens(newTokens(s)), said(id, s)] as [string, Sum, string, string]);
  const learned: Learned[] = Array.isArray(r?.learning?.learned?.events) ? r.learning.learned.events : [];
  return { all: sumRecs(now), first: !now.length && anyBusy, rows, today: sumByAi(now), days: bucketDays(recs, starts), records: recs, learned };
}

export const remoteUsageCache = cell<Record<string, { status: any; usage: ReturnType<typeof buildUsage>; at: number }>>({});
export const usageUnavailable = cell(false);
export async function loadUsage() {
  try {
    const r = await api("/api/usage", { since: dayStarts(MAX_DAYS)[0] });
    store.set({ usage: buildUsage(r, store.get().ais.map((a) => a[0]), !!host.anyBusy()) });
    usageUnavailable.set(false);
  } catch { usageUnavailable.set(true); }
}
async function loadUsageFor(prefix: string) {
  try {
    const [st, ur] = await Promise.all([api(prefix + "/api/status"), api(prefix + "/api/usage", { since: dayStarts(MAX_DAYS)[0] })]);
    return { status: st || {}, usage: buildUsage(ur, Array.isArray(st?.ai?.offered) ? st.ai.offered : [], false) };
  } catch { return null; }
}
export async function loadAllRemoteUsage(machines: Machine[]) {
  const online = machines.filter((m) => m.online);
  if (!online.length) return;
  const hits = await Promise.all(online.map(async (m) => { const res = await loadUsageFor(at(m.id, "")); return res ? ([m.id, { ...res, at: Date.now() }] as const) : null; }));
  const next = { ...remoteUsageCache.get() };
  let changed = false;
  for (const hit of hits) if (hit) { next[hit[0]] = hit[1]; changed = true; }
  if (changed) remoteUsageCache.set(next);
}

export function mergeUsageRecords(sources: { machineId: string; usage: any }[]) {
  const starts = dayStarts(MAX_DAYS), since = starts[0], todayStart = todaySec(), seen = new Set<string>(), records: any[] = [];
  let first = false;
  for (const s of sources) {
    if (!s.usage) continue;
    if (s.usage.first) first = true;
    for (const x of Array.isArray(s.usage.records) ? s.usage.records : []) {
      if (!x || Number(x.t) < since) continue;
      const ai = usageId(String(x.ai || "")); if (!ai || !inStats(ai)) continue;
      const chatKey = x.chat ? bareChat(x.chat) : "";
      const sig = chatKey ? `${ai}|${chatKey}|${Math.round(Number(x.t) * 10)}|${x.input || 0}|${x.output || 0}|${x.total || 0}` : `${s.machineId}|${ai}|${x.t}|${x.input || 0}|${x.output || 0}|${x.total || 0}|${records.length}`;
      if (seen.has(sig)) continue;
      seen.add(sig); records.push(x);
    }
  }
  records.sort((a, b) => (Number(a.t) || 0) - (Number(b.t) || 0));
  const nowRecs = records.filter((x) => Number(x.t) >= todayStart);
  return { records, today: sumByAi(nowRecs), all: sumRecs(nowRecs), days: bucketDays(records, starts), first: first && !nowRecs.length };
}

let timer = 0;
export function loadUsageSoon() { clearTimeout(timer); timer = setTimeout(loadUsage, 400) as unknown as number; }
