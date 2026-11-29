/* Overview's graph, in 3D: each project a big dot in its colour, its chats around it, each expert tied to
   the Lead that started it, saved chats dim, and the last few steps of anything that is working. Drag turns the
   camera round it, the wheel brings it nearer, a double-click fits it all in view; a press on a point opens it.
   The 3D code (Three.js, ui/src/graph3d) is fetched the first time the graph opens (load3d.ts).
   It is drawn only while something changes and only while it can be seen: the nodes still finding their place, the
   camera moving or easing to fit, or a working chat pulsing. Settled and with nothing at work, no frame is asked for
   at all; a look at what there is to draw every 900 ms (`tick`) and the pointer wake it again. With Overview not in
   front, showing the Knowledge map, or the window hidden, no frame is asked for and the look every 900 ms stops
   (`seen`). The layout cools as it goes: at full strength for two seconds after it starts, then easing off, so it
   always comes to rest instead of drifting for ever. Nothing turns by itself. */
import { store } from "../store";
import { host } from "../host";
import { cssZoom } from "../util";
import { XP_IDLE, pageStart, xpOld, xpWhen } from "../sidebar/fold";
import { isChat } from "../sidebar/model";
import { bornAt, memberOf, splitExpert } from "../sidebar/team";
import { g3, load3d } from "./load3d";
import { ovMode } from "./mode";
import type { Layout, Space } from "../graph3d/index";

type Node = { id: string; kind: "project" | "chat" | "expert" | "saved" | "step"; label: string;
  path?: string; lead?: string | null; busy?: boolean; weight?: number; pane?: string; swarm?: string; chat?: string; born?: number; of?: string; newest?: boolean };
const og = { nodes: [] as Node[], index: new Map<string, number>(), links: [] as [string, string][], hover: -1, timer: 0, still: false, sig: "", shape: "",
  space: null as Space | null, layout: null as Layout | null };
let el: HTMLElement | null = null;

/* What a check may look at: how many frames were asked for and drawn, whether one is waiting, and each node with
   where it is in the window. */
export function stats() {
  const sp = og.space, L = og.layout;
  return { frames: sp ? sp.frames : 0, drawn: sp ? sp.drawn : 0, waiting: !!(sp && sp.raf), timer: !!og.timer, asleep: L ? L.asleep : true, mine: sp ? sp.mine : false,
    ready: !!sp, mode: ovMode.get(),
    zoom: sp ? +(1000 / Math.max(1, sp.camera.position.distanceTo(sp.controls.target))).toFixed(3) : 1,
    nodes: og.nodes.map((n, i) => { const at = sp ? sp.screen(i) : { x: 0, y: 0 }; return { id: n.id, kind: n.kind, label: n.label, busy: !!n.busy, swarm: n.swarm || "", x: at.x, y: at.y }; }) };
}
/* Overview is in front showing the chats, and the window can be seen: only then is anything drawn or looked for */
const seen = () => !!el && store.get().nav.view === "all" && ovMode.get() === "chats" && !document.hidden;
/* less motion: nothing drifts or pulses. The nodes are put straight where they come to rest, and a working chat is
   bright and still. */
{ const m = window.matchMedia("(prefers-reduced-motion: reduce)"); og.still = m.matches; m.addEventListener("change", () => { og.still = m.matches; og.space?.need(); }); }

