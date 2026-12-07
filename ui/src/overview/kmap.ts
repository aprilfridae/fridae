/* The Knowledge map's drawing (Knowledge.tsx is around it): every note and skill the librarian can read a soft point
   in its category's colour, bigger the more notes it links with, and a faint line for each [[link]]. It is a galaxy
   of two levels: each category (the top folder: Roblox, UI and UX, Writing...) is a cluster of its own, well apart
   from the others, and inside it each section (the folder below: a Roblox section, Skills, each game) is a smaller
   cluster of its own. A section only steps its category's colour lighter or darker; a skill is a small diamond.
   Names fade in and out with the camera: from afar only the categories' names; nearer a category, its name gives way
   to its sections' names; nearer still, the titles of the big notes and of the notes near the pointer. A press on a
   category's or a section's name flies there; Escape steps back out (Knowledge.tsx), a double-click shows everything.
   As with the chats' graph, it is drawn only while something changes and while it can be seen, and the layout cools
   and comes to rest. */
import { store } from "../store";
import { cssZoom } from "../util";
import { load3d, type Mod } from "./load3d";
import { ovMode } from "./mode";
import type { Label, Layout, Space } from "../graph3d/index";

/* a note or skill, as GET /api/knowledge-graph gives it: `group` is its category (older servers send only that) */
export type Note = { id: number; title: string; group: string; category?: string; section?: string; sectionKind?: string; kind?: string; shelf: string; path: string;
  /* who made it (the change history's first create: "reviewer", "ai", "user"...; null when it has none), and for a
     skill how often it was loaded and whether it is in use, unused ("stale") or put away ("archived") */
  madeBy?: string | null; uses?: number; state?: string };
/* made by Fridae: the learning reviewer or an AI in a chat */
export const learned = (x: Note) => x.madeBy === "reviewer" || x.madeBy === "ai";
/* the map without the notes that were put away (archived skills are not drawn at all), and for each note the server
   numbered, its number on the map (-1: left out), so the server's link targets still find their notes */
export function shown(g: Graph): { g: Graph; at: Int32Array } {
  const at = new Int32Array(g.notes.length).fill(-1), notes: Note[] = [];
  g.notes.forEach((x, i) => { if (x.state !== "archived") { at[i] = notes.length; notes.push({ ...x, id: notes.length }); } });
  if (notes.length === g.notes.length) return { g, at: at.map((_, i) => i) };
  const links = g.links.filter(([a, b]) => at[a] >= 0 && at[b] >= 0).map(([a, b]) => [at[a], at[b]] as [number, number]);
  return { g: { ...g, notes, links }, at };
}
export type Graph = { notes: Note[]; links: [number, number][]; categories?: string[] };
/* a section of a category: its name ("" for the files lying straight in the category's folder), its kind (section,
   skills, game, top), its category's number, its notes, its lightness step, and its biggest notes */
type Sec = { name: string; kind: string; cat: number; notes: number[]; tone: number; big: number[] };

/* the layout's forces (see layout.ts); a section's cluster comes to about cbrt(CHARGE x its notes' mass / ANCHOR_K) */
const CHARGE = 420, ANCHOR_K = 0.08, SPREAD = 0.95;

/* Where each note came to rest last time (by its file), kept in this window and between runs, so the map opens
   already settled instead of every note flying into place again each time it is shown. A note not seen before
   starts by its section as usual and finds its place while the rest barely move. (`REST_V` changes when the layout's
   rules do, so places worked out by old rules are not used.) */
const REST_KEY = "fridae.kmap.rest", REST_V = 1;
let rest: Map<string, [number, number, number]> | null = null;
function restAt() {
  if (rest) return rest;
  rest = new Map();
  try {
    const j = JSON.parse(localStorage.getItem(REST_KEY) || "null");
    if (j && j.v === REST_V && j.at && typeof j.at === "object")
      for (const k in j.at) { const a = j.at[k]; if (Array.isArray(a) && a.length === 3 && a.every((x: unknown) => typeof x === "number" && isFinite(x))) rest.set(k, a as [number, number, number]); }
  } catch { /* none kept, or this window keeps nothing */ }
  return rest;
}
function keepRest(notes: Note[], pos: Float32Array) {
  const r = restAt(), at: Record<string, number[]> = {};
  notes.forEach((x, i) => { const v: [number, number, number] = [Math.round(pos[i * 3]), Math.round(pos[i * 3 + 1]), Math.round(pos[i * 3 + 2])]; r.set(x.path, v); at[x.path] = v; });
  try { localStorage.setItem(REST_KEY, JSON.stringify({ v: REST_V, at })); } catch { /* too big, or this window keeps nothing: kept for this run only */ }
}

