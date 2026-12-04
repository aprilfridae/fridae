/* The app's own server: the same call the old page makes (its `api()`, which comes here once app.js has loaded), with
   the window's token. A call about a chat or project on another computer goes to that computer through this one's
   app (remote/route.ts), and what this computer's app answered (offline, not paired, identity changed) is noted on
   that machine. */
import { back, markReply, mediaPath, route } from "./remote/route";

export const TOKEN = new URLSearchParams(location.search).get("t") || "";

export function reqId(): string {
  const c = (globalThis as any).crypto;
  if (c && typeof c.randomUUID === "function") return c.randomUUID();
  return Date.now().toString(36) + "-" + Math.random().toString(36).slice(2, 10);
}

/* A picture's address with the page's token after it (or bare same-origin path when authenticated via HttpOnly web
   session cookie in headless Linux web mode). Only /img/, /att/, and /media/ paths are accepted. */
export const withToken = (u: unknown): string => (mediaPath(u) ? (TOKEN ? (u as string) + "?t=" + TOKEN : (u as string)) : "");

let reloadingAuth = false;

export async function api(path: string, body?: unknown): Promise<any> {
  const to = route(path, body);
  const headers: Record<string, string> = { "X-Fridae-Web": "1", "Content-Type": "application/json" };
  if (TOKEN) headers["X-Token"] = TOKEN;
  const r = await fetch(to.url, { method: to.body === undefined ? "GET" : "POST", headers, body: to.body === undefined ? undefined : JSON.stringify(to.body) });
  if (!to.m) {
    const j = await r.json();
    if (r.status === 401 && j && j.web_auth_required && !reloadingAuth) {
      reloadingAuth = true;
      location.reload();
    }
    return j;
  }
  let j: any = null;
  try {
    j = await r.json();
    if (r.status === 401 && j && j.web_auth_required) {
      if (!reloadingAuth) {
        reloadingAuth = true;
        location.reload();
      }
      return j;
    }
  } finally {
    if (!(r.status === 401 && j && j.web_auth_required)) markReply(to.m, r.status, j);
  }
  return back(to.m, to.rest, j);
}
