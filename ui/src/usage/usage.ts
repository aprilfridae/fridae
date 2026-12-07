/* Tokens used: POST /api/usage across this computer and online paired computers, merged & deduplicated into one unified
   activity view sliced by 7d/14d/30d window and Tokens/Turns metric. */
import { api } from "../api";
import { cell, store, type Learned, type Machine, type Project, type Sum, type UsageDay } from "../store";
import { host } from "../host";
import { aiName } from "../ai";
import { at, bare } from "../remote/route";
import { fmtTokens } from "../util";

/* the AI whose page Usage shows ("all": every AI together) */
export const usagePick = cell("all");
export type WindowDays = 7 | 14 | 30;
export type UsageMetric = "new" | "total" | "turns" | "cost";

const readPref = <T extends string>(k: string, ok: readonly T[], def: T): T => {
  try {
    const v = localStorage.getItem(k) as T | null;
    return v && ok.includes(v) ? v : def;
  } catch {
    return def;
  }
};
const keepPref = (k: string, v: string | number) => {
  try {
    localStorage.setItem(k, String(v));
  } catch {}
};

export const usageWindow = cell<WindowDays>(Number(readPref("usage_days", ["7", "14", "30"], "14")) as WindowDays);
/* Normalize legacy "total"/"cost" prefs so the unified Tokens | Turns switcher always starts on an active option */
export const usageMetric = cell<UsageMetric>(readPref("usage_metric", ["new", "turns"], "new"));
export function setUsageWindow(d: WindowDays) {
  usageWindow.set(d);
  keepPref("usage_days", d);
}
export function setUsageMetric(m: UsageMetric) {
  const norm: UsageMetric = m === "turns" ? "turns" : "new";
  usageMetric.set(norm);
  keepPref("usage_metric", norm);
}

export const MAX_DAYS = 30;
export const DAYS = 14;
const ORDER = ["claude", "gemini", "chatgpt", "cursor", "opencode"];
export const usageId = (ai: string) => (ai === "codex" ? "chatgpt" : ai);

export function usageAis(ais: string[], limited: string[], ran: string[]) {
  const all = [...new Set([...ais, ...limited, ...ran].map(usageId))];
  const atIdx = (id: string) => {
    const i = ORDER.indexOf(id);
    return i < 0 ? 99 : i;
  };
  return all.sort((a, b) => atIdx(a) - atIdx(b) || a.localeCompare(b));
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
    case "new":
      return newTokens(s);
    case "total":
      return s.total;
    case "turns":
      return s.turns;
    case "cost":
      return s.cost;
  }
};
export const formatMetric = (v: number, metric: UsageMetric): string => {
  if (metric === "cost") return v > 0 ? "$" + (v >= 100 ? v.toFixed(0) : v.toFixed(2)) : "$0";
  if (metric === "turns") return String(Math.round(v));
  return fmtTokens(Math.round(v));
};

const turnsText = (n: number) => n + (n === 1 ? " turn" : " turns");
const shown = (s: Sum) => (s.quiet === s.turns ? "–" : fmtTokens(newTokens(s)));
const said = (id: string, s: Sum) =>
  [
    s.turns > s.quiet
      ? turnsText(s.turns - s.quiet) +
        " · " +
        fmtTokens(s.input) +
        " in, " +
        fmtTokens(s.output) +
        " out" +
        (s.cached ? ", " + fmtTokens(s.cached) + " read from cache" : "") +
        (s.cost ? " · about $" + s.cost.toFixed(2) + " at API prices" : "")
      : "",
    s.quiet ? turnsText(s.quiet) + " not reported by " + aiName(id) + " over this connection" : "",
  ]
    .filter(Boolean)
    .join(" · ");

function dayStarts(n: number): number[] {
  const day = new Date();
  day.setHours(0, 0, 0, 0);
  return Array.from({ length: n }, (_, i) => {
    const d = new Date(day);
    d.setDate(d.getDate() - (n - 1 - i));
    return d.getTime() / 1000;
  });
}

const bareChat = (chat: any) => {
  const s = String(chat || "");
  const i = s.lastIndexOf("~");
  return i >= 0 ? s.slice(i + 1) : bare(s);
};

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
  const days: UsageDay[] = starts.map((atSec) => ({ at: atSec, by: {} }));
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

    if (x.chat) chats.add(bareChat(x.chat));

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

function buildUsage(r: any, aisList: string[], anyBusy: boolean) {
  const day = new Date();
  day.setHours(0, 0, 0, 0);
  const today = day.getTime() / 1000;
  const starts = dayStarts(MAX_DAYS);
  const recs = ((r && r.records) || []).filter((x: any) => x.t >= starts[0]);
  const now = recs.filter((x: any) => x.t >= today);
  const all = sumRecs(now);
  const first = !now.length && anyBusy;
  const ran = [...new Set(aisList.concat(now.map((x: any) => x.ai).filter(Boolean)))];
  const rows = ran.map((id) => [id, sumRecs(now.filter((x: any) => x.ai === id))] as [string, Sum]).filter(([, s]) => s.turns);
  const todayBy: Record<string, Sum> = {};
  for (const id of new Set(now.map((x: any) => usageId(String(x.ai || ""))))) {
    todayBy[id as string] = sumRecs(now.filter((x: any) => usageId(String(x.ai || "")) === id));
  }
  const days: UsageDay[] = starts.map((atSec) => ({ at: atSec, by: {} }));
  for (const x of recs) {
    let i = MAX_DAYS - 1;
    while (i > 0 && x.t < starts[i]) i--;
    const id = usageId(String(x.ai || ""));
    if (id) {
      if (!days[i].by[id]) days[i].by[id] = emptySum();
      addRec(days[i].by[id], x);
    }
  }
  const learned: Learned[] = Array.isArray(r && r.learning && r.learning.learned && r.learning.learned.events)
    ? r.learning.learned.events
    : [];
  return {
    all,
    first,
    rows: rows.map(([id, s]) => [id, s, shown(s), said(id, s)] as [string, Sum, string, string]),
    today: todayBy,
    days,
    records: recs,
    learned,
  };
}

