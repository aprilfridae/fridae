/* Tokens used: POST /api/usage for up to 30 days, summed for today and sliced interactively by 7d/14d/30d window,
   metric, AI, and project in Usage. */
import { api } from "../api";
import { cell, store, type Learned, type Project, type Sum, type UsageDay } from "../store";
import { host } from "../host";
import { aiName } from "../ai";
import { fmtTokens } from "../util";

/* the AI whose page Usage shows ("all": every AI together) */
export const usagePick = cell("all");
export type WindowDays = 7 | 14 | 30;
export type UsageMetric = "new" | "total" | "turns" | "cost";

const readPref = <T extends string>(k: string, ok: readonly T[], def: T): T => {
  try { const v = localStorage.getItem(k) as T | null; return v && ok.includes(v) ? v : def; } catch { return def; }
};
const keepPref = (k: string, v: string | number) => { try { localStorage.setItem(k, String(v)); } catch {} };

export const usageWindow = cell<WindowDays>(Number(readPref("usage_days", ["7", "14", "30"], "14")) as WindowDays);
export const usageMetric = cell<UsageMetric>(readPref("usage_metric", ["new", "total", "turns", "cost"], "new"));
export function setUsageWindow(d: WindowDays) { usageWindow.set(d); keepPref("usage_days", d); }
export function setUsageMetric(m: UsageMetric) { usageMetric.set(m); keepPref("usage_metric", m); }

export const MAX_DAYS = 30;
export const DAYS = 14;
/* the order the AIs are listed in */
const ORDER = ["claude", "gemini", "chatgpt", "cursor", "opencode"];
export const usageId = (ai: string) => (ai === "codex" ? "chatgpt" : ai);
/* every AI Usage can say something about: the ones this computer offers, those with plan limits, those that ran */
export function usageAis(ais: string[], limited: string[], ran: string[]) {
  const all = [...new Set([...ais, ...limited, ...ran].map(usageId))];
  const at = (id: string) => { const i = ORDER.indexOf(id); return i < 0 ? 99 : i; };
  return all.sort((a, b) => at(a) - at(b) || a.localeCompare(b));
}

export const emptySum = (): Sum => ({ total: 0, input: 0, output: 0, cached: 0, cacheWrite: 0, cost: 0, turns: 0, quiet: 0 });
const addRec = (a: Sum, x: any) => {
  a.total += x.total || 0;
  a.input += x.input || 0;
  a.output += x.output || 0;
  a.cached += x.cache_read || 0;
  a.cacheWrite += x.cache_write || 0;
  a.cost += x.cost || 0;
  a.turns += 1;
  if (x.unreported) a.quiet += 1;
};
export const sumRecs = (list: any[]): Sum => {
  const a = emptySum();
  for (const x of list) addRec(a, x);
  return a;
};
export const newTokens = (s: Sum) => Math.max(0, s.total - s.cached);
export const metricValue = (s: Sum | undefined, metric: UsageMetric): number => {
  if (!s) return 0;
  switch (metric) {
    case "new": return newTokens(s);
    case "total": return s.total;
    case "turns": return s.turns;
    case "cost": return s.cost;
  }
};
export const formatMetric = (v: number, metric: UsageMetric): string => {
  if (metric === "cost") return v > 0 ? "$" + (v >= 100 ? v.toFixed(0) : v.toFixed(2)) : "$0";
  if (metric === "turns") return String(Math.round(v));
  return fmtTokens(Math.round(v));
};

const turnsText = (n: number) => n + (n === 1 ? " turn" : " turns");
const shown = (s: Sum) => (s.quiet === s.turns ? "–" : fmtTokens(newTokens(s)));
const said = (id: string, s: Sum) => [
  s.turns > s.quiet ? turnsText(s.turns - s.quiet) + " · " + fmtTokens(s.input) + " in, " + fmtTokens(s.output) + " out" + (s.cached ? ", " + fmtTokens(s.cached) + " read from cache" : "") + (s.cost ? " · about $" + s.cost.toFixed(2) + " at API prices" : "") : "",
  s.quiet ? turnsText(s.quiet) + " not reported by " + aiName(id) + " over this connection" : "",
].filter(Boolean).join(" · ");

function dayStarts(n: number): number[] {
  const day = new Date(); day.setHours(0, 0, 0, 0);
  return Array.from({ length: n }, (_, i) => {
    const d = new Date(day); d.setDate(d.getDate() - (n - 1 - i)); return d.getTime() / 1000;
  });
}

function projectName(path: string, known: Project[]): string {
  if (!path) return "Unassigned";
  const hit = known.find((p) => p.path === path);
  if (hit && hit.name) return hit.name;
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts.pop() || path;
}

export type WindowSummary = {
  days: UsageDay[];
  all: Sum;
  byAi: [string, Sum][];
  projects: { path: string; name: string; sum: Sum }[];
  chats: number;
  activeDays: number;
  cacheHitRate: number | null;
};