/* The categories' places: the biggest in the middle, the rest evenly round it in a ring tilted towards the camera,
   every other one a little nearer and the next a little further, so each can be seen (and its name read) from the
   start, and turning the map shows them at their depths. The ring is wide enough that no two touch. */
function ring(radii: number[], gap: number) {
  const N = radii.length, at = new Float64Array(N * 3);
  if (N <= 1) return { at };
  const order = radii.map((_, i) => i).sort((a, b) => radii[b] - radii[a]), rest = order.slice(1), n = rest.length;
  let D = radii[order[0]] + gap + Math.max(...rest.map((i) => radii[i]));
  /* neighbours on the ring at least their sizes and the gap apart */
  if (n > 1) for (let j = 0; j < n; j++) { const a = rest[j], b = rest[(j + 1) % n]; D = Math.max(D, (radii[a] + radii[b] + gap) / (2 * Math.sin(Math.PI / n))); }
  rest.forEach((i, j) => {
    const a = (j / n) * 2 * Math.PI + 0.5;
    at[i * 3] = Math.cos(a) * D; at[i * 3 + 1] = Math.sin(a) * D * 0.75; at[i * 3 + 2] = (j % 2 ? 0.4 : -0.4) * D;
  });
  return { at };
}
const smooth = (a: number, b: number, x: number) => { const t = Math.min(1, Math.max(0, (x - a) / (b - a))); return t * t * (3 - 2 * t); };

export class KnowledgeMap {
  g: Graph; space: Space | null = null; layout: Layout | null = null; m: Mod | null = null;
  degree: Int32Array; host: HTMLElement;
  /* the categories in order, each note's category and section, the sections, and each category's sections */
  cats: string[] = []; catOf: Int32Array; secOf: Int32Array; secs: Sec[] = []; catSecs: number[][] = [];
  /* for checks: the layout brought to rest at once; how long that took (ms) and how many steps */
  settle() {
    const L = this.layout; if (!L) return 0;
    const t0 = performance.now(); let k = 0;
    while (L.step() && k < 5000) k++;
    this.placed = false; this.space?.moved(); this.space?.need();
    return { ms: Math.round(performance.now() - t0), steps: k };
  }
  /* where each category's and section's cluster is now (x, y, z) and how far out it reaches, kept up as the layout moves */
  catAt = new Float64Array(0); catR = new Float64Array(0); secAt = new Float64Array(0); secR = new Float64Array(0); private placed = false;
  /* how far most of a category's notes lie from its middle (its name sits just over that), and how much bigger a small
     category's points are drawn while the camera is not in it (`grow` the most, `grown` now): a category of 8 notes
     beside one of 1,400 still reads as a small cluster in its own colour from afar, and its points come back to
     their own size as the camera goes in */
  catTight = new Float64Array(0); grow = new Float64Array(0); grown = new Float64Array(0);
  get groups() { return this.cats; }
  hover = -1; picked = -1; still = false;
  /* "Learned by Fridae" is on: the notes Fridae made stay bright, the rest fade far back */
  learnedOnly = false;
  /* how many notes Fridae made (for the chip), counted once */
  learnedCount = 0;
  private planned: number[] = [];
  private kept = false;   /* where the notes came to rest is kept (see keepRest) */   /* each section's cluster's planned size (for checks) */
  private disposed = false;   /* let go of (the view closed), perhaps while the 3D code was still coming */
  onPick: (i: number) => void; onHover: (i: number) => void;
  near: number[][] = [];   /* each note's linked notes */
  /* the lines shown while nothing is pointed at: each note's two strongest links (a link between two notes with few
     links says more than one to a note linked from everywhere, and one inside a section more than one across). A big
     vault has some 24,000 links; all of them at once are a solid web. The rest show for the note under the pointer
     and the note that is open. */
  strong: Uint8Array;
  private off: (() => void)[] = [];

