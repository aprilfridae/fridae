/* Shared formatting, forgiving API helpers, and session-token copy scrubber. */
import { api, TOKEN } from "./api";

/* A date in the reader's own language. The formatter is kept, because making one takes far longer than using it and
   `Date.toLocaleString` makes one per call. Another time zone gets its own. */
const dateAs = (shape: Intl.DateTimeFormatOptions) => {
  const made = new Map<number, Intl.DateTimeFormat>();
  return (d: Date) => {
    const zone = d.getTimezoneOffset();
    if (isNaN(zone)) return String(d);
    if (!made.has(zone)) made.set(zone, new Intl.DateTimeFormat([], shape));
    return made.get(zone)!.format(d);
  };
};
/** "4:30 PM" */
export const clockTime = dateAs({ hour: "numeric", minute: "2-digit" });
/** "Dec 16" */
export const dayMonth = dateAs({ day: "numeric", month: "short" });
/** Calendar days from `now` to `d`: 0 today, 1 tomorrow, -1 yesterday. */
export function daysAway(d: Date, now = new Date()) {
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  return Math.round((day(d) - day(now)) / 86400000);
}

/** 16 random hex digits, to know one job from another. */
export const newId = () => Array.from(crypto.getRandomValues(new Uint8Array(8)), (b) => b.toString(16).padStart(2, "0")).join("");
export const cap = (s: string) => (s ? s.charAt(0).toUpperCase() + s.slice(1) : s);
/** A folder's path without the slashes it may end in. */
export const noSlash = (path: string) => path.replace(/[\\/]+$/, "");
/** The reader wants less motion: by the Animations setting, or as they asked their system. */
export { still } from "./motion";
export const clamp = (v: number, lo = 0, hi = 1) => Math.max(lo, Math.min(hi, v));
/** Has `fn` called for each of `events` (names with a space between) until the function this returns is called. */
export function listen(target: EventTarget | null | undefined, events: string, fn: (e: any) => void, how?: AddEventListenerOptions | boolean) {
  const names = events.split(" ");
  for (const name of names) target?.addEventListener(name, fn, how);
  return () => { for (const name of names) target?.removeEventListener(name, fn, how); };
}
/** The event is dealt with: nothing else reacts to it. */
export const halt = (e: Event) => { e.preventDefault(); e.stopPropagation(); };

export const cssZoom = () => parseFloat(document.documentElement.style.zoom) || 1;
export function ago(ts: number) {
  const s = Date.now() / 1000 - ts;
  if (s < 90) return "just now";
  if (s < 3600) return Math.round(s / 60) + " min ago";
  if (s < 86400) return Math.round(s / 3600) + " h ago";
  if (s < 86400 * 7) return Math.round(s / 86400) + " d ago";
  return dayMonth(new Date(ts * 1000));
}
/** How long something has been going: "26s", "4m 26s", "20h 4m 26s". */
export const elapsed = (secs: number) => {
  const s = Math.max(0, Math.floor(secs)), m = Math.floor(s / 60), h = Math.floor(m / 60);
  return (h ? `${h}h ` : "") + (m ? `${m % 60}m ` : "") + `${s % 60}s`;
};
/** The same for a narrow place: "26s", "4m", "20h 4m". */
export const spell = (secs: number) => { const s = elapsed(secs); return secs < 60 ? s : s.replace(/ \d+s$/, ""); };
export const fmtTokens = (n: number) => (n >= 1e9 ? (n / 1e9).toFixed(n >= 1e10 ? 0 : 1) + "B" : n >= 1e6 ? (n / 1e6).toFixed(n >= 1e7 ? 0 : 1) + "M" : n >= 1e3 ? Math.round(n / 1e3) + "k" : String(n));
export async function post(path: string, body?: unknown): Promise<any> {
  try { return await api(path, body); } catch { return { ok: false, error: "Could not reach the app." }; }
}
export async function quiet(path: string, body?: unknown): Promise<any> {
  try { return await api(path, body); } catch { return null; }
}

/** Puts text on the clipboard; a page served over plain http has no clipboard API, so a hidden field stands in. */
export async function copyText(text: string): Promise<boolean> {
  try { await navigator.clipboard.writeText(text); return true; } catch {}
  const field = Object.assign(document.createElement("textarea"), { value: text, readOnly: true });
  field.style.cssText = "position:fixed;left:-9999px;top:0;opacity:0;";
  document.body.appendChild(field);
  field.select();
  let ok = false;
  try { ok = document.execCommand("copy"); } catch {}
  field.remove();
  return ok || !!(await quiet("/api/copy", { text }))?.ok;
}

const COPY_ATTRS = ["src", "href", "srcset", "poster", "data-src"];
const untoken = (url: string) => {
  const out = url.replace(/([?&])t=[^&#\s,]*&?/g, (_m, sep: string) => sep).replace(/[?&](#|$|\s|,)/g, "$1").replace(/[?&](?=[,\s])/g, "");
  return TOKEN ? out.split(TOKEN).join("") : out;
};
const tokened = (v: string) => /[?&]t=/.test(v) || (!!TOKEN && v.includes(TOKEN));
export function installCopyClean() {
  document.addEventListener("copy", (ev: ClipboardEvent) => {
    const a = document.activeElement as HTMLElement | null;
    if (a && (a.tagName === "INPUT" || a.tagName === "TEXTAREA" || a.isContentEditable)) return;
    const sel = window.getSelection();
    if (!sel?.rangeCount || sel.isCollapsed || !ev.clipboardData) return;
    const box = document.createElement("div");
    for (let i = 0; i < sel.rangeCount; i++) box.appendChild(sel.getRangeAt(i).cloneContents());
    if (!tokened(box.innerHTML)) return;
    box.querySelectorAll("*").forEach((n) => { for (const k of COPY_ATTRS) { const v = n.getAttribute(k); if (v && tokened(v)) n.setAttribute(k, untoken(v)); } });
    ev.clipboardData.setData("text/html", TOKEN ? box.innerHTML.split(TOKEN).join("") : box.innerHTML);
    ev.clipboardData.setData("text/plain", sel.toString());
    ev.preventDefault();
  });
}

/** What a field holds, from one of its events. */
export const valOf = (e: Event) => (e.target as HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement).value;
