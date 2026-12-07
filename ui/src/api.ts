/* HTTP/SSE client with X-Token auth, web-auth reload handling, and remote /m/<machine>/ routing. */
import { back, markReply, mediaPath, route } from "./remote/route";

export const TOKEN = new URLSearchParams(location.search).get("t") || "";

export function reqId(): string {
  const c = (globalThis as any).crypto;
  return c && typeof c.randomUUID === "function" ? c.randomUUID() : `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
}

export const withToken = (u: unknown): string => (mediaPath(u) ? (TOKEN ? `${u as string}?t=${TOKEN}` : (u as string)) : "");

let reloadingAuth = false;
const authReload = (status: number, j: any) => {
  if (status !== 401 || !j?.web_auth_required) return false;
  if (!reloadingAuth) { reloadingAuth = true; location.reload(); }
  return true;
};
const baseHeaders = (extra: Record<string, string>) => ({ "X-Fridae-Web": "1", ...extra, ...(TOKEN ? { "X-Token": TOKEN } : {}) });

export async function api(path: string, body?: unknown): Promise<any> {
  const to = route(path, body);
  const r = await fetch(to.url, {
    method: to.body === undefined ? "GET" : "POST",
    headers: baseHeaders({ "Content-Type": "application/json" }),
    body: to.body === undefined ? undefined : JSON.stringify(to.body),
  });
  if (!to.m) {
    const j = await r.json();
    authReload(r.status, j);
    return j;
  }
  let j: any = null;
  try {
    j = await r.json();
    if (authReload(r.status, j)) return j;
  } finally {
    if (!(r.status === 401 && j?.web_auth_required)) markReply(to.m, r.status, j);
  }
  return back(to.m, to.rest, j);
}

export async function streamSse(url: string, onData: (data: any) => void, signal?: AbortSignal): Promise<"ok" | "unsupported"> {
  const r = await fetch(url, { method: "GET", headers: baseHeaders({ Accept: "text/event-stream" }), cache: "no-store", signal });
  if (r.status === 401) {
    try { authReload(401, await r.json()); } catch {}
    throw new Error("unauthorized");
  }
  if (r.status === 404 || r.status === 405 || !r.body) return "unsupported";
  if (!r.ok) throw new Error("sse " + r.status);
  if (!(r.headers.get("content-type") || "").toLowerCase().includes("text/event-stream")) return "unsupported";
  const reader = r.body.getReader(), dec = new TextDecoder();
  let buf = "";
  for (;;) {
    const { value, done } = await reader.read();
    if (value) {
      buf += dec.decode(value, { stream: true });
      for (;;) {
        const idx = buf.indexOf("\n\n"), crIdx = buf.indexOf("\r\n\r\n");
        const cut = idx >= 0 && (crIdx < 0 || idx < crIdx) ? idx : crIdx;
        if (cut < 0) break;
        const raw = buf.slice(0, cut);
        buf = buf.slice(cut + (cut === idx ? 2 : 4));
        const payload = raw.split(/\r?\n/).filter((l) => l.startsWith("data:")).map((l) => l.slice(5).trimStart()).join("\n");
        if (payload) try { onData(JSON.parse(payload)); } catch {}
      }
    }
    if (done) break;
  }
  return "ok";
}