function wanted() {
  const s = store.get(), chats = s.chats, current = s.nav.chat, saved = s.saved.chats || [], byId = new Map(chats.map((p) => [p.id, p]));
  const want = new Map<string, any>(), links: [string, string][] = [];
  /* A project's Lead is the project itself in the graph: one node, drawn as a big dot, that opens the Lead's chat. The
     Lead is the chat leading the project's run, else its newest chat named "Lead: ...". `alias` sends the Lead's own
     node, and every tie to it, to the project's. */
  const alias = new Map<string, string>(), leadOf = new Map<string, string>();
  const as = (id: string) => alias.get(id) || id;
  const add = (id: string, kind: string, label: string, extra?: any) => { if (alias.has(id)) return; want.set(id, Object.assign({ id, kind, label }, extra || {})); };
  const link = (a: string, b: string) => { a = as(a); b = as(b); if (a !== b && want.has(a) && want.has(b)) links.push([a, b]); };
  /* an expert idle for longer than XP_IDLE is left out, as in the side list, unless the side list shows its chat's
     earlier experts */
  const now = Date.now();
  const xpShown = (id: string, parent: string, busy: boolean, when: number) => !parent || busy || id === current || now - when < XP_IDLE || xpOld.has(parent);
  const open = chats.filter((p) => (p.started || p.busy) && (!p.helper || xpShown(p.id, p.parent || p.id, p.busy, xpWhen.get(p.id) || p.when || (p.replay ? 0 : pageStart))));
  const openIds = new Set(open.map((p) => p.id));
  const savedChats = saved.filter((c: any) => !byId.has(c.id) && xpShown(c.id, c.parent, false, xpWhen.get(c.id) || (c.updated || 0) * 1000)).slice(0, 60);
  const isLeadName = (name: string) => /^lead\b/i.test(name || "");
  for (const x of s.projects) {
    const r: any = s.review[x.path], run = r && r.run && r.run.lead;
    const cands = open.filter((p) => !p.helper && p.project === x.path).map((p) => ({ id: p.id, name: p.name, at: bornAt(p.id) }))
      .concat(savedChats.filter((c: any) => !c.parent && (c.project || "") === x.path).map((c: any) => ({ id: c.id, name: c.name, at: bornAt(c.id) })));
    const lead = cands.find((c) => c.id === run) || cands.filter((c) => isLeadName(c.name)).sort((a, b) => b.at - a.at)[0];
    if (!lead) continue;
    leadOf.set(x.path, lead.id);
    alias.set("chat:" + lead.id, "proj:" + x.path); alias.set("saved:" + lead.id, "proj:" + x.path);
  }
  const steps = (id: string) => (s.steps[id] ? s.steps[id].n : 0);
  for (const x of s.projects) {
    const lid = leadOf.get(x.path), lp = lid && byId.get(lid);
    add("proj:" + x.path, "project", x.name, { path: x.path, lead: lid || null, busy: open.some((p) => p.busy && p.project === x.path), weight: lp ? Math.min(6, steps(lp.id) / 3) : 0 });
  }
  if (open.some((p) => isChat(p) && !p.own)) add("proj:", "project", "No project", { path: "", busy: open.some((p) => p.busy && isChat(p) && !p.own) });
  for (const p of open) {
    const label = p.helper ? splitExpert(p.name, p.expert)[0] : p.name, m = p.helper && memberOf(s.teams, p.id);
    /* a member of a team's run: `swarm` is its state there (parked is drawn dimmer, being checked with a ring) */
    add("chat:" + p.id, p.helper ? "expert" : "chat", label, { pane: p.id, busy: !!p.busy, swarm: (m && m.status) || "", weight: Math.min(p.helper ? 4 : 8, steps(p.id) / 3) });
  }
  for (const c of savedChats) add("saved:" + c.id, "saved", c.name, { chat: c.id, weight: Math.min(6, (c.messages || 1) / 2) });
  for (const p of open) {
    if (p.helper && want.has(as("chat:" + p.parent))) link("chat:" + p.parent, "chat:" + p.id);
    else link("proj:" + p.project, "chat:" + p.id);
    if (p.busy) ((s.steps[p.id] || { recent: [] }).recent || []).filter((r) => Date.now() - r.t < 45000).forEach((r, i, all) => { const id = "step:" + p.id + ":" + r.t; add(id, "step", r.label, { born: r.t, of: as("chat:" + p.id), newest: i === all.length - 1 }); links.push([as("chat:" + p.id), id]); });
  }
  for (const c of savedChats) {
    if (c.parent && (openIds.has(c.parent) || want.has(as("saved:" + c.parent)))) link(openIds.has(c.parent) ? "chat:" + c.parent : "saved:" + c.parent, "saved:" + c.id);
    else link("proj:" + (c.project || ""), "saved:" + c.id);
  }
  /* a saved chat of no project, with no square to hang from, is left out */
  for (const id of [...want.keys()]) if (id.startsWith("saved:") && !links.some((l) => l[1] === id)) want.delete(id);
  return { want, links };
}
/* Bring the nodes into line with what there is to show. Says what changed: "layout" when a project, a chat or a tie
   between them came or went (the nodes must find their places again), "look" when only what is drawn did (a step
   taken, a chat starting or stopping work, a name), false when nothing did. */
