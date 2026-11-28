/* A 3D force layout that cools and comes to rest: everything pushes everything else away (worked out with an octree,
   so a far-off crowd of notes pushes as one, and 1,500 notes cost no more than a few thousand pushes a step), a link
   holds its two ends at a set distance, a gentle pull keeps the whole near the middle, and a note leans towards the
   others of its group, so each group gathers into its own cloud. A node may also be given a place of its own to keep
   near (`anchor`, a spring): the Knowledge map gives each section of each category its own place, so they stay apart.
   It runs at full strength for a while after it starts (`heat` 1), then eases off each step, so it always settles
   instead of drifting for ever; `step()` says false once nothing moves. Positions live in `pos` (x, y, z for each
   node), which the drawing reads directly. */

export type LayoutOpts = {
  charge: number;      /* how hard two nodes push apart */
  center: number;      /* the pull to the middle */
  linkK: number;       /* how stiff a link is */
  groupK: number;      /* how much a node leans towards its group's middle */
  damping: number;     /* how much speed is kept each step (0.86: most of it) */
  hot: number;         /* steps at full strength before it starts to cool */
  cool: number;        /* how much heat is kept each step after that */
  theta: number;       /* how far off a crowd must be to push as one (larger: rougher and quicker) */
};
const MAX_SPEED = 40;
const DEFAULTS: LayoutOpts = { charge: 900, center: 0.0012, linkK: 0.02, groupK: 0.004, damping: 0.86, hot: 120, cool: 0.985, theta: 0.9 };

export class Layout {
  n = 0;
  pos = new Float32Array(0);
  vel = new Float32Array(0);
  group = new Int32Array(0);       /* each node's group, or -1 */
  mass = new Float32Array(0);      /* how hard each node pushes (a hub pushes harder) */
  links = new Uint32Array(0);      /* two node numbers per link */
  rest = new Float32Array(0);      /* each link's length */
  /* each link's pull, weakened by how many links its ends have (a note with 300 links would otherwise be pulled 300
     ways at full strength, and fly apart), and how much of it the end with fewer links takes */
  private pull = new Float32Array(0); private bias = new Float32Array(0);
  anchor: Float32Array | null = null;   /* each node's own place to keep near (x, y, z), or none */
  anchorK = 0;                     /* how hard it is pulled there */
  pinned = -1;                     /* a node held in place (dragged), or -1 */
  heat = 1; age = 0; calm = 0; asleep = false;
  o: LayoutOpts;
  /* the octree, kept between steps so a step makes no garbage */
  private cells = 0;
  private cx = new Float64Array(0); private cy = new Float64Array(0); private cz = new Float64Array(0); private ch = new Float64Array(0);   /* each cell's middle and half its size */
  private mx = new Float64Array(0); private my = new Float64Array(0); private mz = new Float64Array(0); private mm = new Float64Array(0);   /* mass times place, and mass */
  private kid = new Int32Array(0); private body = new Int32Array(0); private up = new Int32Array(0);
  private stack = new Int32Array(0);
  private gsum = new Float64Array(0);

  constructor(opts?: Partial<LayoutOpts>) { this.o = Object.assign({}, DEFAULTS, opts || {}); }

