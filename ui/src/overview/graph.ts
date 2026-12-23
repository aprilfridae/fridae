/* Overview 3D graph of projects, chats, experts, saved chats, live steps, and per-project code maps. */
import { store, type Project } from "../store";
import { host } from "../host";
import { xpOld } from "../sidebar/fold";
import { isChat, nameKey } from "../sidebar/model";
import { bornAt, memberOf, splitExpert } from "../sidebar/team";
import { g3, load3d, sharp, stepPaced, watchMotion } from "./load3d";
import { ovMode } from "./mode";
import { api } from "../api";
import { bare, nameOf } from "../remote/route";
import type { Layout, Space } from "../graph3d/index";
import { listen } from "../util";

type Node = { id: string; kind: "project" | "chat" | "expert" | "saved" | "step" | "code"; label: string;
  path?: string; remote?: boolean; lead?: string | null; busy?: boolean; weight?: number; pane?: string; swarm?: string; chat?: string; born?: number; of?: string; newest?: boolean };
const og = { nodes: [] as Node[], index: new Map<string, number>(), links: [] as [string, string][], hover: -1, timer: 0, still: false, sig: "", shape: "", space: null as Space | null, layout: null as Layout | null };
let el: HTMLElement | null = null, starting = false;
const clock = { last: 0, acc: 0 };

export function stats() {
  const sp = og.space, L = og.layout;
  return {
    frames: sp?.frames || 0, drawn: sp?.drawn || 0, waiting: !!sp?.waiting, timer: !!og.timer, asleep: L ? L.asleep : true,
    mine: !!sp?.mine, ready: !!sp, mode: ovMode.get(),
    zoom: sp ? +(1000 / Math.max(1, sp.camera.position.distanceTo(sp.controls.target))).toFixed(3) : 1,
    nodes: og.nodes.map((n, i) => ({ id: n.id, kind: n.kind, label: n.label, busy: !!n.busy, swarm: n.swarm || "", ...(sp ? sp.screen(i) : { x: 0, y: 0 }) })),
  };
}
const seen = () => !!el && store.get().nav.view === "all" && ovMode.get() === "chats" && !document.hidden;
watchMotion((v) => { og.still = v; og.space?.need(); });

type CodeMap = { files: { id: string; label: string; kind?: string }[]; links: [string, string, number, string][]; at: number; building: boolean };
const maps = new Map<string, CodeMap>(), asking = new Set<string>(), CODE_MAX = 80;
function askMaps() {
  const now = Date.now();
  for (const p of store.get().projects) {
    const m = maps.get(p.path);
    if (!p.path || asking.has(p.path) || (m && now - m.at < (m.building ? 4000 : 60000))) continue;
    asking.add(p.path);
    const done = (v: any) => { maps.set(p.path, { files: v?.files || [], links: v?.links || [], at: Date.now(), building: !!v?.building }); asking.delete(p.path); };
    api("/api/codemap?path=" + encodeURIComponent(p.path)).then(done, () => done(null));
  }
}