function sync(): false | "look" | "layout" {
  const { want, links } = wanted();
  const sig = [...want.values()].map((n) => n.id + "|" + n.label + "|" + (n.busy ? 1 : 0) + "|" + (n.newest ? 1 : 0) + "|" + (n.weight || 0).toFixed(1) + "|" + (n.swarm || "")).join("\n") + "\n" + links.map((l) => l[0] + ">" + l[1]).join("\n");
  if (sig === og.sig) return false;
  og.sig = sig;
  const shape = [...want.keys()].join("\n") + "\n" + links.map((l) => l[0] + ">" + l[1]).join("\n");
  const kind = shape === og.shape ? "look" : "layout"; og.shape = shape;
  if (kind === "look") og.nodes.forEach((n, i) => Object.assign(n, want.get(n.id)));
  else { place([...want.values()], links); }
  /* the same picture in words, for a reader who cannot see it */
  const all = og.nodes, count = (k: string) => all.filter((n) => n.kind === k).length, plural = (n: number, w: string) => n + " " + w + (n === 1 ? "" : "s");
  const busy = all.filter((n) => n.busy && n.kind !== "project").map((n) => n.label);
  if (el) el.setAttribute("aria-label", "Graph: " + [plural(count("project"), "project"), plural(count("chat"), "open chat"), plural(count("expert"), "expert"), plural(count("saved"), "saved chat")].join(", ") + ". " + (busy.length ? "Working now: " + busy.slice(0, 8).join(", ") + "." : "Nothing is working."));
  return kind;
}
/* how far a tie holds two nodes apart */
const REST = { step: 46, saved: 84, expert: 70, chat: 140, project: 140 };
/* The nodes and ties from now on, for the layout and the drawing. A node already there keeps its place; a new one
   appears beside what it is tied to, so the picture grows instead of jumping. */
function place(nodes: Node[], links: [string, string][]) {
  const was = new Map<string, [number, number, number]>(), L = og.layout;
  if (L) og.nodes.forEach((n, i) => { if (i < L.n) was.set(n.id, [L.pos[i * 3], L.pos[i * 3 + 1], L.pos[i * 3 + 2]]); });
  og.nodes = nodes; og.index = new Map(nodes.map((n, i) => [n.id, i])); og.links = links; og.hover = -1;
  if (!L || !og.space) return;
  const tie = new Map<string, string>(); for (const [a, b] of links) { if (!tie.has(b)) tie.set(b, a); if (!tie.has(a)) tie.set(a, b); }
  const flat: number[] = []; for (const [a, b] of links) flat.push(og.index.get(a)!, og.index.get(b)!);
  L.set(nodes.length, (i, at) => {
    const n = nodes[i], old = was.get(n.id);
    if (old) { at[0] = old[0]; at[1] = old[1]; at[2] = old[2]; return; }
    const near = was.get(tie.get(n.id) || ""), d = near ? 40 : 120 + Math.random() * 80, u = Math.random() * 2 - 1, a = Math.random() * 6.283, s = Math.sqrt(1 - u * u);
    at[0] = (near ? near[0] : 0) + Math.cos(a) * s * d; at[1] = (near ? near[1] : 0) + u * d; at[2] = (near ? near[2] : 0) + Math.sin(a) * s * d;
  }, flat, (k) => REST[nodes[flat[k * 2 + 1]].kind] || 140);
  og.space.setNodes(L.pos, nodes.length); og.space.setLinks(flat);
  look();
}
/* the project a node hangs from (its chats, experts and steps wear its colour), or -1; `up`: each node's parent */
function projectOf(i: number, up: Map<number, number>) {
  let at = i, guard = 0;
  while (og.nodes[at] && og.nodes[at].kind !== "project" && up.has(at) && guard++ < 8) at = up.get(at)!;
  return og.nodes[at] && og.nodes[at].kind === "project" ? at : -1;
}
const SIZE = { project: 70, chat: 24, expert: 16, saved: 13, step: 9 };
/* What each node looks like now: its colour, size and brightness, whether it pulses (working) or wears a ring (its
   work is being checked), and the names. The node under the pointer and its neighbours stay
   bright while the rest dim. */