  constructor(host: HTMLElement, g: Graph, onPick: (i: number) => void, onHover: (i: number) => void) {
    this.host = host; this.g = g; this.onPick = onPick; this.onHover = onHover;
    const n = g.notes.length;
    this.degree = new Int32Array(n); this.catOf = new Int32Array(n); this.secOf = new Int32Array(n);
    this.near = g.notes.map(() => []);
    this.learnedCount = g.notes.filter(learned).length;
    for (const [a, b] of g.links) { this.degree[a]++; this.degree[b]++; this.near[a].push(b); this.near[b].push(a); }
    /* the categories: the server's order, then any other in the order the notes come */
    const ci = new Map<string, number>(), add = (c: string) => { if (!ci.has(c)) { ci.set(c, this.cats.length); this.cats.push(c); this.catSecs.push([]); } };
    const present = new Set(g.notes.map((x) => x.category || x.group || "Other"));
    for (const c of g.categories || []) if (present.has(c)) add(c);
    const si = new Map<string, number>();
    g.notes.forEach((x, i) => {
      const c = x.category || x.group || "Other"; add(c);
      const k = ci.get(c)!, key = k + "\u0001" + (x.section || "");
      if (!si.has(key)) {
        si.set(key, this.secs.length);
        this.catSecs[k].push(this.secs.length);
        this.secs.push({ name: x.section || "", kind: x.sectionKind || (x.section ? "section" : "top"), cat: k, notes: [], tone: 0, big: [] });
      }
      this.catOf[i] = k; this.secOf[i] = si.get(key)!; this.secs[this.secOf[i]].notes.push(i);
    });
    /* a section's lightness step: the files straight in the category keep its colour, the sections step lighter and
       darker in turn */
    for (const list of this.catSecs) { let t = 0; for (const s of list) this.secs[s].tone = this.secs[s].name ? ++t : 0; }
    for (const s of this.secs) s.big = s.notes.slice().sort((a, b) => this.degree[b] - this.degree[a]).slice(0, 5).filter((i) => this.degree[i] > 1);
    this.strong = new Uint8Array(g.links.length);
    const by: number[][] = g.notes.map(() => []);
    g.links.forEach(([a, b], e) => { by[a].push(e); by[b].push(e); });
    const score = (e: number) => { const [a, b] = g.links[e]; return (this.secOf[a] === this.secOf[b] ? 3 : this.catOf[a] === this.catOf[b] ? 2 : 1) / Math.sqrt(this.degree[a] * this.degree[b]); };
    for (const es of by) es.sort((x, y) => score(y) - score(x)).slice(0, 2).forEach((e) => (this.strong[e] = 1));
    const m = window.matchMedia("(prefers-reduced-motion: reduce)"); this.still = m.matches;
    const motion = () => { this.still = m.matches; this.space?.need(); };
    m.addEventListener("change", motion); this.off.push(() => m.removeEventListener("change", motion));
  }

  /* Overview is in front showing this map, and the window can be seen */
  seen = () => store.get().nav.view === "all" && ovMode.get() === "knowledge" && !document.hidden;