function wanted() {
  const s = store.get(), chats = s.chats, current = s.nav.chat, saved = s.saved.chats || [], byId = new Map(chats.map((p) => [p.id, p]));
  const want = new Map<string, any>(), links: [string, string][] = [], alias = new Map<string, string>(), leadOf = new Map<string, string>();
  const as = (id: string) => alias.get(id) || id;
  const add = (id: string, kind: string, label: string, extra?: any) => { if (!alias.has(id)) want.set(id, { id, kind, label, ...(extra || {}) }); };
  const link = (a: string, b: string) => { a = as(a); b = as(b); if (a !== b && want.has(a) && want.has(b)) links.push([a, b]); };
  const xpShown = (id: string, parent: string, busy: boolean) => !parent || busy || id === current || xpOld.has(parent);
  const open = chats.filter((p) => (p.started || p.busy) && (!p.helper || xpShown(p.id, p.parent || p.id, p.busy)));
  const openIds = new Set(open.map((p) => p.id)), openBareIds = new Set(chats.map((p) => bare(p.id))), seenSavedBare = new Set<string>();
  const savedChats = saved.filter((c: any) => {
    if (byId.has(c.id) || !xpShown(c.id, c.parent, false)) return false;
    const raw = bare(c.id); if (openBareIds.has(raw) || seenSavedBare.has(raw)) return false;
    seenSavedBare.add(raw); return true;
  }).slice(0, 60);
  const first = new Map<string, Project>(), home = new Map<string, string>();
  for (const x of s.projects) { const n = nameKey(x), f = first.get(n); if (!f || (f.machine && !x.machine)) first.set(n, x); }
  for (const x of s.projects) home.set(x.path, first.get(nameKey(x))!.path);
  const pk = (path: string) => "proj:" + (home.get(path) ?? path), stars = [...first.values()];
  for (const x of s.projects) {
    const run = (s.review[x.path] as any)?.run?.lead;
    const cands = open.filter((p) => !p.helper && p.project === x.path).map((p) => ({ id: p.id, name: p.name, at: bornAt(p.id) }))
      .concat(savedChats.filter((c: any) => !c.parent && (c.project || "") === x.path).map((c: any) => ({ id: c.id, name: c.name, at: bornAt(c.id) })));
    const lead = cands.find((c) => c.id === run) || cands.filter((c) => /^lead\b/i.test(c.name || "")).sort((a, b) => b.at - a.at)[0];
    if (!lead) continue;
    leadOf.set(x.path, lead.id); alias.set("chat:" + lead.id, pk(x.path)); alias.set("saved:" + lead.id, pk(x.path));
  }
  const steps = (id: string) => s.steps[id]?.n || 0;
  for (const x of stars) {
    const copies = s.projects.filter((y) => home.get(y.path) === x.path).map((y) => y.path);
    const lid = leadOf.get(x.path) || copies.map((c) => leadOf.get(c)).find(Boolean), lp = lid && byId.get(lid);
    add("proj:" + x.path, "project", x.name, { path: x.path, lead: lid || null, busy: open.some((p) => p.busy && copies.includes(p.project || "")), weight: lp ? Math.min(6, steps(lp.id) / 3) : 0 });
  }
  const loose = open.filter((p) => isChat(p) && !p.own);
  for (const k of new Set(loose.map((p) => p.project || ""))) {
    const m = k.endsWith("~") ? k.slice(0, -1) : "";
    add("proj:" + k, "project", m ? "No project on " + nameOf(m) : "No project", { path: k, busy: loose.some((p) => p.busy && (p.project || "") === k) });
  }
  for (const p of open) {
    const label = p.helper ? splitExpert(p.name, p.expert)[0] : p.name, m = p.helper && memberOf(s.teams, p.id);
    add("chat:" + p.id, p.helper ? "expert" : "chat", label, { pane: p.id, busy: !!p.busy, swarm: m?.status || "", weight: Math.min(p.helper ? 4 : 8, steps(p.id) / 3) });
  }
  for (const c of savedChats) add("saved:" + c.id, "saved", c.name, { chat: c.id, weight: Math.min(6, (c.messages || 1) / 2) });
  for (const p of open) {
    link(p.helper && want.has(as("chat:" + p.parent)) ? "chat:" + p.parent : pk(p.project || ""), "chat:" + p.id);
    if (p.busy) (s.steps[p.id]?.recent || []).filter((r) => Date.now() - r.t < 45000).forEach((r, i, all) => {
      const id = `step:${p.id}:${r.t}`; add(id, "step", r.label, { born: r.t, of: as("chat:" + p.id), newest: i === all.length - 1 }); links.push([as("chat:" + p.id), id]);
    });
  }
  for (const c of savedChats) {
    link(c.parent && (openIds.has(c.parent) || want.has(as("saved:" + c.parent))) ? (openIds.has(c.parent) ? "chat:" : "saved:") + c.parent : pk(c.project || ""), "saved:" + c.id);
  }
  for (const x of stars) {
    const m = maps.get(x.path), pid = "proj:" + x.path;
    if (!m || !want.has(pid) || !m.files.length) continue;
    const files = m.files.filter((f) => f.kind !== "remote").slice(0, CODE_MAX).concat(m.files.filter((f) => f.kind === "remote"));
    const id = (f: string) => `code:${x.path}:${f}`, keep = new Set(files.map((f) => f.id));
    for (const f of files) add(id(f.id), "code", f.kind === "remote" ? f.label + " (remote)" : f.label, { of: pid, remote: f.kind === "remote" });
    const root = new Map(files.map((f) => [f.id, f.id])), find = (a: string): string => { let r = a; while (root.get(r) !== r) r = root.get(r)!; root.set(a, r); return r; };
    for (const [a, b] of m.links) if (keep.has(a) && keep.has(b)) { link(id(a), id(b)); root.set(find(a), find(b)); }
    const hung = new Set<string>();
    for (const f of files) { const r = find(f.id); if (!hung.has(r)) { hung.add(r); link(pid, id(f.id)); } }
  }
  const hangs = (id: string) => id.startsWith("saved:") || id.startsWith("chat:") || id.startsWith("step:");
  for (let left = true; left; ) {
    left = false;
    for (const id of [...want.keys()]) if (hangs(id) && !links.some((l) => l[1] === id && want.has(l[0]))) { want.delete(id); left = true; }
  }
  return { want, links: links.filter((l) => want.has(l[0]) && want.has(l[1])) };
}

