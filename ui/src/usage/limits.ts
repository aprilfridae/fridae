/* Plan limits merged across local and paired computers (pace math after T3 Code, MIT; THIRD_PARTY.md). */
import { ago } from "../util";
import { caps } from "../ai";
import { AI_ORDER, usageId } from "./usage";

export type Win = { id: string; label: string; used: number; resets: number; length: number };
export type Account = { ai: string; account: string; label: string; checked: number; error: string; windows: Win[] };
export type LimitSource = { machineId: string; machineName: string; status: any };
export type MergedAccount = Account & { key: string; aiId: string; who: string; sources: string[]; tightest: Win | null; remaining: number | null; pending?: boolean };

const LIMIT_AIS = new Set(["claude", "gemini", "chatgpt"]);
const clamp01 = (n: number) => Math.max(0, Math.min(1, n));

function limitName(key: any) {
  if (key === "five_hour") return "Session";
  if (key === "seven_day") return "Weekly";
  const m = String(key).match(/^seven_day_(.+)$/);
  const words = (m ? m[1] : String(key)).split("_").map((w) => w.charAt(0).toUpperCase() + w.slice(1)).join(" ");
  return m ? "Weekly · " + words : words;
}

function limitAccounts(status: any): Account[] {
  const L = status?.limits || {};
  const one = (w: any, id = ""): Win => ({ id: String(w.id || id || ""), label: String(w.label || limitName(w.id || id || "")), used: clamp01(Number(w.used) || 0), resets: Number(w.resets) || 0, length: Number(w.length) || 0 });
  if (Array.isArray(L.accounts)) {
    return L.accounts.filter((a: any) => a && typeof a === "object").map((a: any) => ({
      ai: String(a.ai || ""), account: String(a.account || ""), label: String(a.label || a.ai || "Account"),
      checked: Number(a.checked) || 0, error: a.error ? String(a.error) : "",
      windows: (Array.isArray(a.windows) ? a.windows : []).filter((w: any) => w && typeof w === "object").map((w: any) => one(w)),
    }));
  }
  const old = L.claude && typeof L.claude === "object" ? L.claude : L;
  const keys = Object.keys(old).filter((k) => old[k] && typeof old[k] === "object" && typeof old[k].used === "number");
  if (!keys.length) return [];
  const ord = (k: string) => (k === "five_hour" ? 0 : k === "seven_day" ? 1 : 2);
  keys.sort((a, b) => ord(a) - ord(b) || a.localeCompare(b));
  return [{
    ai: "claude", account: "", label: "Claude", error: "",
    checked: Math.max(0, ...keys.map((k) => Number(old[k].seen) || 0)),
    windows: keys.map((k) => one({ id: k, used: old[k].used, resets: old[k].resets, length: k === "five_hour" ? 18000 : /^seven_day/.test(k) ? 604800 : 0 })),
  }];
}

export const remainingPercent = (w: Win) => Math.round(100 - clamp01(w.used) * 100);
export function isSecondaryQuotaWindow(aiId: string, w: Win): boolean {
  if (aiId === "gemini") {
    return /(?:^|_)(?:claude|gpt)(?:$|_)/i.test(w.id) || /\b(?:claude|gpt)\b/i.test(w.label);
  }
  return false;
}
export function headlineWindows(aiId: string, windows: Win[]): Win[] {
  return aiId === "gemini" ? windows.filter((w) => !isSecondaryQuotaWindow(aiId, w)) : windows;
}
export const primaryWindows = headlineWindows;
function orderWindows(aiId: string, windows: Win[]): Win[] {
  if (!windows.some((w) => isSecondaryQuotaWindow(aiId, w))) return windows;
  return [
    ...windows.filter((w) => !isSecondaryQuotaWindow(aiId, w)),
    ...windows.filter((w) => isSecondaryQuotaWindow(aiId, w)),
  ];
}
function tightestWindow(windows: Win[]): Win | null {
  if (!windows.length) return null;
  return windows.reduce((best, w) => {
    const bu = clamp01(best.used), wu = clamp01(w.used);
    if (wu !== bu) return wu > bu ? w : best;
    return (w.length || Infinity) < (best.length || Infinity) ? w : best;
  });
}

function accountWho(label: string, fallback = ""): { real: string; display: string } {
  const idx = label.indexOf(" · "), tail = (idx >= 0 ? label.slice(idx + 3) : "").trim();
  if (tail && !/^Account\s+\d+$/i.test(tail)) return { real: tail, display: tail };
  return { real: "", display: tail || (fallback && fallback !== "own" ? fallback : "Your account") };
}