  /* the 3D view, once its code is here; false when this window cannot draw in 3D */
  async start() {
    const m = this.m = await load3d();
    if (this.disposed) return false;
    const g = this.g, n = g.notes.length;
    this.layout = new m.Layout({ charge: CHARGE, center: 0, linkK: 0.018, groupK: 0.006, damping: 0.84, hot: 140, cool: 0.984, theta: 1 });
    const mass = Array.from(this.degree, (d) => 1 + Math.sqrt(d) * 0.35);
    /* Each section's place: its cluster's size worked out from how many notes it has (and how hard they push), the
       sections of a category packed in a ball round the category's middle, and the categories round the biggest. */
    const secR = this.planned = this.secs.map((s) => { let w = 0; for (const i of s.notes) w += mass[i]; return Math.max(14, SPREAD * Math.cbrt(CHARGE * w / ANCHOR_K)); });
    const catPack = this.catSecs.map((list) => m.pack(list.map((s) => secR[s]), 50 + 0.7 * Math.max(...list.map((s) => secR[s]))));
    const cats = ring(catPack.map((p) => p.r), 120);
    const anchorOf = new Float64Array(this.secs.length * 3);
    this.catSecs.forEach((list, k) => list.forEach((s, j) => { for (let d = 0; d < 3; d++) anchorOf[s * 3 + d] = cats.at[k * 3 + d] + catPack[k].at[j * 3 + d]; }));
    const anchor = new Float32Array(n * 3);
    for (let i = 0; i < n; i++) for (let d = 0; d < 3; d++) anchor[i * 3 + d] = anchorOf[this.secOf[i] * 3 + d];
    let s = 12345; const rnd = () => ((s = (s * 16807) % 2147483647) / 2147483647) * 2 - 1;
    const flat: number[] = []; for (const [a, b] of g.links) flat.push(a, b);
    /* a link inside a section holds its notes near; across sections, and more so across categories, it hardly pulls,
       so the clusters stay apart */
    const same = (e: number) => (this.secOf[flat[e * 2]] === this.secOf[flat[e * 2 + 1]] ? 2 : this.catOf[flat[e * 2]] === this.catOf[flat[e * 2 + 1]] ? 1 : 0);
    this.layout.set(n, (i, at) => {
      const r = secR[this.secOf[i]] * 0.7;
      at[0] = anchor[i * 3] + rnd() * r; at[1] = anchor[i * 3 + 1] + rnd() * r; at[2] = anchor[i * 3 + 2] + rnd() * r;
    }, flat, (e) => [260, 110, 34][same(e)], this.secOf, mass, (e) => [0.02, 0.1, 1][same(e)]);
    this.layout.setAnchors(anchor, ANCHOR_K);
    /* (where the notes came to rest last time: all known, it opens at rest; most known, it only settles the new ones
       in, gently; else it lays them out afresh) */
    const known = restAt(); let hits = 0;
    for (let i = 0; i < n; i++) {
      const at = known.get(g.notes[i].path); if (!at) continue;
      hits++; this.layout.pos[i * 3] = at[0]; this.layout.pos[i * 3 + 1] = at[1]; this.layout.pos[i * 3 + 2] = at[2];
    }
    if (hits === n) { this.layout.asleep = true; this.kept = true; }
    else if (hits >= n * 0.8) { this.layout.age = 1e9; this.layout.heat = 0.12; }
    this.catAt = new Float64Array(this.cats.length * 3); this.catR = new Float64Array(this.cats.length); this.catTight = new Float64Array(this.cats.length);
    this.grow = Float64Array.from(this.catSecs, (list) => { const k = list.reduce((t, s) => t + this.secs[s].notes.length, 0); return Math.min(4, Math.max(1, Math.sqrt(200 / Math.max(1, k)))); });
    this.grown = Float64Array.from(this.grow);
    this.secAt = new Float64Array(this.secs.length * 3); this.secR = new Float64Array(this.secs.length);
    this.stepLast = 0; this.stepAcc = 0;
    try {
      this.space = new m.Space(this.host, {
        seen: this.seen, still: () => this.still, density: sharp, step: (now: number) => this.step(now),
        pulsing: () => false, pick: (i) => this.onPick(i), hover: (i) => { this.hover = i; this.look(); this.onHover(i); },
        labels: () => this.names(), label: (key) => this.press(key),
      });
    } catch (e) { return false; }
    this.space.setNodes(this.layout.pos, n); this.space.setLinks(flat);
    this.look();
    const on = (t: EventTarget, name: string, f: () => void) => { t.addEventListener(name, f); this.off.push(() => t.removeEventListener(name, f)); };
    on(window, "themechange", () => this.look());
    on(document, "visibilitychange", () => this.wake());
    this.space.need();
    return true;
  }
  /* look again whether it can be seen (Overview came back, the window was shown or hidden) */
  wake() { if (!this.space) return; this.stepLast = 0; if (this.seen()) this.space.need(); else this.space.sleep(); }