function sync(): false | "look" | "layout" {
  const { want, links } = wanted();
  const linkSig = links.map((l) => `${l[0]}>${l[1]}`).join("\n");
  const sig = [...want.values()].map((n) => `${n.id}|${n.label}|${n.busy ? 1 : 0}|${n.newest ? 1 : 0}|${(n.weight || 0).toFixed(1)}|${n.swarm || ""}`).join("\n") + "\n" + linkSig;
  if (sig === og.sig) return false;
  og.sig = sig;
  const shape = [...want.keys()].join("\n") + "\n" + linkSig, kind = shape === og.shape ? "look" : "layout";
  og.shape = shape;
  if (kind === "look") og.nodes.forEach((n) => Object.assign(n, want.get(n.id)));
  else place([...want.values()], links);
  const all = og.nodes, plural = (k: string, w: string) => { const n = all.filter((x) => x.kind === k).length; return `${n} ${w}${n === 1 ? "" : "s"}`; };
  const busy = all.filter((n) => n.busy && n.kind !== "project").map((n) => n.label);
  el?.setAttribute("aria-label", `Graph: ${[plural("project", "project"), plural("chat", "open chat"), plural("expert", "expert"), plural("saved", "saved chat"), plural("code", "code file")].join(", ")}. ${busy.length ? "Working now: " + busy.slice(0, 8).join(", ") + "." : "Nothing is working."}`);
  return kind;
}

const REST = { step: 46, saved: 84, expert: 70, chat: 140, project: 140, code: 30 };
const MASS = { step: 1, saved: 1, expert: 1, chat: 1, project: 1, code: 0.15 };
const SIZE = { project: 70, chat: 24, expert: 16, saved: 13, step: 9, code: 8 };

