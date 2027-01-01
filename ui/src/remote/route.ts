/* Remote chat/project ID prefixing (<machine>~<id>) and /m/<machine>/ request/response routing. */
import { store, type Machine } from "../store";

export const SEP = "~";

const machine = (id: string): Machine | undefined => store.get().machines.find((x) => x.id === id);
export function machineOf(key: string | null | undefined): string {
  if (!key || typeof key !== "string") return "";
  const i = key.indexOf(SEP);
  return i > 0 && machine(key.slice(0, i)) ? key.slice(0, i) : "";
}
export const bare = (key: string) => { const m = machineOf(key); return m ? key.slice(m.length + 1) : key; };
export const withM = (m: string, v: string) => (m ? m + SEP + v : v);
export const homeOf = (id: string) => withM(machineOf(id), "");
export const isHome = (key: string | null | undefined) => !!key && key.endsWith(SEP) && !!machineOf(key) && key.length === machineOf(key).length + 1;

const UA = typeof navigator !== "undefined" ? navigator.userAgent : "";
export const HERE = /Mac/.test(UA) ? "Mac" : /Linux|X11/.test(UA) ? "computer" : "PC";
export const nameOf = (m: string) => (m ? (machine(m) || { name: "Another computer" }).name : store.get().here || "This " + HERE);
export const online = (m: string) => !m || !!(machine(m) || { online: false }).online;
export const troubleOf = (m: string): string => { const x = m ? machine(m) : null; return !x ? "" : x.trouble || (x.online ? "" : "offline"); };
export const TROUBLE_SHORT: Record<string, string> = { offline: "offline", unpaired: "needs pairing again", changed: "identity changed" };
export const TROUBLE_LINE: Record<string, string> = { offline: "Offline", unpaired: "Needs pairing again", changed: "Identity changed" };

export function troubleSaid(m: string) {
  const t = troubleOf(m), n = nameOf(m);
  return t === "unpaired" ? `${n} needs pairing again. Your message is still here.`
    : t === "changed" ? `${n}'s identity changed. Pair it again to be sure it is yours. Your message is still here.`
    : `Couldn't reach ${n}. Make sure fridae is open there with Let my other computers connect on, and that both are on the same network. Your message is still here.`;
}