  private stepLast = 0; private stepAcc = 0;
  /* one frame's worth of layout (see graph.ts' `step`), paced to 60Hz steps regardless of 120Hz ProMotion refresh */
  private step(now: number): number {
    const L = this.layout; if (!L || L.asleep) { this.stepLast = 0; this.stepAcc = 0; if (L && !this.kept) { this.kept = true; keepRest(this.g.notes, L.pos); } if (!this.placed) this.clusters(); return 0; }
    let r: number; this.kept = false;
    if (this.still) { this.stepLast = 0; this.stepAcc = 0; const t0 = performance.now(); while (L.step() && performance.now() - t0 < 5); r = L.asleep ? 1 : 2; }
    else {
      const dt = this.stepLast && now > this.stepLast ? Math.min(50, now - this.stepLast) : 16.667;
      this.stepLast = now;
      this.stepAcc = Math.min(34, this.stepAcc + dt);
      let steps = 0, alive = !L.asleep;
      while (this.stepAcc >= 16.667 && steps < 2) { this.stepAcc -= 16.667; alive = L.step(); steps++; if (!alive) break; }
      r = alive ? 1 : 0;
    }
    this.placed = false;
    return r;
  }
  /* where each category's and section's cluster is now: the middle of its notes, and how far out most of them lie */
  private clusters() {
    const L = this.layout; if (!L) return;
    const p = L.pos, S = this.secs.length, C = this.cats.length;
    const sa = this.secAt, ca = this.catAt; sa.fill(0); ca.fill(0);
    const cn = new Float64Array(C);
    for (let k = 0; k < S; k++) {
      const list = this.secs[k].notes;
      for (const i of list) { sa[k * 3] += p[i * 3]; sa[k * 3 + 1] += p[i * 3 + 1]; sa[k * 3 + 2] += p[i * 3 + 2]; }
      for (let d = 0; d < 3; d++) { const c = this.secs[k].cat; ca[c * 3 + d] += sa[k * 3 + d]; sa[k * 3 + d] /= list.length; }
      cn[this.secs[k].cat] += list.length;
    }
    for (let c = 0; c < C; c++) for (let d = 0; d < 3; d++) ca[c * 3 + d] /= cn[c] || 1;
    /* how far out: a little past the notes' root-mean-square distance from the middle (the edge of an even ball) */
    const s2 = new Float64Array(S), c2 = new Float64Array(C);
    for (let i = 0; i < L.n; i++) {
      const k = this.secOf[i], c = this.catOf[i], x = p[i * 3], y = p[i * 3 + 1], z = p[i * 3 + 2];
      s2[k] += (x - sa[k * 3]) ** 2 + (y - sa[k * 3 + 1]) ** 2 + (z - sa[k * 3 + 2]) ** 2;
      c2[c] += (x - ca[c * 3]) ** 2 + (y - ca[c * 3 + 1]) ** 2 + (z - ca[c * 3 + 2]) ** 2;
    }
    for (let k = 0; k < S; k++) this.secR[k] = Math.max(16, 1.35 * Math.sqrt(s2[k] / this.secs[k].notes.length));
    /* a category reaches as far as its furthest section does */
    for (let c = 0; c < C; c++) { this.catTight[c] = Math.max(8, 1.15 * Math.sqrt(c2[c] / (cn[c] || 1))); this.catR[c] = Math.max(24, 1.3 * Math.sqrt(c2[c] / (cn[c] || 1))); }
    for (let k = 0; k < S; k++) { const c = this.secs[k].cat; this.catR[c] = Math.max(this.catR[c], Math.hypot(sa[k * 3] - ca[c * 3], sa[k * 3 + 1] - ca[c * 3 + 1], sa[k * 3 + 2] - ca[c * 3 + 2]) + this.secR[k]); }
    this.placed = true;
  }

