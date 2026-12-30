/* Drafts outlive a restart: their text is written to localStorage shortly after it changes. Another window may be
   writing too, so only what changed in this one is written, and a draft that another window has sent stays gone.
   Files are not kept. */
import type { KeptText } from "./composerDrafts";
import { listen } from "../util";

const KEY = "fridae_drafts", MOST = 200;
type Entry = KeptText & { at: number };

export function readKept(): Record<string, Entry> {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) || "{}");
    return v && typeof v === "object" && !Array.isArray(v) ? v : {};
  } catch { return {}; }
}

/* each draft this window has, as it last read or wrote it */
const known = new Map<string, string>();
export function loadKept(): Record<string, Entry> {
  const all = readKept();
  known.clear();
  for (const k in all) if (typeof all[k]?.v === "string") known.set(k, all[k].v);
  return all;
}

export function writeKept(now: Record<string, KeptText>, at = Date.now()) {
  const all = readKept();
  let changed = false;
  for (const k in now) if (known.get(k) !== now[k].v) { all[k] = { ...now[k], at }; known.set(k, now[k].v); changed = true; }
  for (const k of [...known.keys()]) if (!now[k]) {
    // (what another window has written there since is its own)
    if (all[k]?.v === known.get(k)) { delete all[k]; changed = true; }
    known.delete(k);
  }
  if (!changed) return;
  const newest = Object.entries(all).sort((a, b) => (b[1]?.at || 0) - (a[1]?.at || 0)).slice(0, MOST);
  try { localStorage.setItem(KEY, JSON.stringify(Object.fromEntries(newest))); } catch {}
}

/** Drafts this window still has as they were, and another window has sent or cleared since: their key and text. */
export function sentElsewhere(): [string, string][] {
  const all = readKept();
  const gone = [...known].filter(([k]) => !all[k]);
  gone.forEach(([k]) => known.delete(k));
  return gone;
}
export const onKeptElsewhere = (f: () => void) => listen(window, "storage", (e: StorageEvent) => { if (e.key === KEY) f(); });