function place(nodes: Node[], links: [string, string][]) {
  const was = new Map<string, [number, number, number]>(), L = og.layout;
  if (L) og.nodes.forEach((n, i) => { if (i < L.n) was.set(n.id, [L.pos[i * 3], L.pos[i * 3 + 1], L.pos[i * 3 + 2]]); });
  og.nodes = nodes; og.index = new Map(nodes.map((n, i) => [n.id, i])); og.links = links; og.hover = -1;
  if (!L || !og.space) return;
  const tie = new Map<string, string>(); for (const [a, b] of links) { if (!tie.has(b)) tie.set(b, a); if (!tie.has(a)) tie.set(a, b); }
  const flat: number[] = []; for (const [a, b] of links) flat.push(og.index.get(a)!, og.index.get(b)!);
  const projs = new Map<string, number>(); nodes.forEach((n) => { if (n.kind === "project") projs.set(n.id, projs.size); });
  const groups = nodes.map((n) => (n.kind === "project" ? projs.get(n.id)! : n.kind === "code" ? projs.get(n.of!) ?? -1 : -1));
  L.set(nodes.length, (i, at) => {
    const old = was.get(nodes[i].id); if (old) { at.set(old); return; }
    const near = was.get(tie.get(nodes[i].id) || ""), d = near ? 40 : 120 + Math.random() * 80, u = Math.random() * 2 - 1, a = Math.random() * 6.283, s = Math.sqrt(1 - u * u);
    at[0] = (near ? near[0] : 0) + Math.cos(a) * s * d; at[1] = (near ? near[1] : 0) + u * d; at[2] = (near ? near[2] : 0) + Math.sin(a) * s * d;
  }, flat, (k) => (nodes[flat[k * 2]].kind === "project" && nodes[flat[k * 2 + 1]].kind === "code" ? 80 : REST[nodes[flat[k * 2 + 1]].kind] || 140), groups, nodes.map((n) => MASS[n.kind]));
  og.space.setNodes(L.pos, nodes.length); og.space.setLinks(flat); look();
}

function projectOf(i: number, up: Map<number, number>) {
  let at = i, guard = 0;
  while (og.nodes[at] && og.nodes[at].kind !== "project" && up.has(at) && guard++ < 8) at = up.get(at)!;
  return og.nodes[at]?.kind === "project" ? at : -1;
}

function look() {
  const sp = og.space; if (!sp || !g3) return;
  const nodes = og.nodes, projs = nodes.map((n, i) => (n.kind === "project" ? i : -1)).filter((i) => i >= 0);
  const accent = g3.accentColor(), ink = g3.inkColor(), up = new Map<number, number>();
  for (const [a, b] of og.links) up.set(og.index.get(b)!, og.index.get(a)!);
  const near = new Set<number>();
  if (og.hover >= 0) { near.add(og.hover); for (const [a, b] of og.links) { const ia = og.index.get(a)!, ib = og.index.get(b)!; if (ia === og.hover) near.add(ib); if (ib === og.hover) near.add(ia); } }
  const placeIdx = new Map(projs.map((p, k) => [p, k])), group = new Int32Array(nodes.length).fill(-1);
  nodes.forEach((n, i) => {
    const p = n.kind === "step" ? -1 : n.kind === "code" ? (og.index.get(n.of!) ?? -1) : projectOf(i, up), c = p >= 0 ? accent : ink;
    if (p >= 0) group[i] = placeIdx.get(p)!;
    const pale = n.kind === "expert" ? 0.3 : 0;
    sp.col[i * 3] = c[0] + (1 - c[0]) * pale; sp.col[i * 3 + 1] = c[1] + (1 - c[1]) * pale; sp.col[i * 3 + 2] = c[2] + (1 - c[2]) * pale;
    sp.size[i] = SIZE[n.kind] + (n.remote ? 3 : 0) + (n.weight || 0) * (n.kind === "project" ? 2 : 1.4);
    const shade = (n.kind === "code" ? (n.remote ? 0.8 : 0.6) : n.kind === "saved" ? 0.32 : n.kind === "step" ? 0.6 : n.busy ? 1 : n.kind === "project" ? 0.8 : 0.72) * (n.swarm === "parked" && !n.busy ? 0.45 : 1);
    sp.alpha[i] = shade * (og.hover < 0 || near.has(i) ? 1 : 0.18);
    sp.fx[i * 2] = n.busy ? 1 : 0; sp.fx[i * 2 + 1] = n.swarm === "verifying" ? 1 : 0;
  });
  sp.setClouds(group, projs.map(() => accent));
  const hc = og.hover >= 0 ? [sp.col[og.hover * 3], sp.col[og.hover * 3 + 1], sp.col[og.hover * 3 + 2]] : ink;
  og.links.forEach(([a, b], e) => {
    const ia = og.index.get(a)!, ib = og.index.get(b)!, on = og.hover >= 0 && near.has(ia) && near.has(ib);
    const al = on ? 0.6 : og.hover >= 0 ? 0.03 : nodes[ib].kind === "code" ? 0.05 : nodes[ia].busy || nodes[ib].busy ? 0.22 : 0.1, c = on ? hc : ink;
    for (let end = 0; end < 2; end++) { const o = e * 8 + end * 4; sp.lcol[o] = c[0]; sp.lcol[o + 1] = c[1]; sp.lcol[o + 2] = c[2]; sp.lcol[o + 3] = al; }
  });
  const short = (t: string) => (t.length > 30 ? t.slice(0, 29) + "…" : t);
  const labels = projs.filter((i) => i !== og.hover).map((i) => ({ i, text: short(nodes[i].label), cls: "proj", rank: 1 }));
  if (og.hover >= 0) {
    const fromProj = nodes[og.hover].kind === "project";
    labels.push({ i: og.hover, text: short(nodes[og.hover].label), cls: "hover" + (fromProj ? " proj" : ""), rank: 0 });
    for (const i of near) if (i !== og.hover && nodes[i].kind !== "project" && !(fromProj && nodes[i].kind === "code")) labels.push({ i, text: short(nodes[i].label), cls: "near", rank: 3 });
  }
  sp.setLabels(labels); sp.looked();
}