function signInInfo(status: any, ai: string, account: string): { who: string; accountKey: string } {
  const si = status?.ai?.sign_in || {}, own = !account || account === "own";
  const keys = (own ? [ai, usageId(ai), ai === "chatgpt" ? "codex" : ""] : [`${ai}:${account}`, `${usageId(ai)}:${account}`, account]).filter(Boolean);
  let who = "", accountKey = "";
  for (const k of keys) {
    const w = typeof si[k]?.who === "string" ? si[k].who.trim() : "";
    if (!who && w && w.toLowerCase() !== "signed in") who = w;
    const ak = typeof si[k]?.account_key === "string" ? si[k].account_key.trim() : "";
    if (!accountKey && ak) accountKey = ak;
  }
  return { who, accountKey };
}

const resetKeys = (ws: Win[]) => new Set(ws.filter((w) => w.resets > 0).map((w) => `${w.id}@${Math.round(w.resets)}`));
const sharesReset = (a: Win[], b: Win[]) => { const ka = resetKeys(a); return ka.size > 0 && [...resetKeys(b)].some((k) => ka.has(k)); };
const betterAccount = (c: Account, r: Account) =>
  (c.windows.length > 0) !== (r.windows.length > 0) ? c.windows.length > 0 : c.checked !== r.checked ? c.checked > r.checked : c.windows.length > r.windows.length;

export function mergeLimitAccounts(sources: LimitSource[]): MergedAccount[] {
  type Entry = { acc: Account; aiId: string; realWho: string; displayWho: string; accountKey: string; sources: Set<string>; slotKeys: Set<string>; seq: number; pending: boolean };
  const list: Entry[] = [];
  let seq = 0;

  const pushOne = (src: LimitSource, acc: Account, pending: boolean, extraKey = "") => {
    const aiId = usageId(acc.ai), parsed = accountWho(acc.label, acc.account);
    const siInfo = signInInfo(src.status, acc.ai, acc.account);
    const realWho = (parsed.real || siInfo.who).trim(), displayWho = realWho || parsed.display;
    const accountKey = (extraKey || siInfo.accountKey).trim();
    const normEmail = realWho.toLowerCase(), slotKey = `${src.machineId}|${aiId}|${acc.account || "own"}`;
    const keyClash = (e: Entry) => !!(accountKey && e.accountKey && e.accountKey !== accountKey);
    let hit = accountKey ? list.find((e) => e.aiId === aiId && e.accountKey === accountKey) : undefined;
    if (!hit && normEmail) hit = list.find((e) => e.aiId === aiId && !keyClash(e) && e.realWho.toLowerCase() === normEmail);
    if (!hit && acc.windows.length > 0) hit = list.find((e) => e.aiId === aiId && !keyClash(e) && !(normEmail && e.realWho && e.realWho.toLowerCase() !== normEmail) && sharesReset(e.acc.windows, acc.windows));
    if (!hit && pending) hit = list.find((e) => e.slotKeys.has(slotKey));
    if (hit) {
      hit.sources.add(src.machineName); hit.slotKeys.add(slotKey);
      if (!hit.realWho && realWho) { hit.realWho = realWho; hit.displayWho = displayWho; }
      if (!hit.accountKey && accountKey) hit.accountKey = accountKey;
      if (!pending && (hit.pending || betterAccount(acc, hit.acc))) {
        hit.acc = acc; hit.pending = false;
        if (parsed.display !== "Your account" && !hit.realWho) hit.displayWho = parsed.display;
      }
      return;
    }
    list.push({ acc, aiId, realWho, displayWho, accountKey, sources: new Set([src.machineName]), slotKeys: new Set([slotKey]), seq: seq++, pending });
  };

  for (const src of sources) {
    if (!src.status) continue;
    for (const acc of limitAccounts(src.status)) pushOne(src, acc, false);
    const si = src.status?.ai?.sign_in || {}, inst = src.status?.ai?.installed;
    for (const [id, info] of Object.entries<any>(si)) {
      if (!info || info.state !== "in") continue;
      const sep = id.indexOf(":"), baseAi = sep >= 0 ? id.slice(0, sep) : id, aiId = usageId(baseAi);
      if (!LIMIT_AIS.has(aiId) || caps(aiId).limits === false || (inst && !inst[baseAi] && !inst[aiId])) continue;
      const accField = sep >= 0 ? id.slice(sep + 1) : "own", slotKey = `${src.machineId}|${aiId}|${accField || "own"}`;
      const who = typeof info.who === "string" ? info.who.trim() : "", normEmail = who && who.toLowerCase() !== "signed in" ? who.toLowerCase() : "";
      const ak = typeof info.account_key === "string" ? info.account_key.trim() : "";
      if (list.some((e) => e.slotKeys.has(slotKey) || (ak && e.aiId === aiId && e.accountKey === ak) || (!ak && !e.accountKey && normEmail && e.aiId === aiId && e.realWho.toLowerCase() === normEmail))) continue;
      pushOne(src, { ai: baseAi, account: accField, label: normEmail ? `${aiId} · ${who}` : id, checked: Number(info.checked) || 0, error: "", windows: [] }, true, ak);
    }
  }

  const aiRank = (id: string) => { const i = AI_ORDER.indexOf(id); return i < 0 ? 99 : i; };
  const healthRank = (e: Entry) => (e.acc.windows.length > 0 ? 0 : e.pending ? 1 : 2);
  list.sort((a, b) => aiRank(a.aiId) - aiRank(b.aiId) || healthRank(a) - healthRank(b) || a.seq - b.seq);

  return list.map((e, idx) => {
    const ordered = orderWindows(e.aiId, e.acc.windows);
    const tightest = tightestWindow(primaryWindows(e.aiId, ordered));
    const key = e.accountKey ? `${e.aiId}:id:${e.accountKey}` : e.realWho ? `${e.aiId}:${e.realWho.toLowerCase()}` : ordered.length ? `${e.aiId}:w:${[...resetKeys(ordered)].sort().join(",")}` : `${e.aiId}:slot:${idx}:${[...e.slotKeys][0]}`;
    return { ...e.acc, windows: ordered, key, aiId: e.aiId, who: e.displayWho, sources: [...e.sources], tightest, remaining: tightest ? remainingPercent(tightest) : null, pending: e.pending };
  });
}

