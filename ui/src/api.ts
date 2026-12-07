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

/* Reads a UTF-8 SSE stream over fetch (carrying X-Token / HttpOnly session cookies) and returns `"ok"` on clean EOF,
   `"unsupported"` on 404/405/non-SSE/missing ReadableStream so older servers gracefully fall back to long-polling, or
   throws on network/HTTP failure. */
export async function streamSse(url: string, onData: (data: any) => void, signal?: AbortSignal): Promise<"ok" | "unsupported"> {
  const headers: Record<string, string> = { "X-Fridae-Web": "1", Accept: "text/event-stream" };
  if (TOKEN) headers["X-Token"] = TOKEN;
  const r = await fetch(url, { method: "GET", headers, cache: "no-store", signal });
  if (r.status === 401) {
    try {
      const j = await r.json();
      if (j && j.web_auth_required && !reloadingAuth) { reloadingAuth = true; location.reload(); }
    } catch {}
    throw new Error("unauthorized");
  }
  if (r.status === 404 || r.status === 405 || !r.body) return "unsupported";
  if (!r.ok) throw new Error("sse " + r.status);
  const ct = (r.headers.get("content-type") || "").toLowerCase();
  if (!ct.includes("text/event-stream")) return "unsupported";
  const reader = r.body.getReader();
  const dec = new TextDecoder();
  let buf = "";
  for (;;) {
    const { value, done } = await reader.read();
    if (value) {
      buf += dec.decode(value, { stream: true });
      for (;;) {
        const idx = buf.indexOf("\n\n");
        const crIdx = buf.indexOf("\r\n\r\n");
        const cut = idx >= 0 && (crIdx < 0 || idx < crIdx) ? idx : crIdx;
        if (cut < 0) break;
        const sepLen = cut === idx ? 2 : 4;
        const raw = buf.slice(0, cut);
        buf = buf.slice(cut + sepLen);
        const lines = raw.split(/\r?\n/).filter((l) => l.startsWith("data:"));
        if (!lines.length) continue;
        const payload = lines.map((l) => l.slice(5).trimStart()).join("\n");
        if (!payload) continue;
        try { onData(JSON.parse(payload)); } catch {}
      }
    }
    if (done) break;
  }
  return "ok";
}
