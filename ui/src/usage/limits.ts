/* Plan limits, worked out from local and paired computers' statuses: merged across devices so each underlying AI
   account appears once, regardless of which machine is active.
   How much is left, the even-pace line and the pace mark follow T3 Code's usage limits (MIT; see THIRD_PARTY.md). */
import { ago } from "../util";
import { caps } from "../ai";
import type { Ai } from "../store";

export type Win = { id: string; label: string; used: number; resets: number; length: number };
export type Account = { ai: string; account: string; label: string; checked: number; error: string; windows: Win[] };
export type LimitSource = { machineId: string; machineName: string; status: any };
export type MergedAccount = Account & {
  key: string;
  aiId: string;
  who: string;
  sources: string[];
  tightest: Win | null;
  remaining: number | null;
  pending?: boolean;
};

const AI_ORDER = ["claude", "gemini", "chatgpt", "cursor", "opencode"];
const LIMIT_AIS = new Set(["claude", "gemini", "chatgpt"]);
const normAi = (ai: string) => (ai === "codex" ? "chatgpt" : ai);

export function limitName(key: any) {
  if (key === "five_hour") return "Session";
  if (key === "seven_day") return "Weekly";
  const m = String(key).match(/^seven_day_(.+)$/);
  const words = (m ? m[1] : String(key)).split("_").map((w) => w.charAt(0).toUpperCase() + w.slice(1)).join(" ");
  return m ? "Weekly · " + words : words;
}

export function limitAccounts(status: any): Account[] {
  const L = (status && status.limits) || {};
  const one = (w: any, id = "") => ({
    id: String(w.id || id || ""),
    label: String(w.label || limitName(w.id || id || "")),
    used: Math.max(0, Math.min(1, Number(w.used) || 0)),
    resets: Number(w.resets) || 0,
    length: Number(w.length) || 0,
  });
  if (Array.isArray(L.accounts)) {
    return L.accounts
      .filter((a: any) => a && typeof a === "object")
      .map((a: any) => ({
        ai: String(a.ai || ""),
        account: String(a.account || ""),
        label: String(a.label || a.ai || "Account"),
        checked: Number(a.checked) || 0,
        error: a.error ? String(a.error) : "",
        windows: (Array.isArray(a.windows) ? a.windows : []).filter((w: any) => w && typeof w === "object").map((w: any) => one(w)),
      }));
  }
  const old = L.claude && typeof L.claude === "object" ? L.claude : L;
  const keys = Object.keys(old).filter((k) => old[k] && typeof old[k] === "object" && typeof old[k].used === "number");
  if (!keys.length) return [];
  const order = (k: string) => (k === "five_hour" ? 0 : k === "seven_day" ? 1 : 2);
  keys.sort((a, b) => order(a) - order(b) || a.localeCompare(b));
  const length = (k: string) => (k === "five_hour" ? 18000 : /^seven_day/.test(k) ? 604800 : 0);
  return [{
    ai: "claude",
    account: "",
    label: "Claude",
    checked: Math.max(0, ...keys.map((k) => Number(old[k].seen) || 0)),
    error: "",
    windows: keys.map((k) => one({ id: k, used: old[k].used, resets: old[k].resets, length: length(k) })),
  }];
}

export const remainingPercent = (w: Win) => Math.round(100 - Math.max(0, Math.min(100, w.used * 100)));

/* The window closest to running out (most used); ties break toward shorter intervals (Session before Weekly). */
export function tightestWindow(windows: Win[]): Win | null {
  if (!windows.length) return null;
  return windows.reduce((best, w) => {
    const bu = Math.max(0, Math.min(1, best.used));
    const wu = Math.max(0, Math.min(1, w.used));
    if (wu !== bu) return wu > bu ? w : best;
    const bl = best.length || Number.MAX_SAFE_INTEGER;
    const wl = w.length || Number.MAX_SAFE_INTEGER;
    if (wl !== bl) return wl < bl ? w : best;
    return w;
  });
}

/* Extract display identity from an account label like "Claude · me@example.com" or "Gemini · Account 2". */
export function accountWho(label: string, fallbackAccount = ""): { real: string; display: string } {
  const idx = label.indexOf(" · ");
  const tail = (idx >= 0 ? label.slice(idx + 3) : "").trim();
  if (tail && !/^Account\s+\d+$/i.test(tail)) return { real: tail, display: tail };
  if (tail) return { real: "", display: tail };
  if (fallbackAccount && fallbackAccount !== "own") return { real: "", display: fallbackAccount };
  return { real: "", display: "Your account" };
}

