/* Tokens used: POST /api/usage for the last 14 days, summed for today (in all and for each AI that ran) and for each
   day by AI, kept in the store for Usage. Which AI Usage shows, and the AIs it lists. */
import { api } from "../api";
import { cell, store, type Sum, type UsageDay } from "../store";
import { host } from "../host";
import { aiName } from "../ai";
import { fmtTokens } from "../util";

/* the AI whose page Usage shows ("all": every AI together) */
export const usagePick = cell("all");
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

const turnsText = (n: number) => n + (n === 1 ? " turn" : " turns");
/* `quiet`: turns the AI ran without reporting what they used (Cursor on its kept connection). They are said as such, never counted as zero. */
const sum = (list: any[]): Sum => list.reduce((a, x) => ({ total: a.total + (x.total || 0), input: a.input + (x.input || 0), output: a.output + (x.output || 0), cached: a.cached + (x.cache_read || 0), cost: a.cost + (x.cost || 0), turns: a.turns + 1, quiet: a.quiet + (x.unreported ? 1 : 0) }), { total: 0, input: 0, output: 0, cached: 0, cost: 0, turns: 0, quiet: 0 });
const shown = (s: Sum) => (s.quiet === s.turns ? "–" : fmtTokens(s.total - s.cached));
const said = (id: string, s: Sum) => [
  s.turns > s.quiet ? turnsText(s.turns - s.quiet) + " · " + fmtTokens(s.input) + " in, " + fmtTokens(s.output) + " out" + (s.cached ? ", " + fmtTokens(s.cached) + " read from cache" : "") + (s.cost ? " · about $" + s.cost.toFixed(2) + " at API prices" : "") : "",
  s.quiet ? turnsText(s.quiet) + " not reported by " + aiName(id) + " over this connection" : "",
].filter(Boolean).join(" · ");

export async function loadUsage() {
  const day = new Date(); day.setHours(0, 0, 0, 0);
  const today = day.getTime() / 1000;
  /* each day's midnight, oldest first (a day is not always 24 hours long, so each is its own date) */
  const starts = Array.from({ length: DAYS }, (_, i) => { const d = new Date(day); d.setDate(d.getDate() - (DAYS - 1 - i)); return d.getTime() / 1000; });
  let r; try { r = await api("/api/usage", { since: starts[0] }); } catch (e) { return; }
  const recs = ((r && r.records) || []).filter((x: any) => x.t >= starts[0]);
  const now = recs.filter((x: any) => x.t >= today), all = sum(now);
  /* nothing counted yet while the day's first turn runs: "…", not a "0" that looks like nothing is happening */
  const first = !now.length && !!host.anyBusy();
  /* every AI that ran today, the ones offered here first (an expert may run on one that is not) */
  const ran = [...new Set(store.get().ais.map((a) => a[0]).concat(now.map((x: any) => x.ai).filter(Boolean)))];
  const rows = ran.map((id) => [id, sum(now.filter((x: any) => x.ai === id))] as [string, Sum]).filter(([, s]) => s.turns);
  const todayBy: Record<string, Sum> = {};
  for (const id of new Set(now.map((x: any) => usageId(String(x.ai || ""))))) todayBy[id as string] = sum(now.filter((x: any) => usageId(String(x.ai || "")) === id));
  const days: UsageDay[] = starts.map((at) => ({ at, by: {} }));
  for (const x of recs) {
    let i = DAYS - 1; while (i > 0 && x.t < starts[i]) i--;
    const id = usageId(String(x.ai || "")), n = Math.max(0, (x.total || 0) - (x.cache_read || 0));
    if (id && n) days[i].by[id] = (days[i].by[id] || 0) + n;
  }
  store.set({ usage: { all, first, rows: rows.map(([id, s]) => [id, s, shown(s), said(id, s)]), today: todayBy, days } });
}
/* after a turn: soon, once, however many asked */
let timer = 0;
export function loadUsageSoon() { clearTimeout(timer); timer = setTimeout(loadUsage, 400) as unknown as number; }