  /* How near the camera is to each category and section, from 0 (far: only its name) to 1 (inside it): `inCat` its
     sections' names show instead of its own, `inSec` the notes' titles show and its own name fades. */
  private nearness() {
    const sp = this.space!, o = sp.orbit(), cam = o.cam, all = sp.distFor(this.allR()), q = o.d / all;
    const dist = (a: Float64Array, k: number) => Math.hypot(a[k * 3] - cam[0], a[k * 3 + 1] - cam[1], a[k * 3 + 2] - cam[2]);
    const inCat = Array.from(this.catR, (r, c) => (this.cats.length === 1 ? 1 : smooth(0.95, 0.84, q)) * smooth(1.45, 1.08, dist(this.catAt, c) / sp.distFor(r)));
    const inSec = Array.from(this.secR, (r, k) => inCat[this.secs[k].cat] * smooth(1.25, 0.8, dist(this.secAt, k) / sp.distFor(r)));
    return { inCat, inSec, o };
  }
  /* how far out everything reaches from its middle (the middle of the box round every category, as Space's fit) */
  private allR() {
    const C = this.cats.length, lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
    for (let c = 0; c < C; c++) for (let d = 0; d < 3; d++) { lo[d] = Math.min(lo[d], this.catAt[c * 3 + d] - this.catR[c]); hi[d] = Math.max(hi[d], this.catAt[c * 3 + d] + this.catR[c]); }
    const mid = lo.map((v, d) => (v + hi[d]) / 2);
    let r = 0; for (let c = 0; c < C; c++) r = Math.max(r, Math.hypot(this.catAt[c * 3] - mid[0], this.catAt[c * 3 + 1] - mid[1], this.catAt[c * 3 + 2] - mid[2]) + this.catR[c]);
    return Math.max(r, 40);
  }
  /* the names that follow the camera (Space asks each time it draws). Few words: the categories' names always (a
     category the camera is inside a little fainter), and only under the pointer the section it is over and, close in,
     the titles of the few notes right there. */
  private names(): Label[] {
    const sp = this.space; if (!sp) return [];
    if (!this.placed) this.clusters();
    const { inCat, inSec } = this.nearness(), out: Label[] = [];
    this.regrow(inCat);
    this.cats.forEach((name, c) => {
      const n = this.catSecs[c].reduce((t, s) => t + this.secs[s].notes.length, 0);
      /* just over the cluster's own points (its notes' spread, and its points as big as they are drawn now) */
      /* (on the night sky, with how many notes it holds under it) */
      const dark = !this.m!.light();
      out.push({ i: -1, p: this.catAt.subarray(c * 3, c * 3 + 3), pr: this.catTight[c] + 6 * this.grown[c], text: name, cls: "cat", rank: 2, o: 1 - 0.55 * inCat[c], key: "c" + c, title: "Show " + name + " (" + n + (n === 1 ? " note" : " notes") + ")",
        sub: dark ? n + (n === 1 ? " note" : " notes") : undefined });
    });
    const pt = sp.pointer; if (!pt) return out;
    /* the notes right under the pointer, nearest first */
    const close: { i: number; d: number }[] = [];
    for (let i = 0; i < this.g.notes.length; i++) { const a = sp.at(i); if (a) { const d = Math.hypot(a.x - pt.x, a.y - pt.y); if (d < 48) close.push({ i, d }); } }
    if (!close.length) return out;
    close.sort((a, b) => a.d - b.d);
    /* the section the pointer is over: the nearest note's */
    const k = this.secOf[close[0].i], s = this.secs[k];
    if (s.name && this.catSecs[s.cat].length > 1) out.push({ i: -1, p: this.secAt.subarray(k * 3, k * 3 + 3), pr: this.secR[k] * 0.75, text: s.name, cls: "sec" + (s.kind === "game" ? " game" : s.kind === "skills" ? " skills" : ""), rank: 3, o: 0.95 * (1 - 0.6 * inSec[k]), key: "s" + k, title: "Show " + s.name + " (" + s.notes.length + (s.notes.length === 1 ? " note" : " notes") + ")" });
    /* close in on a section, the titles of the three notes nearest the pointer */
    close.filter(({ i }) => i !== this.hover && smooth(0.1, 0.6, inSec[this.secOf[i]]) > 0.5).slice(0, 3)
      .forEach(({ i, d }) => out.push({ i, text: short(this.g.notes[i].title), cls: "ptr", rank: 4 + d / 1000, o: 0.95 }));
    return out;
  }
  /* a small category's points as big as the camera's distance says (`grow` from afar, their own size inside it) */
  private regrow(inCat: number[]) {
    const sp = this.space; if (!sp) return;
    let changed = false;
    this.cats.forEach((_, c) => {
      const want = 1 + (this.grow[c] - 1) * (1 - inCat[c]);
      if (Math.abs(want - this.grown[c]) < 0.03) return;
      this.grown[c] = want; changed = true;
      for (const s of this.catSecs[c]) for (const i of this.secs[s].notes) sp.size[i] = this.sizeOf(i);
    });
    if (changed) sp.sized();
  }
  /* note i's size: bigger the more it links, a skill a little bigger, the open note twice, a small category's grown */
  private sizeOf(i: number) {
    return Math.min(56, 9 + 3.4 * Math.sqrt(this.degree[i])) * (i === this.picked ? 1.9 : 1) * (this.g.notes[i].kind === "skill" ? 1.2 : 1) * this.grown[this.catOf[i]];
  }
  /* a press on a category's name ("c<n>") or a section's ("s<n>"): fly there and frame it */
  private press(key: string) {
    const k = +key.slice(1);
    if (key[0] === "c") this.frameCat(k); else if (key[0] === "s") this.frameSec(k);
  }
  frameCat(c: number) { if (!this.placed) this.clusters(); this.space?.frameAt(this.catAt.subarray(c * 3, c * 3 + 3), this.catR[c] * 0.92); }
  frameSec(k: number) { if (!this.placed) this.clusters(); this.space?.frameAt(this.secAt.subarray(k * 3, k * 3 + 3), this.secR[k] * 0.95); }
  /* Escape: one level back out (a section to its category, a category to everything); false when there is nowhere
     further out to go */
  back() {
    const sp = this.space; if (!sp) return false;
    if (!this.placed) this.clusters();
    const { inCat, inSec, o } = this.nearness();
    let best = -1; inSec.forEach((v, k) => { if (v > 0.5 && (best < 0 || v > inSec[best])) best = k; });
    if (best >= 0 && this.cats.length > 0 && this.catSecs[this.secs[best].cat].length > 1) { this.frameCat(this.secs[best].cat); return true; }
    if (inCat.some((v) => v > 0.3) || o.d < sp.distFor(this.allR()) * 0.97) { sp.fit(); return true; }
    return false;
  }