function signInWho(status: any, ai: string, account: string): string {
  const si = status?.ai?.sign_in || {};
  const isOwn = !account || account === "own";
  const candidates = isOwn
    ? [ai, normAi(ai), ai === "chatgpt" ? "codex" : ""].filter(Boolean)
    : [`${ai}:${account}`, `${normAi(ai)}:${account}`, account].filter(Boolean);
  for (const k of candidates) {
    const w = si[k]?.who;
    if (typeof w === "string" && w.trim() && w.trim().toLowerCase() !== "signed in") return w.trim();
  }
  return "";
}

function windowResetKeys(windows: Win[]): Set<string> {
  const out = new Set<string>();
  for (const w of windows) {
    if (w.resets > 0) out.add(w.id + "@" + Math.round(w.resets));
  }
  return out;
}

function sharesWindowReset(a: Win[], b: Win[]): boolean {
  const ka = windowResetKeys(a);
  if (!ka.size) return false;
  for (const k of windowResetKeys(b)) {
    if (ka.has(k)) return true;
  }
  return false;
}

function betterAccount(cand: Account, cur: Account): boolean {
  const cHas = cand.windows.length > 0 ? 1 : 0;
  const rHas = cur.windows.length > 0 ? 1 : 0;
  if (cHas !== rHas) return cHas > rHas;
  if (cand.checked !== cur.checked) return cand.checked > cur.checked;
  return cand.windows.length > cur.windows.length;
}

/* Merge accounts across local + all paired online machines into one clean deduplicated list. */
export function mergeLimitAccounts(sources: LimitSource[]): MergedAccount[] {
  type Entry = {
    acc: Account;
    aiId: string;
    realWho: string;
    displayWho: string;
    sources: Set<string>;
    slotKeys: Set<string>;
    seq: number;
    pending: boolean;
  };
  const list: Entry[] = [];
  let seq = 0;

  const pushOne = (src: LimitSource, acc: Account, pending: boolean) => {
    const aiId = normAi(acc.ai);
    const parsed = accountWho(acc.label, acc.account);
    const realWho = (parsed.real || signInWho(src.status, acc.ai, acc.account)).trim();
    const displayWho = realWho || parsed.display;
    const normEmail = realWho.toLowerCase();
    const slotKey = `${src.machineId}|${aiId}|${acc.account || "own"}`;

    let hit: Entry | undefined;
    if (normEmail) {
      hit = list.find((e) => e.aiId === aiId && e.realWho.toLowerCase() === normEmail);
    }
    if (!hit && acc.windows.length > 0) {
      hit = list.find((e) => {
        if (e.aiId !== aiId) return false;
        /* Only merge by reset fingerprint when emails do not explicitly disagree */
        if (normEmail && e.realWho && e.realWho.toLowerCase() !== normEmail) return false;
        return sharesWindowReset(e.acc.windows, acc.windows);
      });
    }
    if (!hit && pending) {
      /* If a signed-in entry only has slot/machine match or lacks email, don't duplicate existing same-slot */
      hit = list.find((e) => e.slotKeys.has(slotKey));
    }

    if (hit) {
      hit.sources.add(src.machineName);
      hit.slotKeys.add(slotKey);
      if (!hit.realWho && realWho) {
        hit.realWho = realWho;
        hit.displayWho = displayWho;
      }
      if (!pending && (hit.pending || betterAccount(acc, hit.acc))) {
        hit.acc = acc;
        hit.pending = false;
        if (parsed.display !== "Your account" && !hit.realWho) hit.displayWho = parsed.display;
      }
      return;
    }

    list.push({
      acc,
      aiId,
      realWho,
      displayWho,
      sources: new Set([src.machineName]),
      slotKeys: new Set([slotKey]),
      seq: seq++,
      pending,
    });
  };

  for (const src of sources) {
    if (!src.status) continue;
    for (const acc of limitAccounts(src.status)) pushOne(src, acc, false);

    /* Surface signed-in limit-capable accounts that haven't reported a limit snapshot yet */
    const si = src.status?.ai?.sign_in || {};
    const inst = src.status?.ai?.installed;
    for (const [id, info] of Object.entries<any>(si)) {
      if (!info || info.state !== "in") continue;
      const sep = id.indexOf(":");
      const baseAi = sep >= 0 ? id.slice(0, sep) : id;
      const aiId = normAi(baseAi);
      if (!LIMIT_AIS.has(aiId) || caps(aiId).limits === false) continue;
      if (inst && !inst[baseAi] && !inst[aiId]) continue;
      const accField = sep >= 0 ? id.slice(sep + 1) : "own";
      const slotKey = `${src.machineId}|${aiId}|${accField || "own"}`;
      const who = typeof info.who === "string" ? info.who.trim() : "";
      const normEmail = who && who.toLowerCase() !== "signed in" ? who.toLowerCase() : "";
      const exists = list.some(
        (e) => e.slotKeys.has(slotKey) || (normEmail && e.aiId === aiId && e.realWho.toLowerCase() === normEmail),
      );
      if (!exists) {
        pushOne(
          src,
          {
            ai: baseAi,
            account: accField,
            label: normEmail ? `${aiId} · ${who}` : id,
            checked: Number(info.checked) || 0,
            error: "",
            windows: [],
          },
          true,
        );
      }
    }
  }

  const aiRank = (id: string) => {
    const i = AI_ORDER.indexOf(id);
    return i < 0 ? 99 : i;
  };
  const healthRank = (e: Entry) => (e.acc.windows.length > 0 ? 0 : e.pending ? 1 : 2);

  list.sort((a, b) => aiRank(a.aiId) - aiRank(b.aiId) || healthRank(a) - healthRank(b) || a.seq - b.seq);

  return list.map((e, idx) => {
    const tightest = tightestWindow(e.acc.windows);
    const remaining = tightest ? remainingPercent(tightest) : null;
    const key = e.realWho
      ? `${e.aiId}:${e.realWho.toLowerCase()}`
      : e.acc.windows.length
        ? `${e.aiId}:w:${[...windowResetKeys(e.acc.windows)].sort().join(",")}`
        : `${e.aiId}:slot:${idx}:${[...e.slotKeys][0]}`;
    return {
      ...e.acc,
      key,
      aiId: e.aiId,
      who: e.displayWho,
      sources: [...e.sources],
      tightest,
      remaining,
      pending: e.pending,
    };
  });
}

