export type Limits = { usd:number; attempts:number; minutes:number };

export function limitsOf(usd:string, attempts:string, minutes:string):Limits | null {
  const l = { usd:Number(usd), attempts:Number(attempts), minutes:Number(minutes) };
  return [l.attempts,l.minutes].every(n=>Number.isSafeInteger(n) && n >= 0)
    && Number.isFinite(l.usd) && l.usd >= 0 ? l : null;
}