function look() {
  const sp = og.space; if (!sp || !g3) return;
  const nodes = og.nodes, projs = nodes.map((n, i) => (n.kind === "project" ? i : -1)).filter((i) => i >= 0);
  /* each project's colour, by its place in the list, from the same few calm colours as the Knowledge map */
  const colourOf = new Map(projs.map((p, k) => [p, g3!.groupColor(k)])), ink = g3.inkColor();
  const up = new Map<number, number>(); for (const [a, b] of og.links) up.set(og.index.get(b)!, og.index.get(a)!);
  const near = new Set<number>();
  if (og.hover >= 0) { near.add(og.hover); for (const [a, b] of og.links) { const ia = og.index.get(a)!, ib = og.index.get(b)!; if (ia === og.hover) near.add(ib); if (ib === og.hover) near.add(ia); } }
  const lit = (i: number) => og.hover < 0 || near.has(i);
  /* a nebula round each project and what hangs from it, in its colour (dark theme) */
  const place = new Map(projs.map((p, k) => [p, k])), group = new Int32Array(nodes.length).fill(-1);
  nodes.forEach((n, i) => {
    const p = n.kind === "step" ? -1 : projectOf(i, up), c = (p >= 0 && colourOf.get(p)) || ink;
    if (p >= 0) group[i] = place.get(p)!;
    const pale = n.kind === "expert" ? 0.3 : 0;   /* an expert is a paler shade of its project's colour */
    sp.col[i * 3] = c[0] + (1 - c[0]) * pale; sp.col[i * 3 + 1] = c[1] + (1 - c[1]) * pale; sp.col[i * 3 + 2] = c[2] + (1 - c[2]) * pale;
    sp.size[i] = SIZE[n.kind] + (n.weight || 0) * (n.kind === "project" ? 2 : 1.4);
    const parked = n.swarm === "parked" && !n.busy;   /* a parked member rests: drawn dimmer */
    const shade = (n.kind === "saved" ? 0.32 : n.kind === "step" ? 0.6 : n.busy ? 1 : n.kind === "project" ? 0.8 : 0.72) * (parked ? 0.45 : 1);
    sp.alpha[i] = shade * (lit(i) ? 1 : 0.18);
    sp.fx[i * 2] = n.busy ? 1 : 0; sp.fx[i * 2 + 1] = n.swarm === "verifying" ? 1 : 0;
  });
  sp.setClouds(group, projs.map((p) => colourOf.get(p)!));
  /* the ties in one quiet tone; those of the node under the pointer in its colour */
  const hc = og.hover >= 0 ? [sp.col[og.hover * 3], sp.col[og.hover * 3 + 1], sp.col[og.hover * 3 + 2]] : ink;
  og.links.forEach(([a, b], e) => {
    const ia = og.index.get(a)!, ib = og.index.get(b)!, on = og.hover >= 0 && near.has(ia) && near.has(ib);
    const al = on ? 0.6 : og.hover >= 0 ? 0.03 : nodes[ia].busy || nodes[ib].busy ? 0.22 : 0.1, c = on ? hc : ink;
    for (let end = 0; end < 2; end++) { const o = e * 8 + end * 4; sp.lcol[o] = c[0]; sp.lcol[o + 1] = c[1]; sp.lcol[o + 2] = c[2]; sp.lcol[o + 3] = al; }
  });
  /* names: always for a project; for the node under the pointer and, around it, its neighbours */
  const short = (t: string) => (t.length > 30 ? t.slice(0, 29) + "…" : t);
  const labels = projs.map((i) => ({ i, text: short(nodes[i].label), cls: "proj", rank: 1 }));
  if (og.hover >= 0) {
    labels.push({ i: og.hover, text: short(nodes[og.hover].label), cls: "hover" + (nodes[og.hover].kind === "project" ? " proj" : ""), rank: 0 });
    for (const i of near) if (i !== og.hover && nodes[i].kind !== "project") labels.push({ i, text: short(nodes[i].label), cls: "near", rank: 3 });
  }
  sp.setLabels(labels.filter((l, k) => !(l.cls === "proj" && l.i === og.hover)));
  sp.looked();
}
/* canvas px per page px: the display's density, times the text size (engines differ on whether the density already
   counts a web view's zoom, so it is counted again, up to 3: drawn finer than the screen at worst, never blurred) */