export function overallLeft(accounts: Account[], id: string, idOf: (ai: string) => string = (ai) => ai): number | null {
  const each = accounts
    .filter((a) => idOf(a.ai) === id)
    .map((a) => headlineWindows(id, a.windows))
    .filter((ws) => ws.length > 0)
    .map((ws) => Math.min(...ws.map(remainingPercent)));
  return each.length ? Math.round(each.reduce((x, y) => x + y, 0) / each.length) : null;
}
const elapsedShare = (w: Win, now: number) => (!w.resets || !(w.length > 0) ? null : clamp01((w.length - (w.resets - now)) / w.length));
export const paceRemainingPercent = (w: Win, now: number) => { const e = elapsedShare(w, now); return e === null ? null : Math.round((1 - e) * 100); };
export function paceOf(w: Win, now: number) {
  const e = elapsedShare(w, now); if (e === null) return null;
  const gap = (w.used - e) * 100;
  return gap > 5 ? "ahead" : gap < -5 ? "under" : "on";
}
export function formatDuration(secs: any) {
  const left = Math.max(0, secs), d = Math.floor(left / 86400), h = Math.floor((left % 86400) / 3600), m = Math.floor((left % 3600) / 60);
  return d > 0 ? `${d}d ${h}h` : h > 0 ? `${h}h ${m}m` : `${m}m`;
}
export const formatResetsIn = (w: Win, now: number) => !w.resets ? "" : w.resets <= now ? "resets now" : w.resets - now < 60 ? "resets in a moment" : "resets in " + formatDuration(w.resets - now);
export function formatResetsAt(w: Win, now: number) {
  if (!w.resets) return "";
  const d = new Date(w.resets * 1000), t = new Date(now * 1000), time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  const days = Math.round((new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() - new Date(t.getFullYear(), t.getMonth(), t.getDate()).getTime()) / 86400000);
  return days <= 0 ? time : days === 1 ? "tomorrow at " + time : `${d.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" })} ${time}`;
}
export const PACE: Record<string, [string, string]> = {
  ahead: ["Ahead of pace: using it up faster than the time goes by", "M1.5 10.5l4-4 2.5 2.5 5-5|M9.5 4H13v3.5"],
  on: ["On pace with the time left", "M2.5 11a5.5 5.5 0 1 1 11 0|M8 11l2.5-3.5"],
  under: ["Under pace: room left for the rest of the time", "M1.5 4.5l4 4 2.5-2.5 5 5|M9.5 11H13V7.5"],
};
export const checkedLine = (a: Account) => (a.checked ? "Checked " + ago(a.checked) : "");