  /* The nodes and links from now on. `keep` gives a node's old place (by its old number) so the picture grows
     instead of starting again; a new node starts at `start(i)`. */
  set(n: number, start: (i: number, at: Float32Array) => void, links: ArrayLike<number>, rest: (k: number) => number, group?: ArrayLike<number>, mass?: ArrayLike<number>, weight?: (k: number) => number) {
    if (n !== this.n) { this.pos = new Float32Array(n * 3); this.vel = new Float32Array(n * 3); this.group = new Int32Array(n); this.mass = new Float32Array(n); }
    this.n = n;
    const at = new Float32Array(3);
    for (let i = 0; i < n; i++) {
      start(i, at); this.pos[i * 3] = at[0]; this.pos[i * 3 + 1] = at[1]; this.pos[i * 3 + 2] = at[2];
      this.vel[i * 3] = this.vel[i * 3 + 1] = this.vel[i * 3 + 2] = 0;
      this.group[i] = group ? group[i] : -1; this.mass[i] = mass ? mass[i] : 1;
    }
    this.links = Uint32Array.from(links as ArrayLike<number>);
    this.rest = new Float32Array(this.links.length / 2);
    for (let k = 0; k < this.rest.length; k++) this.rest[k] = rest(k);
    const deg = new Uint32Array(n); for (const x of this.links) deg[x]++;
    this.pull = new Float32Array(this.rest.length); this.bias = new Float32Array(this.rest.length);
    for (let k = 0; k < this.rest.length; k++) {
      const da = deg[this.links[k * 2]], db = deg[this.links[k * 2 + 1]];
      this.pull[k] = 2 / Math.min(da, db) * (weight ? weight(k) : 1); this.bias[k] = da / (da + db);
    }
    let groups = 0; for (let i = 0; i < n; i++) groups = Math.max(groups, this.group[i] + 1);
    this.gsum = new Float64Array(groups * 4);
    const cap = n * 8 + 64;
    if (this.kid.length < cap * 8) {
      this.cx = new Float64Array(cap); this.cy = new Float64Array(cap); this.cz = new Float64Array(cap); this.ch = new Float64Array(cap);
      this.mx = new Float64Array(cap); this.my = new Float64Array(cap); this.mz = new Float64Array(cap); this.mm = new Float64Array(cap);
      this.kid = new Int32Array(cap * 8); this.body = new Int32Array(cap); this.up = new Int32Array(cap); this.stack = new Int32Array(cap);
    }
  }
  /* each node's own place to keep near (x, y, z for each), pulled there with strength `k`; null: none */
  setAnchors(at: Float32Array | null, k: number) { this.anchor = at && at.length >= this.n * 3 ? at : null; this.anchorK = k; }
  /* start again at full strength (a new picture) */
  restart() { this.heat = 1; this.age = 0; this.calm = 0; this.asleep = false; }
  /* stir it a little (something came or went, a node was let go) */
  wake(heat = 0.3) { this.asleep = false; this.calm = 0; this.heat = Math.max(this.heat, heat); }

