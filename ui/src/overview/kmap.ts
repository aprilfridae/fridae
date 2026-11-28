/* The Knowledge map's drawing (Knowledge.tsx is around it): every note on the librarian's shelves a glowing point in
   its group's colour, bigger the more notes it links with, and a faint line for each [[link]]. Notes of a group
   gather into a cloud of their own. The pointer over a note names it and brightens its neighbours; a press opens it
   beside the map. As with the chats' graph, it is drawn only while something changes and while it can be seen, and
   the layout cools and comes to rest. */
import { store } from "../store";
import { cssZoom } from "../util";
import { load3d, type Mod } from "./load3d";
import { ovMode } from "./mode";
import type { Layout, Space } from "../graph3d/index";

export type Note = { id: number; title: string; group: string; shelf: string; path: string };
export type Graph = { notes: Note[]; links: [number, number][] };

/* the groups that keep their colour whatever else there is: the user's own notes, the app's guides and its team */
const FIXED: Record<string, number> = { "Your notes": 4, "Fridae guides": 6, "Fridae team": 3 };

export class KnowledgeMap {
  g: Graph; space: Space | null = null; layout: Layout | null = null; m: Mod | null = null;
  degree: Int32Array; groups: string[] = []; groupOf: Int32Array; colourIdx = new Map<string, number>();
  hover = -1; picked = -1; still = false; host: HTMLElement;
  private disposed = false;   /* let go of (the view closed), perhaps while the 3D code was still coming */
  onPick: (i: number) => void; onHover: (i: number) => void;
  near: number[][] = [];   /* each note's linked notes */
  /* the lines shown while nothing is pointed at: each note's two strongest links (a link between two notes with few
     links says more than one to a note linked from everywhere, and one inside a group more than one across). A big
     vault has some 24,000 links; all of them at once are a solid web. The rest show for the note under the pointer
     and the note that is open. */
  strong: Uint8Array;
  private off: (() => void)[] = [];