  /* each note's colour, size, shape and brightness; the lines; the names of the note under the pointer and around it.
     The note under the pointer and its neighbours stay bright while the rest dim; the note open beside the map wears
     a ring. */
  look() {
    const sp = this.space, m = this.m; if (!sp || !m) return;
    const n = this.g.notes.length, lit = m.light(), h = this.hover, near = new Set<number>(h >= 0 ? [h, ...this.near[h]] : []);
    /* every category, section and note in the theme's one accent colour (the map is one sky, not a rainbow) */
    const accent = m.accentColor(), base = this.cats.map(() => accent);
    const cols = this.secs.map(() => accent);
    /* a nebula round each category, in its colour (dark theme) */
    sp.setClouds(this.catOf, base);
    /* On the night sky light adds up: a category of a thousand notes, its stars and threads drawn as bright as a small
       one's, would burn to one white blob. So the more notes a category holds, the fainter each is drawn (a category
       of 160 or fewer as it is, one of 1,400 about a third), and it looks as sparse and clear as a small one. */
    const dens = this.catSecs.map((list) => { const k = list.reduce((t, s) => t + this.secs[s].notes.length, 0); return lit ? 1 : Math.min(1, Math.max(0.3, Math.sqrt(160 / Math.max(1, k)))); });
    for (let i = 0; i < n; i++) {
      const c = cols[this.secOf[i]];
      sp.col[i * 3] = c[0]; sp.col[i * 3 + 1] = c[1]; sp.col[i * 3 + 2] = c[2];
      /* the open note is bigger, fully bright and ringed, whatever the pointer is over */
      const x = this.g.notes[i], on = i === this.picked, skill = x.kind === "skill", mine = learned(x);
      sp.size[i] = this.sizeOf(i);
      sp.shape[i] = skill ? 1 : 0;
      /* a note Fridae made wears a small ring; an unused skill is drawn at half; with "Learned by Fridae" on, the rest
         fade far back */
      const fade = (x.state === "stale" ? 0.5 : 1) * (this.learnedOnly && !mine ? 0.08 : 1);
      sp.alpha[i] = on ? 1 : fade * (h < 0 || near.has(i) ? 1 : 0.2) * (lit ? 0.95 : 0.85 * (h >= 0 && near.has(i) ? 1 : dens[this.catOf[i]]));
      sp.fx[i * 2] = 0; sp.fx[i * 2 + 1] = on ? 1 : mine ? 0.55 * (x.state === "stale" ? 0.6 : 1) : 0;
    }
    /* Light theme: the lines in one quiet tone, those inside a section the clearest and none across categories at
       rest. Dark theme (the night sky): each note's strongest links, across categories too, each end in its own note's
       colour, as threads of light between the stars (fainter in a crowded category). The note under the pointer's in
       its own colour either way. */
    const ink = m.inkColor(), line = lit ? 0.13 : 0.09, p = this.picked, hc = h >= 0 ? cols[this.secOf[h]] : ink;
    const quiet = (a: number, b: number) => this.learnedOnly && !learned(this.g.notes[a]) && !learned(this.g.notes[b]);
    this.g.links.forEach(([a, b], e) => {
      const mine = h >= 0 && (a === h || b === h);
      /* the note under the pointer: all its lines bright; the open note: all its lines clear; else faint */
      const al = mine ? 0.75 : p >= 0 && (a === p || b === p) ? 0.4 : h >= 0 ? (!this.strong[e] ? 0 : 0.02)
        : !this.strong[e] ? 0 : !lit ? (this.catOf[a] === this.catOf[b] ? 0.2 * Math.max(0.45, dens[this.catOf[a]]) : 0.32) :this.secOf[a] === this.secOf[b] ? line : this.catOf[a] === this.catOf[b] ? line * 0.3 : 0;
      const al2 = quiet(a, b) && !mine ? al * 0.1 : al;
      for (let end = 0; end < 2; end++) {
        const c = mine ? hc : lit ? ink : cols[this.secOf[end ? b : a]], o = e * 8 + end * 4;
        sp.lcol[o] = c[0]; sp.lcol[o + 1] = c[1]; sp.lcol[o + 2] = c[2]; sp.lcol[o + 3] = al2;
      }
    });
    /* names: the note under the pointer, its best-linked neighbours, the note that is open */
    const labels: Label[] = [];
    if (h >= 0) {
      labels.push({ i: h, text: short(this.g.notes[h].title), cls: "hover", rank: 0 });
      [...this.near[h]].sort((a, b) => this.degree[b] - this.degree[a]).slice(0, 14).forEach((i) => labels.push({ i, text: short(this.g.notes[i].title), cls: "near", rank: 3.9 }));
    }
    if (this.picked >= 0 && this.picked !== h) labels.push({ i: this.picked, text: short(this.g.notes[this.picked].title), cls: "sel", rank: 1 });
    sp.setLabels(labels);
    sp.looked();
  }
  /* the note open beside the map (or -1); `fly`: the camera goes to it */
  pick(i: number, fly: boolean) {
    this.picked = i; this.look();
    if (fly && i >= 0) this.space?.flyTo(i);
  }
  fit() { this.space?.fit(); }
  /* "Learned by Fridae" on or off */
  showLearned(on: boolean) { this.learnedOnly = on; this.look(); this.space?.need(); }
  /* note i's colour (the theme's accent, like every note), for the page around the map */
  colour(_i: number) {
    const m = this.m; if (!m) return "transparent";
    const c = m.accentColor();
    return "rgb(" + c.map((v) => Math.round(v * 255)).join(",") + ")";
  }
  /* note i's category and section, in words */
  place(i: number) { const s = this.secs[this.secOf[i]]; return { category: this.cats[s.cat], section: s.name, kind: s.kind }; }
  /* for checks; `where`: each note's title and place in the window too, and each cluster's */
  stats(where = false) {
    const sp = this.space, L = this.layout;
    if (where && !this.placed) this.clusters();
    const scr = (a: Float64Array, k: number) => { if (!sp) return null; const b = sp.project(a[k * 3], a[k * 3 + 1], a[k * 3 + 2]); return b ? { x: Math.round(b.x), y: Math.round(b.y) } : null; };
    const lab = sp ? [...this.host.querySelectorAll<HTMLElement>(".g3-l")].map((t) => ({ text: t.textContent, cls: t.className.replace("g3-l ", ""), o: +(t.style.opacity || 1) })) : [];
    return { where: where && sp ? this.g.notes.map((x, i) => ({ title: x.title, ...sp.screen(i) })) : undefined,
      clusters: where ? { cats: this.cats.map((c, k) => ({ name: c, r: Math.round(this.catR[k]), at: scr(this.catAt, k) })), secs: this.secs.map((s, k) => ({ cat: this.cats[s.cat], name: s.name, n: s.notes.length, r: Math.round(this.secR[k]), plan: Math.round(this.planned[k] || 0), at: scr(this.secAt, k), w: Array.from(this.secAt.subarray(k * 3, k * 3 + 3), Math.round) })) } : undefined,
      zoom: sp && where ? (() => { const z = this.nearness(); return { d: Math.round(z.o.d), all: Math.round(sp.distFor(this.allR())), inCat: z.inCat.map((v) => +v.toFixed(2)) }; })() : undefined,
      labels: lab, notes: this.g.notes.length, links: this.g.links.length, groups: this.cats.length, sections: this.secs.length, ready: !!sp, frames: sp ? sp.frames : 0, drawn: sp ? sp.drawn : 0, waiting: !!(sp && sp.waiting), asleep: L ? L.asleep : true, picked: this.picked };
  }
  /* everything let go: the 3D view and its listeners */
  dispose() { this.disposed = true; this.off.forEach((f) => f()); this.off = []; this.space?.dispose(); this.space = null; this.layout = null; }
}

const short = (s: string) => (s.length > 40 ? s.slice(0, 39) + "…" : s);

/* canvas px per page px (graph.ts' `sharp`) */
function sharp() {
  const density = window.devicePixelRatio || 1, scale = store.get().scale, z = (scale > 0 ? scale : 100) / 100;
  return cssZoom() !== 1 ? density * cssZoom() : Math.min(3, Math.max(density, density * z));
}

/* What a [[link]] names, as the map's server works it out (knowledge_graph.rs `link_key`), to look it up in the
   note's own `targets`: the part before `|` (written `\|` in a table) and `#`, with `/` between a path's parts,
   without `.md`, in lower case. */
export function linkKey(inner: string) {
  let t = inner.split("|")[0];
  if (t.endsWith("\\")) t = t.slice(0, -1);
  t = t.split("#")[0].trim().replace(/\\/g, "/").replace(/^(\.\/)+/, "").replace(/^\/+/, "").trim().toLowerCase();
  if (t.endsWith(".md")) t = t.slice(0, -3);
  return t.trim();
}
