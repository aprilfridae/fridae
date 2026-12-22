/* Shared formatting, forgiving API helpers, and session-token copy scrubber. */
import { api, TOKEN } from "./api";

export const cssZoom = () => parseFloat(document.documentElement.style.zoom) || 1;
export function ago(ts: number) {
  const s = Date.now() / 1000 - ts;
  if (s < 90) return "just now";
  if (s < 3600) return Math.round(s / 60) + " min ago";
  if (s < 86400) return Math.round(s / 3600) + " h ago";
  if (s < 86400 * 7) return Math.round(s / 86400) + " d ago";
  return new Date(ts * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short" });
}
export const fmtTokens = (n: number) => (n >= 1e6 ? (n / 1e6).toFixed(n >= 1e7 ? 0 : 1) + "M" : n >= 1e3 ? Math.round(n / 1e3) + "k" : String(n));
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