/* How much an AI has left over all its reporting accounts: tightest limit per account, averaged across accounts. */
export function overallLeft(accounts: Account[], id: string, idOf: (ai: string) => string = (ai) => ai): number | null {
  const each = accounts
    .filter((a) => idOf(a.ai) === id && a.windows.length)
    .map((a) => Math.min(...a.windows.map((w) => remainingPercent(w))));
  return each.length ? Math.round(each.reduce((x, y) => x + y, 0) / each.length) : null;
}

export function elapsedShare(w: Win, now: number) {
  if (!w.resets || !(w.length > 0)) return null;
  return Math.max(0, Math.min(1, (w.length - (w.resets - now)) / w.length));
}

export function paceRemainingPercent(w: Win, now: number) {
  const e = elapsedShare(w, now);
  return e === null ? null : Math.round((1 - e) * 100);
}

export function paceOf(w: Win, now: number) {
  const e = elapsedShare(w, now);
  if (e === null) return null;
  const gap = w.used * 100 - e * 100;
  return gap > 5 ? "ahead" : gap < -5 ? "under" : "on";
}

export function formatDuration(secs: any) {
  const left = Math.max(0, secs);
  const days = Math.floor(left / 86400);
  const hours = Math.floor((left % 86400) / 3600);
  const minutes = Math.floor((left % 3600) / 60);
  return days > 0 ? days + "d " + hours + "h" : hours > 0 ? hours + "h " + minutes + "m" : minutes + "m";
}

export function formatResetsIn(w: Win, now: number) {
  if (!w.resets) return "";
  if (w.resets <= now) return "resets now";
  if (w.resets - now < 60) return "resets in a moment";
  return "resets in " + formatDuration(w.resets - now);
}

export function formatResetsAt(w: Win, now: number) {
  if (!w.resets) return "";
  const d = new Date(w.resets * 1000);
  const t = new Date(now * 1000);
  const time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  const days = Math.round(
    (new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime() - new Date(t.getFullYear(), t.getMonth(), t.getDate()).getTime()) /
      86400000,
  );
  return days <= 0 ? time : days === 1 ? "tomorrow at " + time : d.toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" }) + " " + time;
}

export const PACE: Record<string, [string, string]> = {
  ahead: ["Ahead of pace: using it up faster than the time goes by", "M1.5 10.5l4-4 2.5 2.5 5-5|M9.5 4H13v3.5"],
  on: ["On pace with the time left", "M2.5 11a5.5 5.5 0 1 1 11 0|M8 11l2.5-3.5"],
  under: ["Under pace: room left for the rest of the time", "M1.5 4.5l4 4 2.5-2.5 5 5|M9.5 11H13V7.5"],
};

export function quietLimits(accounts: Account[], ais: Ai[]) {
  const shown = new Set(accounts.map((a) => (a.ai === "codex" ? "chatgpt" : a.ai)));
  const quiet = ais.filter(([id]) => caps(id).limits === false && !shown.has(id)).map((a) => a[1]);
  return quiet.length
    ? (quiet.length > 1 ? quiet.slice(0, -1).join(", ") + " and " : "") + quiet[quiet.length - 1] + (quiet.length > 1 ? " do not report their limits." : " does not report its limits.")
    : "";
}

export const checkedLine = (a: Account) => (a.checked ? "Checked " + ago(a.checked) : "");
