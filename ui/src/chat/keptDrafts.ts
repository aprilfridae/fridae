/* Drafts outlive a restart: their text is written to localStorage shortly after it changes. Another tab may be writing
   too, so only the conversations this page has had a draft for are replaced. Files are not kept. */
import type { KeptText } from "./composerDrafts";

const KEY = "fridae_drafts", MOST = 200;
type Entry = KeptText & { at: number };

export function readKept(): Record<string, Entry> {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) || "{}");
    return v && typeof v === "object" && !Array.isArray(v) ? v : {};
  } catch { return {}; }
}

const touched = new Set<string>();
export function writeKept(now: Record<string, KeptText>, at = Date.now()) {
  const all = readKept();
  for (const k in now) touched.add(k);
  for (const k of touched) {
    const x = now[k];
    if (!x) { delete all[k]; touched.delete(k); }
    else all[k] = { ...x, at: all[k]?.v === x.v ? all[k].at : at };
  }
  const newest = Object.entries(all).sort((a, b) => (b[1]?.at || 0) - (a[1]?.at || 0)).slice(0, MOST);
  try { localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(newest))); } catch {}
}