export function summarizeWindow(records: any[], windowDays: WindowDays, knownProjects: Project[], filterAi: string): WindowSummary {
  const starts = dayStarts(windowDays);
  const since = starts[0];
  const days: UsageDay[] = starts.map((at) => ({ at, by: {} }));
  const all = emptySum();
  const byAiMap: Record<string, Sum> = {};
  const projMap: Record<string, Sum> = {};
  const chats = new Set<string>();

  for (const x of records) {
    if (!x || x.t < since) continue;
    const id = usageId(String(x.ai || ""));
    if (!id) continue;
    if (filterAi !== "all" && id !== filterAi) continue;

    addRec(all, x);
    if (!byAiMap[id]) byAiMap[id] = emptySum();
    addRec(byAiMap[id], x);

    const pKey = String(x.project || "");
    if (!projMap[pKey]) projMap[pKey] = emptySum();
    addRec(projMap[pKey], x);

    if (x.chat) chats.add(String(x.chat));

    let i = windowDays - 1;
    while (i > 0 && x.t < starts[i]) i--;
    if (!days[i].by[id]) days[i].by[id] = emptySum();
    addRec(days[i].by[id], x);
  }

  const activeDays = days.filter((d) => Object.values(d.by).some((s) => s.turns > 0)).length;
  const byAi = Object.entries(byAiMap).sort((a, b) => newTokens(b[1]) - newTokens(a[1]) || b[1].turns - a[1].turns);
  const projects = Object.entries(projMap)
    .map(([path, s]) => ({ path, name: projectName(path, knownProjects), sum: s }))
    .sort((a, b) => newTokens(b.sum) - newTokens(a.sum) || b.sum.turns - a.sum.turns)
    .slice(0, 6);
  const promptTotal = all.input + all.cached + all.cacheWrite;
  const cacheHitRate = promptTotal > 0 ? all.cached / promptTotal : null;

  return { days, all, byAi, projects, chats: chats.size, activeDays, cacheHitRate };
}

export async function loadUsage() {
  const day = new Date(); day.setHours(0, 0, 0, 0);
  const today = day.getTime() / 1000;
  const starts = dayStarts(MAX_DAYS);
  let r; try { r = await api("/api/usage", { since: starts[0] }); } catch (e) { return; }
  const recs = ((r && r.records) || []).filter((x: any) => x.t >= starts[0]);
  const now = recs.filter((x: any) => x.t >= today), all = sumRecs(now);
  /* nothing counted yet while the day's first turn runs: "…", not a "0" that looks like nothing is happening */
  const first = !now.length && !!host.anyBusy();
  /* every AI that ran today, the ones offered here first (an expert may run on one that is not) */
  const ran = [...new Set(store.get().ais.map((a) => a[0]).concat(now.map((x: any) => x.ai).filter(Boolean)))];
  const rows = ran.map((id) => [id, sumRecs(now.filter((x: any) => x.ai === id))] as [string, Sum]).filter(([, s]) => s.turns);
  const todayBy: Record<string, Sum> = {};
  for (const id of new Set(now.map((x: any) => usageId(String(x.ai || ""))))) todayBy[id as string] = sumRecs(now.filter((x: any) => usageId(String(x.ai || "")) === id));
  const days: UsageDay[] = starts.map((at) => ({ at, by: {} }));
  for (const x of recs) {
    let i = MAX_DAYS - 1; while (i > 0 && x.t < starts[i]) i--;
    const id = usageId(String(x.ai || ""));
    if (id) {
      if (!days[i].by[id]) days[i].by[id] = emptySum();
      addRec(days[i].by[id], x);
    }
  }
  const learned: Learned[] = Array.isArray(r && r.learning && r.learning.learned && r.learning.learned.events) ? r.learning.learned.events : [];
  store.set({ usage: { all, first, rows: rows.map(([id, s]) => [id, s, shown(s), said(id, s)]), today: todayBy, days, records: recs, learned } });
}
/* after a turn: soon, once, however many asked */
let timer = 0;
export function loadUsageSoon() { clearTimeout(timer); timer = setTimeout(loadUsage, 400) as unknown as number; }

/* Usage's Learning tile for the window shown: what Fridae learned in those days (notes, rules, skills, About you), and
   the learning reviewer's turns (the usage lines tagged "reviewer"), for one AI or every AI */
export type LearningSum = { notes: number; rules: number; skills: number; profile: number; total: number; reviews: number; tokens: number; byAi: [string, number][] };
export function learningIn(records: any[], learned: Learned[], windowDays: WindowDays, filterAi: string): LearningSum {
  const since = dayStarts(windowDays)[0];
  const out: LearningSum = { notes: 0, rules: 0, skills: 0, profile: 0, total: 0, reviews: 0, tokens: 0, byAi: [] };
  for (const e of learned) {
    if (!e || e.at < since) continue;
    if (e.kind === "note") out.notes++; else if (e.kind === "rule") out.rules++; else if (e.kind === "skill") out.skills++; else if (e.kind === "profile") out.profile++; else continue;
    out.total++;
  }
  const by: Record<string, number> = {};
  for (const x of records) {
    if (!x || x.tag !== "reviewer" || x.t < since) continue;
    const id = usageId(String(x.ai || ""));
    if (filterAi !== "all" && id !== filterAi) continue;
    out.reviews++; out.tokens += x.total || 0; by[id] = (by[id] || 0) + 1;
  }
  out.byAi = Object.entries(by).sort((a, b) => b[1] - a[1]);
  return out;
}