/* Cached remote machine snapshots so opening Usage shows all computers together without a device picker. */
export type RemoteSnapshot = { status: any; usage: ReturnType<typeof buildUsage>; at: number };
export const remoteUsageCache = cell<Record<string, RemoteSnapshot>>({});

export async function loadUsage() {
  const starts = dayStarts(MAX_DAYS);
  let r;
  try {
    r = await api("/api/usage", { since: starts[0] });
  } catch {
    return;
  }
  store.set({ usage: buildUsage(r, store.get().ais.map((a) => a[0]), !!host.anyBusy()) });
}

export async function loadUsageFor(machinePrefix: string): Promise<{ status: any; usage: ReturnType<typeof buildUsage> } | null> {
  const starts = dayStarts(MAX_DAYS);
  try {
    const [st, ur] = await Promise.all([api(machinePrefix + "/api/status"), api(machinePrefix + "/api/usage", { since: starts[0] })]);
    const offered: string[] = Array.isArray(st?.ai?.offered) ? st.ai.offered : [];
    return { status: st || {}, usage: buildUsage(ur, offered, false) };
  } catch {
    return null;
  }
}

export async function loadAllRemoteUsage(machines: Machine[]) {
  const online = machines.filter((m) => m.online);
  if (!online.length) return;
  const results = await Promise.all(
    online.map(async (m) => {
      const res = await loadUsageFor(at(m.id, ""));
      return res ? ([m.id, { ...res, at: Date.now() }] as const) : null;
    }),
  );
  const next = { ...remoteUsageCache.get() };
  let changed = false;
  for (const hit of results) {
    if (!hit) continue;
    next[hit[0]] = hit[1];
    changed = true;
  }
  if (changed) remoteUsageCache.set(next);
}

/* Merge and deduplicate turn usage records across local and paired computers into one unified dataset. */
export function mergeUsageRecords(sources: { machineId: string; usage: any }[]) {
  const starts = dayStarts(MAX_DAYS);
  const since = starts[0];
  const day = new Date();
  day.setHours(0, 0, 0, 0);
  const todayStart = day.getTime() / 1000;

  const seen = new Set<string>();
  const records: any[] = [];
  let first = false;

  for (const s of sources) {
    if (!s.usage) continue;
    if (s.usage.first) first = true;
    const recs = Array.isArray(s.usage.records) ? s.usage.records : [];
    for (const x of recs) {
      if (!x || Number(x.t) < since) continue;
      const ai = usageId(String(x.ai || ""));
      if (!ai) continue;
      const chatKey = x.chat ? bareChat(x.chat) : "";
      const sig = chatKey
        ? `${ai}|${chatKey}|${Math.round(Number(x.t) * 10)}|${x.input || 0}|${x.output || 0}|${x.total || 0}`
        : `${s.machineId}|${ai}|${x.t}|${x.input || 0}|${x.output || 0}|${x.total || 0}|${records.length}`;
      if (seen.has(sig)) continue;
      seen.add(sig);
      records.push(x);
    }
  }

  records.sort((a, b) => (Number(a.t) || 0) - (Number(b.t) || 0));
  const nowRecs = records.filter((x) => Number(x.t) >= todayStart);
  const all = sumRecs(nowRecs);
  const today: Record<string, Sum> = {};
  for (const x of nowRecs) {
    const id = usageId(String(x.ai || ""));
    if (!today[id]) today[id] = emptySum();
    addRec(today[id], x);
  }
  const days: UsageDay[] = starts.map((atSec) => ({ at: atSec, by: {} }));
  for (const x of records) {
    let i = MAX_DAYS - 1;
    while (i > 0 && x.t < starts[i]) i--;
    const id = usageId(String(x.ai || ""));
    if (id) {
      if (!days[i].by[id]) days[i].by[id] = emptySum();
      addRec(days[i].by[id], x);
    }
  }
  return { records, today, all, days, first: first && !nowRecs.length };
}

/* after a turn: soon, once, however many asked */
let timer = 0;
export function loadUsageSoon() {
  clearTimeout(timer);
  timer = setTimeout(loadUsage, 400) as unknown as number;
}

export type LearningSum = { notes: number; rules: number; skills: number; profile: number; total: number; reviews: number; tokens: number; byAi: [string, number][] };
export function learningIn(records: any[], learned: Learned[], windowDays: WindowDays, filterAi: string): LearningSum {
  const since = dayStarts(windowDays)[0];
  const out: LearningSum = { notes: 0, rules: 0, skills: 0, profile: 0, total: 0, reviews: 0, tokens: 0, byAi: [] };
  for (const e of learned) {
    if (!e || e.at < since) continue;
    if (e.kind === "note") out.notes++;
    else if (e.kind === "rule") out.rules++;
    else if (e.kind === "skill") out.skills++;
    else if (e.kind === "profile") out.profile++;
    else continue;
    out.total++;
  }
  const by: Record<string, number> = {};
  for (const x of records) {
    if (!x || x.tag !== "reviewer" || x.t < since) continue;
    const id = usageId(String(x.ai || ""));
    if (filterAi !== "all" && id !== filterAi) continue;
    out.reviews++;
    out.tokens += x.total || 0;
    by[id] = (by[id] || 0) + 1;
  }
  out.byAi = Object.entries(by).sort((a, b) => b[1] - a[1]);
  return out;
}