  private cell(x: number, y: number, z: number, h: number, parent: number) {
    if (this.cells >= this.body.length) return -1;
    const c = this.cells++;
    this.cx[c] = x; this.cy[c] = y; this.cz[c] = z; this.ch[c] = h; this.body[c] = -1; this.up[c] = parent;
    this.mx[c] = this.my[c] = this.mz[c] = this.mm[c] = 0;
    this.kid.fill(-1, c * 8, c * 8 + 8);
    return c;
  }
  private octant(c: number, i: number) {
    const p = this.pos;
    return (p[i * 3] > this.cx[c] ? 1 : 0) | (p[i * 3 + 1] > this.cy[c] ? 2 : 0) | (p[i * 3 + 2] > this.cz[c] ? 4 : 0);
  }
  private child(c: number, o: number) {
    let k = this.kid[c * 8 + o];
    if (k < 0) {
      const h = this.ch[c] / 2;
      k = this.cell(this.cx[c] + (o & 1 ? h : -h), this.cy[c] + (o & 2 ? h : -h), this.cz[c] + (o & 4 ? h : -h), h, c);
      if (k >= 0) this.kid[c * 8 + o] = k;
    }
    return k;
  }
  private build() {
    const p = this.pos, n = this.n;
    let x0 = Infinity, y0 = Infinity, z0 = Infinity, x1 = -Infinity, y1 = -Infinity, z1 = -Infinity;
    for (let i = 0; i < n; i++) {
      const x = p[i * 3], y = p[i * 3 + 1], z = p[i * 3 + 2];
      if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y; if (z < z0) z0 = z; if (z > z1) z1 = z;
    }
    this.cells = 0;
    const root = this.cell((x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2, Math.max(x1 - x0, y1 - y0, z1 - z0, 1) / 2 + 1, -1);
    for (let i = 0; i < n; i++) {
      let c = root, depth = 0;
      for (;;) {
        const b = this.body[c];
        if (b === -1 && !this.hasKids(c)) { this.body[c] = i; break; }
        if (b >= 0) {
          /* a cell with one node in it splits: that node goes down a level (a node in the very same place as
             another is left out of this step's pushes) */
          if (depth > 30) break;
          this.body[c] = -2;
          const k = this.child(c, this.octant(c, b));
          if (k < 0) break;
          this.body[k] = b;
        }
        const k = this.child(c, this.octant(c, i));
        if (k < 0) break;
        c = k; depth++;
      }
    }
    /* each cell's mass and its middle of mass, from the leaves up (a child is always made after its parent) */
    for (let c = this.cells - 1; c >= 0; c--) {
      const b = this.body[c];
      if (b >= 0) { const m = this.mass[b]; this.mm[c] += m; this.mx[c] += p[b * 3] * m; this.my[c] += p[b * 3 + 1] * m; this.mz[c] += p[b * 3 + 2] * m; }
      const u = this.up[c];
      if (u >= 0) { this.mm[u] += this.mm[c]; this.mx[u] += this.mx[c]; this.my[u] += this.my[c]; this.mz[u] += this.mz[c]; }
    }
    return root;
  }
  private hasKids(c: number) { for (let o = 0; o < 8; o++) if (this.kid[c * 8 + o] >= 0) return true; return false; }

  /* One step; false once every node has come to rest (and until something wakes it). */
  step() {
    if (this.asleep || !this.n) return false;
    const { n, pos: p, vel: v, o } = this, k = this.heat;
    const root = this.build(), th2 = o.theta * o.theta, charge = o.charge * k;
    /* each group's middle */
    const g = this.gsum; g.fill(0);
    for (let i = 0; i < n; i++) { const gi = this.group[i]; if (gi < 0) continue; g[gi * 4] += p[i * 3]; g[gi * 4 + 1] += p[i * 3 + 1]; g[gi * 4 + 2] += p[i * 3 + 2]; g[gi * 4 + 3]++; }
    const st = this.stack;
    for (let i = 0; i < n; i++) {
      const x = p[i * 3], y = p[i * 3 + 1], z = p[i * 3 + 2];
      let fx = -x * o.center * k, fy = -y * o.center * k, fz = -z * o.center * k;
      const an = this.anchor;
      if (an) { const ak = this.anchorK * k; fx += (an[i * 3] - x) * ak; fy += (an[i * 3 + 1] - y) * ak; fz += (an[i * 3 + 2] - z) * ak; }
      const gi = this.group[i];
      if (gi >= 0 && g[gi * 4 + 3] > 1) { const c = g[gi * 4 + 3]; fx += (g[gi * 4] / c - x) * o.groupK * k; fy += (g[gi * 4 + 1] / c - y) * o.groupK * k; fz += (g[gi * 4 + 2] / c - z) * o.groupK * k; }
      /* the pushes, from the octree */
      let top = 0; st[top++] = root;
      while (top) {
        const c = st[--top], m = this.mm[c];
        if (!m) continue;
        const b = this.body[c];
        if (b === i) continue;
        const dx = x - this.mx[c] / m, dy = y - this.my[c] / m, dz = z - this.mz[c] / m;
        const d2 = dx * dx + dy * dy + dz * dz;
        const s = this.ch[c] * 2;
        if (b >= 0 || s * s < th2 * d2) {
          const dd = Math.max(d2, 4), f = Math.min(6, charge * m / dd) / Math.sqrt(dd);
          fx += dx * f; fy += dy * f; fz += dz * f;
        } else {
          for (let q = 0; q < 8; q++) { const kk = this.kid[c * 8 + q]; if (kk >= 0) st[top++] = kk; }
        }
      }
      v[i * 3] += fx; v[i * 3 + 1] += fy; v[i * 3 + 2] += fz;
    }
    /* the links */
    const L = this.links;
    for (let e = 0; e < this.rest.length; e++) {
      const a = L[e * 2], b = L[e * 2 + 1];
      const dx = p[b * 3] - p[a * 3], dy = p[b * 3 + 1] - p[a * 3 + 1], dz = p[b * 3 + 2] - p[a * 3 + 2];
      const d = Math.sqrt(dx * dx + dy * dy + dz * dz) || 0.01, f = (d - this.rest[e]) * o.linkK * k * this.pull[e] / d;
      const fb = f * this.bias[e], fa = f - fb;   /* the end with more links moves less */
      v[a * 3] += dx * fa; v[a * 3 + 1] += dy * fa; v[a * 3 + 2] += dz * fa;
      v[b * 3] -= dx * fb; v[b * 3 + 1] -= dy * fb; v[b * 3 + 2] -= dz * fb;
    }
    let fastest = 0;
    for (let i = 0; i < n * 3; i++) {
      if (this.pinned >= 0 && (i / 3 | 0) === this.pinned) { v[i] = 0; continue; }
      /* never faster than MAX_SPEED a step, and a bad number is stopped where it is */
      v[i] = v[i] * o.damping; if (!(Math.abs(v[i]) < MAX_SPEED)) v[i] = v[i] > 0 ? MAX_SPEED : v[i] < 0 ? -MAX_SPEED : 0;
      p[i] += v[i];
      const a = Math.abs(v[i]); if (a > fastest) fastest = a;
    }
    /* cooling: full strength for the first steps after it starts, then easing off */
    if (++this.age > o.hot) this.heat *= o.cool;
    /* at rest: it has cooled right down, or nothing has moved a fiftieth of a unit for half a second of steps */
    this.calm = fastest < 0.02 ? this.calm + 1 : 0;
    if ((this.heat < 0.01 || this.calm > 30) && this.pinned < 0) { this.asleep = true; v.fill(0); }
    return !this.asleep;
  }
}

/* Balls of the given radii packed close round the middle without touching (at least `gap` apart): where each ball's
   middle is (x, y, z each) and how far out the whole reaches. The biggest go nearest the middle. `flat`: all in one
   plane (x, y), facing the camera as it starts, so no cluster hides behind another. A few hundred small steps of
   pushing apart what overlaps while drawing everything in; the same radii always give the same packing. */
export function pack(radii: number[], gap: number, flat = false) {
  const N = radii.length, at = new Float64Array(N * 3);
  if (N <= 1) return { at, r: N ? radii[0] : 0 };
  const R0 = flat ? Math.sqrt(radii.reduce((s, r) => s + Math.pow(r + gap / 2, 2), 0)) * 1.3 : Math.cbrt(radii.reduce((s, r) => s + Math.pow(r + gap / 2, 3), 0)) * 1.3;
  const order = radii.map((_, i) => i).sort((a, b) => radii[b] - radii[a]);
  order.forEach((i, k) => {
    const a = k * 2.39996;
    if (flat) { const d = R0 * Math.sqrt((k + 0.5) / N); at[i * 3] = Math.cos(a) * d; at[i * 3 + 1] = Math.sin(a) * d; return; }
    const y = 1 - (k + 0.5) / N * 2, s = Math.sqrt(1 - y * y), d = R0 * Math.cbrt((k + 0.5) / N);
    at[i * 3] = Math.cos(a) * s * d; at[i * 3 + 1] = y * d; at[i * 3 + 2] = Math.sin(a) * s * d;
  });
  for (let it = 0; it < 360; it++) {
    const shrink = it < 300 ? 0.985 : 1;
    for (let i = 0; i < N * 3; i++) at[i] *= shrink;
    for (let pass = 0; pass < 3; pass++)
      for (let i = 0; i < N; i++) for (let j = i + 1; j < N; j++) {
        let dx = at[j * 3] - at[i * 3], dy = at[j * 3 + 1] - at[i * 3 + 1], dz = at[j * 3 + 2] - at[i * 3 + 2];
        let d = Math.sqrt(dx * dx + dy * dy + dz * dz);
        const need = radii[i] + radii[j] + gap;
        if (d >= need) continue;
        if (d < 1e-6) { dx = Math.cos(i + j); dy = Math.sin(i * 3 + j); dz = flat ? 0 : 0.3; d = Math.hypot(dx, dy, dz); }
        /* the smaller ball moves more */
        const push = (need - d) / d, wi = radii[j] / (radii[i] + radii[j]), wj = 1 - wi;
        at[i * 3] -= dx * push * wi; at[i * 3 + 1] -= dy * push * wi; at[i * 3 + 2] -= dz * push * wi;
        at[j * 3] += dx * push * wj; at[j * 3 + 1] += dy * push * wj; at[j * 3 + 2] += dz * push * wj;
      }
  }
  /* the whole moved to sit round the middle */
  let x0 = Infinity, y0 = Infinity, z0 = Infinity, x1 = -Infinity, y1 = -Infinity, z1 = -Infinity;
  for (let i = 0; i < N; i++) {
    const r = radii[i];
    x0 = Math.min(x0, at[i * 3] - r); x1 = Math.max(x1, at[i * 3] + r); y0 = Math.min(y0, at[i * 3 + 1] - r); y1 = Math.max(y1, at[i * 3 + 1] + r); z0 = Math.min(z0, at[i * 3 + 2] - r); z1 = Math.max(z1, at[i * 3 + 2] + r);
  }
  const cx = (x0 + x1) / 2, cy = (y0 + y1) / 2, cz = (z0 + z1) / 2;
  let R = 0;
  for (let i = 0; i < N; i++) { at[i * 3] -= cx; at[i * 3 + 1] -= cy; at[i * 3 + 2] -= cz; R = Math.max(R, Math.hypot(at[i * 3], at[i * 3 + 1], at[i * 3 + 2]) + radii[i]); }
  return { at, r: R };
}
