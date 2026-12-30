export type Total = { turns:number; reported:number; estimated:number; unknown:number };
export type Bill = { request:string; total:Total; attempts:Total[]; starts:number };
export type RequestCost = { id:string; total:Total; starts:number; at:number; routine:string };
export type Limits = { usd:number; attempts:number; minutes:number };

function usd(v:number) {
  return v > 0 && v < 0.01 ? "<$0.01" : "$" + v.toFixed(2);
}
export function price(t?:Total) {
  if (!t?.turns) return "";
  if (t.unknown === t.turns) return "Price unknown";
  const label = t.estimated ? (t.reported ? "API value" : "estimated") : "reported";
  return usd(t.reported + t.estimated) + " " + label + (t.unknown ? " · " + t.unknown + " unpriced" : "");
}
export function explain(t?:Total) {
  return t?.turns ? [usd(t.reported)+" reported", usd(t.estimated)+" estimated", t.unknown+" unpriced"].join(" · ") : "";
}
export function limitsOf(usd:string, attempts:string, minutes:string):Limits | null {
  const l = { usd:Number(usd), attempts:Number(attempts), minutes:Number(minutes) };
  return [l.attempts,l.minutes].every(n=>Number.isSafeInteger(n) && n >= 0)
    && Number.isFinite(l.usd) && l.usd >= 0 ? l : null;
}
