/* What this browser remembers between visits. It may refuse (a private window, storage switched off): then nothing is kept. */
export const remembered = (key: string) => { try { return localStorage.getItem(key); } catch { return null; } };

/** What was remembered as an object or a list; {} when there is none. */
export function rememberedObject(key: string): any {
  try { const v = JSON.parse(remembered(key) || "{}"); return v && typeof v === "object" ? v : {}; } catch { return {}; }
}

/** Keeps text or a number as it is and an object as JSON; null forgets it. Says whether that worked. */
export function remember(key: string, value: string | number | object | null): boolean {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, typeof value === "object" ? JSON.stringify(value) : String(value));
    return true;
  } catch { return false; }
}
