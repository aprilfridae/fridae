/* A new version of this page. The files behind an open page can be replaced at any time (LAN UI Sync, an update of the
   server), so the page loads itself again, at a moment when that takes nothing from the user, and comes back to where
   they were: `keepPlace` as it goes, `takePlace` when it is there again. What was typed is kept by the message box. */
import { store } from "../store";
import { remembered } from "../saved";
import { listen } from "../util";
import { app, fridaeApp } from "./state";

export type Place = { proj: string | null; view: string; chat: string | null; draft: boolean; at: { back: number; dy: number } | null; settings: string; usage: boolean };
const PLACE = "fridae_place_now", ASKED = "fridae_ui_hash";
const session = {
  get: (key: string) => { try { return sessionStorage.getItem(key); } catch { return null; } },
  set: (key: string, v: string | null) => { try { if (v === null) sessionStorage.removeItem(key); else sessionStorage.setItem(key, v); } catch {} },
};

export function keepPlace() {
  if (!app.booted) return;   /* it goes before it was there: what is kept already is still where the user was */
  const s = store.get(), place: Place = { proj: app.curProj, view: app.view, chat: app.current, draft: app.draftOn, at: fridaeApp().chat.place(), settings: s.settings.open ? s.settings.page : "", usage: !!s.usageOpen };
  session.set(PLACE, JSON.stringify(place));
}
/** Where the user was when this window's page went, once. */
export function takePlace(): Place | null {
  const kept = session.get(PLACE);
  session.set(PLACE, null);
  try { const p = JSON.parse(kept || "null"); return p && typeof p === "object" && typeof p.view === "string" ? p : null; } catch { return null; }
}

/* ---- a moment when nothing is lost ---- */
const hands = { down: false, at: -Infinity };
const EDITS = "input, textarea, select, [contenteditable=true]";
/** What the page would take from the user if it went now; "" when nothing. */
export function inHand(now = performance.now()): string {
  if (hands.down) return "a press";
  if (now - hands.at < 2000) return "just now";
  if (fridaeApp().chat.holds()) return "a recording or a file";
  if (now - hands.at > 300_000) return "";   /* left alone for five minutes: a page of old files is worse than a word in a search box */
  const el = document.activeElement as HTMLInputElement | null;
  if (el && el.id !== "box" && el.matches?.(EDITS) && !/^(checkbox|radio|range|button)$/.test(el.type || "") && (el.value || el.textContent || "").trim()) return "a field";
  if (!document.hidden && String(document.getSelection?.() || "").trim()) return "a selection";
  return "";
}
let waiting: any = 0;
/** Load the page again at the next quiet moment. `hash` names the version it is for: each is tried once. */
export function freshPage(hash: string, say: () => void) {
  if (waiting || (hash && session.get(ASKED) === hash)) return;
  let told = false;
  const look = () => {
    waiting = 0;
    if (inHand()) { told = false; waiting = setTimeout(look, 300); return; }
    if (!told) { told = true; say(); waiting = setTimeout(look, 220); return; }   /* long enough to be read, and looked at again */
    if (hash) session.set(ASKED, hash);
    fridaeApp().chat.keepDrafts();
    location.reload();
  };
  look();
}

/** The version of app.js this page was made with (ui/build.py writes it into index.html); "" on a page built without. */
export const ownVersion = (src: string | null | undefined) => /app\.js\?v=([0-9a-f]{8,64})/.exec(src || "")?.[1] || "";
/** Whether the files behind this page are another version by now. The news of a change can be missed: it comes while the
    page is still loading, or in a stretch of events that was lost. */
export async function checkFresh(say: () => void) {
  const own = ownVersion(document.querySelector('script[type="module"][src*="app.js"]')?.getAttribute("src"));
  if (!own) return;
  let m: any = null;
  try { m = await fridaeApp().api("/api/ui-sync/manifest"); } catch { return; }
  const served = m?.files?.["app.js"]?.sha256;
  if (typeof served === "string" && served && !served.startsWith(own)) freshPage(String(m.hash || served), say);
}

export function watchHands() {
  const moved = () => { hands.at = performance.now(); };
  listen(window, "pointerdown", () => { hands.down = true; moved(); }, { capture: true, passive: true });
  /* (dragging the window or a file ends without a pointerup) */
  listen(window, "pointerup pointercancel dragend drop", () => { hands.down = false; moved(); }, { capture: true, passive: true });
  listen(window, "blur", (e: Event) => { if (e.target === window) hands.down = false; });
  listen(window, "pointermove", (e: any) => { if (!e.buttons) hands.down = false; }, { capture: true, passive: true });
  listen(window, "keydown input", moved, { capture: true, passive: true });
  listen(window, "pagehide", keepPlace);
}