function sharp() {
  const density = window.devicePixelRatio || 1, scale = store.get().scale, z = (scale > 0 ? scale : 100) / 100;
  return cssZoom() !== 1 ? density * cssZoom() : Math.min(3, Math.max(density, density * z));
}
/* one frame's worth of layout: 1 while it moves, 0 at rest. With less motion it goes straight to rest before
   anything is drawn (2: not yet). */
function step(): number {
  const L = og.layout; if (!L || L.asleep) return 0;
  if (og.still) { const t0 = performance.now(); while (L.step() && performance.now() - t0 < 12); return L.asleep ? 1 : 2; }
  return L.step() ? 1 : 0;
}
/* the 3D view, once its code is here, in the graph's place as it is then (Overview may have switched away and back
   while the code came); its code is fetched the first time the graph is in front. A load that failed, or a window
   that could not draw in 3D, is tried again the next time the graph comes to the front. */
let starting = false;
function start() {
  if (starting || og.space || !el) return;
  starting = true;
  const failed = () => { starting = false; og.space = null; og.layout = null; el?.classList.add("g3-failed"); };
  load3d().then((m) => {
    starting = false;
    const host = el;
    if (!host || og.space) return;
    try {
      og.layout = new m.Layout({ charge: 2600, center: 0.0009, linkK: 0.012, groupK: 0, damping: 0.86, hot: 120, cool: 0.985 });
      og.space = new m.Space(host, {
        seen, still: () => og.still, density: sharp, step, pulsing: () => og.nodes.some((n) => n.busy),
        pick: open, hover: (i) => { og.hover = i; look(); },
      });
    } catch (e) { failed(); return; }
    host.classList.remove("g3-failed");
    place(og.nodes, og.links); og.layout.restart();
    watch();
  }, failed);
}
/* a press on a node: a project opens its Lead's chat, or with no Lead the chat holding what waits for the user; a chat opens in Chat, an
   expert too, and a saved chat is opened first */
function open(i: number) {
  const n = og.nodes[i]; if (!n) return;
  if (n.kind === "project") { if (n.lead) host.openChatById(n.lead); else if (n.path) host.openWaiting(n.path); else host.showProject(n.path || "", "chat"); }
  else if (n.kind === "chat" || n.kind === "expert") host.openChatById(n.pane!);
  else if (n.kind === "saved") host.openChatById(n.chat!);
}
/* is there something else to show? Every 900 ms while it can be seen, and whenever the store says something changed */
export function tick() {
  if (!seen()) return;
  const changed = sync();
  if (changed === "layout") { og.layout?.wake(); og.space?.need(); }
  else if (changed) look();
}
/* Overview came to the front, or the window came back: the first time, the layout starts from scratch at full
   strength; coming back to it, only what changed stirs it. Out of sight, nothing runs at all. */
export function watch() {
  if (!seen()) { og.space?.sleep(); clearInterval(og.timer); og.timer = 0; return; }
  if (!og.space) start();
  const first = !og.nodes.length, changed = sync();
  if (changed === "layout") { if (first) og.layout?.restart(); else og.layout?.wake(); } else if (changed) look();
  og.space?.need();
  if (!og.timer) og.timer = setInterval(tick, 900) as unknown as number;
}
/* the graph is drawn in this element from now on; what comes back lets go of it (and of everything the 3D view made) */
export function attach(where: HTMLElement) {
  el = where;
  const off: (() => void)[] = [];
  const on = (t: EventTarget, name: string, f: () => void) => { t.addEventListener(name, f); off.push(() => t.removeEventListener(name, f)); };
  /* the window was hidden or shown again; the colours changed */
  on(document, "visibilitychange", watch);
  on(window, "themechange", look);
  watch();
  return () => {
    off.forEach((f) => f()); clearInterval(og.timer); og.timer = 0;
    og.space?.dispose(); og.space = null; og.layout = null; el = null;
    og.nodes = []; og.index = new Map(); og.links = []; og.sig = ""; og.shape = ""; og.hover = -1;
  };
}