function start() {
  if (starting || og.space || !el) return;
  starting = true;
  const failed = () => { starting = false; og.space = null; og.layout = null; el?.classList.add("g3-failed"); };
  load3d().then((m) => {
    starting = false;
    const where = el; if (!where || og.space) return;
    try {
      og.layout = new m.Layout({ charge: 2600, center: 0.0009, linkK: 0.012, groupK: 0.02, damping: 0.86, hot: 120, cool: 0.985 });
      og.space = new m.Space(where, {
        seen, still: () => og.still, density: sharp, step: (now) => stepPaced(og.layout, og.still, now, clock),
        pulsing: () => og.nodes.some((n) => n.busy), hover: (i) => { og.hover = i; look(); },
        pick: (i) => {
          const n = og.nodes[i]; if (!n) return;
          if (n.kind === "project") { if (n.lead) host.openChatById(n.lead); else if (n.path) host.openWaiting(n.path); else host.showProject(n.path || "", "chat"); }
          else if (n.kind === "chat" || n.kind === "expert") host.openChatById(n.pane!);
          else if (n.kind === "saved") host.openChatById(n.chat!);
        },
      });
    } catch { failed(); return; }
    where.classList.remove("g3-failed");
    place(og.nodes, og.links); og.layout.restart(); watch();
  }, failed);
}

export function tick() {
  if (!seen()) return;
  askMaps();
  const code = og.nodes.filter((n) => n.kind === "code").length, changed = sync();
  if (changed === "layout") { if (og.nodes.filter((n) => n.kind === "code").length > code + 4) og.layout?.restart(); else og.layout?.wake(); og.space?.need(); }
  else if (changed) look();
}
export function watch() {
  if (!seen()) { og.space?.sleep(); clearInterval(og.timer); og.timer = 0; return; }
  if (!og.space) start();
  askMaps();
  const first = !og.nodes.length, changed = sync();
  if (changed === "layout") { if (first) og.layout?.restart(); else og.layout?.wake(); } else if (changed) look();
  og.space?.need();
  if (!og.timer) og.timer = setInterval(tick, 900) as unknown as number;
}
export function attach(where: HTMLElement) {
  el = where;
  const off: (() => void)[] = [];
  off.push(listen(document, "visibilitychange", watch), listen(window, "themechange", look)); watch();
  return () => {
    off.forEach((f) => f()); clearInterval(og.timer); og.timer = 0;
    og.space?.dispose(); og.space = null; og.layout = null; el = null;
    og.nodes = []; og.index = new Map(); og.links = []; og.sig = ""; og.shape = ""; og.hover = -1;
  };
}
