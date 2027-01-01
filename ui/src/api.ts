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

/* What the page itself asked for before this code was there (index.html); each answer is used once. */
const first: Record<string, Promise<Response | null>> = (globalThis as any).firstAnswers || {};

export async function api(path: string, body?: unknown): Promise<any> {
  const to = route(path, body);
  const asked = to.body === undefined && first[to.url];
  if (asked) delete first[to.url];
  const r = (asked && await asked) || await fetch(to.url, {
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

/** An answer that is bytes, from the computer that the address is about; an error of it is JSON as everywhere. `slow`: how long
    its body took after its first byte (ms). */
export async function apiBytes(path: string): Promise<{ type: string; bytes: ArrayBuffer; slow: number }> {
  const to = route(path);
  let r: Response | null = null, j: any = null;
  try {
    r = await fetch(to.url, { headers: baseHeaders({}), cache: "no-store" });
    const began = performance.now(), bytes = await r.arrayBuffer(), type = (r.headers.get("Content-Type") || "").split(";")[0];
    if (type === "application/json") { try { j = JSON.parse(new TextDecoder().decode(bytes)); } catch {} }
    if (!r.ok) { authReload(r.status, j); throw new Error(j?.error || `HTTP ${r.status}`); }
    return { type, bytes, slow: performance.now() - began };
  } finally {
    if (to.m && r && !(r.status === 401 && j?.web_auth_required)) markReply(to.m, r.status, j);
  }
}

export async function apiRaw(
  path: string,
  blob: Blob,
  opts: { contentType?: string; onProgress?: (loaded: number, total: number) => void; signal?: AbortSignal } = {},
): Promise<any> {
  const to = route(path);
  const headers = baseHeaders({ "Content-Type": opts.contentType || "application/octet-stream" });
  const finish = (status: number, text: string) => {
    let j: any = null;
    try { j = JSON.parse(text); } catch { j = { ok: false, error: `HTTP ${status}` }; }
    if (!to.m) { authReload(status, j); return j; }
    if (!authReload(status, j)) markReply(to.m, status, j);
    return back(to.m, to.rest, j);
  };
  if (opts.onProgress && typeof XMLHttpRequest !== "undefined") {
    return await new Promise((resolve, reject) => {
      const xhr = new XMLHttpRequest();
      xhr.open("POST", to.url, true);
      for (const [k, v] of Object.entries(headers)) xhr.setRequestHeader(k, v);
      const onAbort = () => xhr.abort();
      if (opts.signal) {
        if (opts.signal.aborted) { reject(new DOMException("Aborted", "AbortError")); return; }
        opts.signal.addEventListener("abort", onAbort, { once: true });
      }
      xhr.upload.onprogress = (ev) => {
        if (ev.lengthComputable) opts.onProgress!(ev.loaded, ev.total);
        else opts.onProgress!(ev.loaded, blob.size);
      };
      xhr.onload = () => {
        opts.signal?.removeEventListener("abort", onAbort);
        resolve(finish(xhr.status, xhr.responseText));
      };
      xhr.onerror = () => { opts.signal?.removeEventListener("abort", onAbort); reject(new Error("Upload failed")); };
      xhr.onabort = () => { opts.signal?.removeEventListener("abort", onAbort); reject(new DOMException("Aborted", "AbortError")); };
      xhr.send(blob);
    });
  }
  const r = await fetch(to.url, { method: "POST", headers, body: blob, signal: opts.signal });
  return finish(r.status, await r.text());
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