  constructor(host: HTMLElement, g: Graph, onPick: (i: number) => void, onHover: (i: number) => void) {
    this.host = host; this.g = g; this.onPick = onPick; this.onHover = onHover;
    const n = g.notes.length;
    this.degree = new Int32Array(n); this.groupOf = new Int32Array(n);
    this.near = g.notes.map(() => []);
    for (const [a, b] of g.links) { this.degree[a]++; this.degree[b]++; this.near[a].push(b); this.near[b].push(a); }
    /* each group's number, in the order the notes come (the vault's sections in their own order) */
    const gi = new Map<string, number>();
    g.notes.forEach((x, i) => { if (!gi.has(x.group)) { gi.set(x.group, gi.size); this.groups.push(x.group); } this.groupOf[i] = gi.get(x.group)!; });
    /* colours: the fixed groups first, then the rest in turn, skipping the fixed groups' colours */
    const taken = new Set(Object.values(FIXED)); let next = 0;
    for (const name of this.groups) {
      if (name in FIXED) { this.colourIdx.set(name, FIXED[name]); continue; }
      while (taken.has(next)) next++;
      this.colourIdx.set(name, next++);
    }
    this.strong = new Uint8Array(g.links.length);
    const by: number[][] = g.notes.map(() => []);
    g.links.forEach(([a, b], e) => { by[a].push(e); by[b].push(e); });
    const score = (e: number) => { const [a, b] = g.links[e]; return (this.groupOf[a] === this.groupOf[b] ? 2 : 1) / Math.sqrt(this.degree[a] * this.degree[b]); };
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
    this.layout = new m.Layout({ charge: 420, center: 0.0035, linkK: 0.018, groupK: 0.03, damping: 0.84, hot: 140, cool: 0.984, theta: 1 });
    /* each group starts round its own place on a sphere, so the clouds form at once instead of untangling */
    const G = this.groups.length, R = 60 * Math.cbrt(n) + 40, seeds: number[][] = [];
    for (let k = 0; k < G; k++) {
      const y = 1 - (k + 0.5) / G * 2, r = Math.sqrt(1 - y * y), a = k * 2.39996;
      seeds.push([Math.cos(a) * r * R, y * R, Math.sin(a) * r * R]);
    }
    const size = new Int32Array(G); for (let i = 0; i < n; i++) size[this.groupOf[i]]++;
    let s = 12345; const rnd = () => ((s = (s * 16807) % 2147483647) / 2147483647) * 2 - 1;
    const flat: number[] = []; for (const [a, b] of g.links) flat.push(a, b);
    const mass = Array.from(this.degree, (d) => 1 + Math.sqrt(d) * 0.35);
    this.layout.set(n, (i, at) => {
      const k = this.groupOf[i], sp = 10 * Math.cbrt(size[k]) + 10;
      at[0] = seeds[k][0] + rnd() * sp; at[1] = seeds[k][1] + rnd() * sp; at[2] = seeds[k][2] + rnd() * sp;
    }, flat, (e) => (this.groupOf[flat[e * 2]] === this.groupOf[flat[e * 2 + 1]] ? 34 : 70), this.groupOf, mass);
    try {
      this.space = new m.Space(this.host, {
        seen: this.seen, still: () => this.still, density: sharp, step: () => this.step(),
        pulsing: () => false, pick: (i) => this.onPick(i), hover: (i) => { this.hover = i; this.look(); this.onHover(i); },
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
  wake() { if (!this.space) return; if (this.seen()) this.space.need(); else this.space.sleep(); }

  /* one frame's worth of layout (see graph.ts' `step`) */
  private step(): number {
    const L = this.layout; if (!L || L.asleep) return 0;
    if (this.still) { const t0 = performance.now(); while (L.step() && performance.now() - t0 < 12); return L.asleep ? 1 : 2; }
    return L.step() ? 1 : 0;
  }

  /* each note's colour, size and brightness; the lines; the names. The note under the pointer and its neighbours
     stay bright while the rest dim; the note open beside the map wears a ring. */
  look() {
    const sp = this.space, m = this.m; if (!sp || !m) return;
    const n = this.g.notes.length, lit = m.light(), h = this.hover, near = new Set<number>(h >= 0 ? [h, ...this.near[h]] : []);
    const cols = this.groups.map((name) => m.groupColor(this.colourIdx.get(name) || 0, lit));
    for (let i = 0; i < n; i++) {
      const c = cols[this.groupOf[i]];
      sp.col[i * 3] = c[0]; sp.col[i * 3 + 1] = c[1]; sp.col[i * 3 + 2] = c[2];
      /* the open note is bigger, fully bright and ringed, whatever the pointer is over */
      const on = i === this.picked;
      sp.size[i] = (13 + 6 * Math.sqrt(this.degree[i])) * (on ? 1.9 : 1);
      sp.alpha[i] = on ? 1 : (h < 0 || near.has(i) ? 1 : 0.2) * (lit ? 0.95 : 0.85);
      sp.fx[i * 2] = 0; sp.fx[i * 2 + 1] = on ? 1 : 0;
    }
    const base = lit ? 0.16 : 0.1, p = this.picked;
    this.g.links.forEach(([a, b], e) => {
      /* the note under the pointer: all its lines bright; the open note: all its lines clear; else the strongest, faint */
      const al = h >= 0 && (a === h || b === h) ? 0.8 : p >= 0 && (a === p || b === p) ? 0.45 : !this.strong[e] ? 0 : h >= 0 ? 0.02 : base;
      for (const [end, i] of [[0, a], [1, b]]) { const o = e * 8 + end * 4; sp.lcol[o] = sp.col[i * 3]; sp.lcol[o + 1] = sp.col[i * 3 + 1]; sp.lcol[o + 2] = sp.col[i * 3 + 2]; sp.lcol[o + 3] = al; }
    });
    /* names: the note under the pointer, its best-linked neighbours, the note that is open, and a few of the
       best-linked notes of all, faintly, to find one's way */
    const t = (i: number) => { const s = this.g.notes[i].title; return s.length > 40 ? s.slice(0, 39) + "…" : s; };
    const labels: { i: number; text: string; cls: string; rank: number }[] = [];
    if (h >= 0) {
      labels.push({ i: h, text: t(h), cls: "hover", rank: 0 });
      [...this.near[h]].sort((a, b) => this.degree[b] - this.degree[a]).slice(0, 14).forEach((i) => labels.push({ i, text: t(i), cls: "near", rank: 2 }));
    }
    if (this.picked >= 0 && this.picked !== h) labels.push({ i: this.picked, text: t(this.picked), cls: "sel", rank: 1 });
    if (h < 0) {
      const hubs = Array.from(this.degree.keys()).sort((a, b) => this.degree[b] - this.degree[a]).slice(0, 10);
      for (const i of hubs) if (i !== this.picked && this.degree[i] > 2) labels.push({ i, text: t(i), cls: "hub", rank: 5 });
    }
    sp.setLabels(labels);
    sp.looked();
  }
  /* the note open beside the map (or -1); `fly`: the camera goes to it */
  pick(i: number, fly: boolean) {
    this.picked = i; this.look();
    if (fly && i >= 0) this.space?.flyTo(i);
  }
  fit() { this.space?.fit(); }
  /* note i's group colour, for the page around the map */
  colour(i: number) {
    const m = this.m; if (!m) return "transparent";
    const c = m.groupColor(this.colourIdx.get(this.g.notes[i].group) || 0);
    return "rgb(" + c.map((v) => Math.round(v * 255)).join(",") + ")";
  }
  /* for checks; `where`: each note's title and place in the window too */
  stats(where = false) {
    const sp = this.space, L = this.layout;
    return { where: where && sp ? this.g.notes.map((x, i) => ({ title: x.title, ...sp.screen(i) })) : undefined, notes: this.g.notes.length, links: this.g.links.length, groups: this.groups.length, ready: !!sp, frames: sp ? sp.frames : 0, drawn: sp ? sp.drawn : 0, waiting: !!(sp && sp.raf), asleep: L ? L.asleep : true, picked: this.picked };
  }
  /* everything let go: the 3D view and its listeners */
  dispose() { this.disposed = true; this.off.forEach((f) => f()); this.off = []; this.space?.dispose(); this.space = null; this.layout = null; }
}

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