export const plainPath = (u: any): boolean =>
  typeof u === "string" && /^\/(?!\/)[\w\-./%~+=@!$'()*,;:]*$/.test(u)
  && !/(^|\/)(\.|%2e){1,2}(\/|$)/i.test(u) && !/%(2f|5c|00)/i.test(u);
export const mediaPath = (u: any): boolean => plainPath(u) && /^(\/m\/[^/]+)?\/(img|att|media)\/./.test(u);
export const at = (m: string, path: string) => (m ? "/m/" + encodeURIComponent(m) + path : path);

export function markOnline(m: string, on: boolean, trouble?: "" | "unpaired" | "changed") {
  const ms = store.get().machines, i = ms.findIndex((x) => x.id === m);
  if (i < 0) return;
  const t = trouble === undefined ? ms[i].trouble || "" : trouble;
  if (ms[i].online === on && (ms[i].trouble || "") === t) return;
  const next = ms.slice();
  next[i] = { ...ms[i], online: on, trouble: t };
  store.set({ machines: next });
}

export function markReply(m: string, status: number, body: any) {
  const err = body && typeof body === "object" ? body.error : "";
  if (status === 401) markOnline(m, false, "unpaired");
  else if (status === 502 && err === "identity changed") markOnline(m, false, "changed");
  else if (status === 502 || (status === 404 && err === "unknown computer")) markOnline(m, false);
  else markOnline(m, true, "");
}

const NAMES = ["agent", "id", "target", "lead", "parent", "path", "project", "chat"];
export function route(path: string, body?: any): { url: string; body: any; m: string; rest: string } {
  const to = /^\/m\/([^/]+)(\/.*)$/.exec(path);
  if (to) return { url: path, body, m: decodeURIComponent(to[1]), rest: to[2] };
  const qi = path.indexOf("?"), base = qi < 0 ? path : path.slice(0, qi), query = qi < 0 ? "" : path.slice(qi + 1);
  const params = query ? query.split("&").map((kv) => { const j = kv.indexOf("="); return j < 0 ? [kv, null] : [kv.slice(0, j), decodeURIComponent(kv.slice(j + 1).replace(/\+/g, " "))]; }) as [string, string | null][] : [];
  let m = "";
  const isObj = body && typeof body === "object" && !Array.isArray(body);
  if (isObj) for (const k of NAMES) if (!m && typeof body[k] === "string") m = machineOf(body[k]);
  for (const [, v] of params) if (!m && v) m = machineOf(v);
  if (!m) return { url: path, body, m: "", rest: path };
  const strip = (v: any) => (typeof v === "string" && v.startsWith(m + SEP) ? v.slice(m.length + 1) : v);
  const b = isObj ? Object.assign({ ...body }, Object.fromEntries(NAMES.filter((k) => k in body).map((k) => [k, strip(body[k])]))) : body;
  const q = params.map(([k, v]) => (v === null ? k : k + "=" + encodeURIComponent(strip(v)))).join("&");
  const rest = base + (q ? "?" + q : "");
  return { url: at(m, rest), body: b, m, rest };
}

export function back(m: string, rest: string, r: any): any {
  if (!r || typeof r !== "object") return r;
  const p = rest.split("?")[0], pre = (v: any) => (typeof v === "string" && v ? m + SEP + v : v);
  if (typeof r.agent === "string") r.agent = pre(r.agent);
  if (r.project && typeof r.project === "object" && typeof r.project.path === "string") r.project = { ...r.project, path: pre(r.project.path), machine: m };
  if (p === "/api/projects" && Array.isArray(r.projects)) r.projects = r.projects.map((x: any) => ({ ...x, path: pre(x.path), machine: m }));
  if (p === "/api/history") {
    const fix = (c: any) => ({ ...c, id: pre(c.id), parent: pre(c.parent), project: m + SEP + (c.project || "") });
    if (Array.isArray(r.chats)) r.chats = r.chats.map(fix);
    if (Array.isArray(r.deleted)) r.deleted = r.deleted.map(fix);
  }
  if (p === "/api/review") {
    if (typeof r.project === "string") r.project = pre(r.project);
    if (r.run?.lead) r.run = { ...r.run, lead: pre(r.run.lead) };
    r.via = at(m, "");
  }
  if (p === "/api/pulls" && Array.isArray(r.pulls)) r.pulls = r.pulls.map((x: any) => ({ ...x, chat: pre(x.chat) }));
  if (p === "/api/agy-swarm" && Array.isArray(r.swarm?.members)) r.swarm.members = r.swarm.members.map((x: any) => ({ ...x, chat: pre(x.chat) }));
  return r;
}

const HERE_ONLY = new Set(["setup", "promo_engine", "mode", "clips", "attached", "promo", "usage", "settings_changed", "theme_set", "alert_open", "ui_updated", "update_restarting", "bots"]);
export function eventFrom(m: string, e: any, live: boolean): any {
  if (!e || HERE_ONLY.has(e.kind)) return null;
  const x = { ...e, id: live ? Number.MAX_SAFE_INTEGER : 0 }, pre = (v: string) => m + SEP + v;
  if (e.kind === "accounts_changed" || e.kind === "openmausbot") x.machine = m;
  for (const k of ["agent", "parent", "helper", "lead", "team", "req"]) if (typeof x[k] === "string" && x[k]) x[k] = pre(x[k]);
  if (x.kind === "project" && typeof x.path === "string") { x.path = pre(x.path); x.machine = m; }
  if (typeof x.project === "string" && x.project) x.project = pre(x.project);
  if (x.run?.lead) x.run = { ...x.run, lead: pre(x.run.lead) };
  const urls = (list: any[]) => list.filter((u) => mediaPath(u) && !/^\/m\//.test(u)).map((u: string) => at(m, u));
  if (Array.isArray(x.urls)) x.urls = urls(x.urls);
  if (Array.isArray(x.images)) x.images = urls(x.images);
  if (x.pics && typeof x.pics === "object") {
    const keep: Record<string, string> = {};
    for (const [k, v] of Object.entries(x.pics)) { const u = urls([v]); if (u.length) keep[k] = u[0]; }
    x.pics = keep;
  }
  if (x.item && typeof x.item.by_chat === "string" && x.item.by_chat) x.item = { ...x.item, by_chat: pre(x.item.by_chat) };
  return x;
}
