/* 3D WebGL space renderer: glowing points, dynamic links, starfield, nebulas, camera easing, and HTML labels. */
import {
  AdditiveBlending, BufferAttribute, BufferGeometry, Color, DynamicDrawUsage,
  Euler, LineSegments, Matrix4, NormalBlending, PerspectiveCamera, Points,
  Scene, ShaderMaterial, Sprite, SpriteMaterial, Texture, Vector3, WebGLRenderer,
} from "three";
import { OrbitControls } from "../../vendor/three/addons/OrbitControls.js";
import { cloudTexture, glowTexture, light, prng, type RGB } from "./look";

export type Hooks = {
  seen(): boolean; still(): boolean; density(): number; step(now: number): number;
  pulsing(): boolean; pick(i: number): void; hover(i: number): void;
  labels?(): Label[]; label?(key: string): void;
};
export type Label = { i: number; text: string; cls: string; rank: number; p?: ArrayLike<number>; pr?: number; o?: number; key?: string; title?: string; color?: string; sub?: string };

const pointVert = (node: boolean) => `attribute float size,alpha,seed${node ? ",shape" : ""};attribute vec3 color;attribute vec2 fx;
uniform float uTime,uScale,uStill,uPr,uTw;varying vec3 vColor;varying float vAlpha,vRing${node ? ",vShape,vPx" : ""};
void main(){vec4 mv=modelViewMatrix*vec4(position,1.);float p=fx.x*(uStill>.5?.6:.5+.5*sin(uTime*2.4));
float tw=uTw*(1.-uStill)*${node ? ".32" : ".3"}*sin(uTime*(${node ? ".9" : ".8"}+fract(seed*7.31)*2.2)+seed*6.2832);
gl_PointSize=clamp(size*(1.+.55*p+tw)*uScale/max(-mv.z,.001),${node ? "3.5" : "1.5"}*uPr,160.*uPr);
vColor=color;vAlpha=alpha*(1.+.6*p)*(1.+${node ? ".8*" : ""}tw);vRing=fx.y;${node ? "vShape=shape;vPx=gl_PointSize/uPr;" : ""}gl_Position=projectionMatrix*mv;}`;

const SFRAG = `uniform sampler2D uMap;uniform float uLight;varying vec3 vColor;varying float vAlpha,vRing;
void main(){float r=length(gl_PointCoord-.5)*2.;if(r>1.)discard;
float glow=texture2D(uMap,gl_PointCoord).a,core=smoothstep(.36,.24,r),ring=vRing*smoothstep(.09,0.,abs(r-.7));
vec3 col=mix(vColor,vec3(1.),core*.22*(1.-uLight));float a=uLight>.5?max(core,glow*.35):max(core*.9,glow*.6);
gl_FragColor=vec4(mix(col,uLight>.5?vColor*.55:vec3(1.),ring*.7),min(1.,(a+ring)*vAlpha));}`;

const FRAG = `uniform sampler2D uMap;uniform float uLight;varying vec3 vColor;varying float vAlpha,vRing,vShape,vPx;
void main(){vec2 q=gl_PointCoord-.5;float r=vShape>.5?(abs(q.x)+abs(q.y))*1.7:length(q)*2.;if(r>1.)discard;
float soft=texture2D(uMap,vec2(.5+.5*r,.5)).a,small=clamp((12.-vPx)/8.,0.,1.),core=smoothstep(.5+.45*small,.36+.4*small,r),ring=vRing*smoothstep(.09,0.,abs(r-.72));
if(uLight<.5){r=length(q)*2.;float c2=exp(-r*r*16.),halo=exp(-r*4.)*.4;
float sp=(vShape>.5?.6:.25)*(exp(-abs(q.x)*70.)*exp(-abs(q.y)*5.5)+exp(-abs(q.y)*70.)*exp(-abs(q.x)*5.5));
vec3 star=mix(mix(vColor,vec3(1.),.45),vec3(1.),clamp(c2*.7+sp*.5,0.,1.));
gl_FragColor=vec4(mix(star,vec3(1.),ring*.7),min(1.,(c2+halo+sp)*(1.-smoothstep(.7,1.,r))+ring)*vAlpha);return;}
gl_FragColor=vec4(mix(vColor,vColor*.55,ring*.7),min(1.,(max(core,soft*.12)+ring)*vAlpha));}`;

const LVERT = `attribute vec4 color;varying vec4 vColor;void main(){vColor=color;gl_Position=projectionMatrix*modelViewMatrix*vec4(position,1.);}`;
const LFRAG = `varying vec4 vColor;void main(){gl_FragColor=vColor;}`;

const mkMat = (vertexShader: string, fragmentShader: string, uniforms?: Record<string, { value: any }>) =>
  new ShaderMaterial({ vertexShader, fragmentShader, transparent: true, depthWrite: false, depthTest: false, ...(uniforms ? { uniforms } : {}) });
const setAttrs = (g: BufferGeometry, entries: [string, Float32Array, number][]) =>
  entries.forEach(([k, a, s]) => g.setAttribute(k, new BufferAttribute(a, s)));

export function box(el: HTMLElement) {
  const r = el.getBoundingClientRect(), z = parseFloat(document.documentElement.style.zoom) || 1;
  const ratio = el.offsetWidth ? r.width / el.offsetWidth : 1, up = Math.abs(ratio - z) <= Math.abs(ratio - 1) ? 1 : z;
  return { z, left: r.left * up, top: r.top * up, width: r.width * up / z, height: r.height * up / z };
}

function kth(a: Float64Array, n: number, k: number) {
  let lo = 0, hi = n - 1;
  while (lo < hi) {
    const x = a[(lo + hi) >> 1]; let i = lo, j = hi;
    while (i <= j) { while (a[i] < x) i++; while (a[j] > x) j--; if (i <= j) { const t = a[i]; a[i] = a[j]; a[j] = t; i++; j--; } }
    if (k <= j) hi = j; else if (k >= i) lo = i; else return a[k];
  }
  return a[k];
}
const ease = (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2);

export class Space {
  static FEW = 700;
  host: HTMLElement; canvas: HTMLCanvasElement; hooks: Hooks;
  renderer: WebGLRenderer; scene = new Scene(); camera: PerspectiveCamera; controls: any;
  n = 0; pos = new Float32Array(0); col = new Float32Array(0); size = new Float32Array(0); alpha = new Float32Array(0); fx = new Float32Array(0); shape = new Float32Array(0); seed = new Float32Array(0);
  pairs = new Uint32Array(0); lcol = new Float32Array(0); private lpos = new Float32Array(0);
  private vis = new Uint32Array(0); private nvis = 0; private dcol = new Float32Array(0);
  private pgeo = new BufferGeometry(); private lgeo = new BufferGeometry(); private sgeo = new BufferGeometry();
  private glow = glowTexture(); private pmat: ShaderMaterial; private lmat: ShaderMaterial; private smat: ShaderMaterial;
  private points: Points; private lines: LineSegments; private stars: Points;
  private clouds: { g: number; core: Sprite; wisps: { s: Sprite; i: number; at: [number, number, number]; k: number; op: number; r: number }[] }[] = [];
  private cloudMine: Int32Array[] = []; private cloudSized = 0; private cloudD = new Float64Array(0); private wasMoving = false;
  private cloudOf = new Int32Array(0); private cloudSig = ""; private cloudTex: Texture[] = [];
  private starCol = new Float32Array(0); private starA = new Float32Array(0); private gone = false;
  private overlay: HTMLDivElement; private labels: Label[] = []; private tags = new Map<string, HTMLDivElement>();
  pointer: { x: number; y: number } | null = null; private lraf = 0; private hraf = 0;
  private anim: null | { t0: number; dur: number; t: [Vector3, Vector3]; p: [Vector3, Vector3] } = null;
  mine = false; private inset = 0; private insetTo = 0; private baseDamping = 0.12;
  raf = 0; private asked = false; private zoomGoal = 0; private then = 0; frames = 0; drawn = 0; private placed = 0;
  private down: null | { x: number; y: number; moved: boolean } = null; hovered = -1;
  private off: (() => void)[] = []; private v = new Vector3();

  constructor(host: HTMLElement, hooks: Hooks) {
    this.host = host; this.hooks = hooks;
    this.canvas = Object.assign(document.createElement("canvas"), { className: "g3-canvas", tabIndex: -1 });
    this.overlay = Object.assign(document.createElement("div"), { className: "g3-labels" });
    host.prepend(this.overlay); host.prepend(this.canvas);
    try { this.renderer = new WebGLRenderer({ canvas: this.canvas, antialias: (window.devicePixelRatio || 1) < 2, alpha: true, powerPreference: "low-power" }); }
    catch (e) { this.canvas.remove(); this.overlay.remove(); throw e; }
    this.renderer.setClearColor(0x000000, 0);
    this.camera = new PerspectiveCamera(50, 1, 1, 40000);
    this.camera.position.set(0, 0, 600);
    const u = (still: number) => ({ uMap: { value: this.glow }, uTime: { value: 0 }, uScale: { value: 300 }, uStill: { value: still }, uPr: { value: 1 }, uLight: { value: light() ? 1 : 0 }, uTw: { value: 0 } });
    this.pmat = mkMat(pointVert(true), FRAG, u(0)); this.lmat = mkMat(LVERT, LFRAG); this.smat = mkMat(pointVert(false), SFRAG, u(1));
    this.points = new Points(this.pgeo, this.pmat); this.lines = new LineSegments(this.lgeo, this.lmat); this.stars = new Points(this.sgeo, this.smat);
    for (const o of [this.points, this.lines, this.stars]) o.frustumCulled = false;
    this.stars.renderOrder = -1; this.lines.renderOrder = 0; this.points.renderOrder = 1;
    this.scene.add(this.stars, this.lines, this.points);
    this.makeStars(); this.theme();
    const c: any = this.controls = new OrbitControls(this.camera, this.canvas);
    Object.assign(c, { enableDamping: !hooks.still(), enableZoom: false, dampingFactor: 0.12, rotateSpeed: 0.7, zoomSpeed: 0.9, minDistance: 4, maxDistance: 30000 });
    c.addEventListener("change", () => this.need());
    c.addEventListener("start", () => { this.mine = true; this.anim = null; });
    this.events(); this.resize();
  }

  private makeStars() {
    const n = 5200, few = Space.FEW, p = new Float32Array(n * 3), col = new Float32Array(n * 3), size = new Float32Array(n), alpha = new Float32Array(n), fx = new Float32Array(n * 2), ph = new Float32Array(n);
    this.starCol = new Float32Array(n * 3); this.starA = new Float32Array(n);
    const { rnd, gauss } = prng(7), tilt = new Matrix4().makeRotationFromEuler(new Euler(0.42, 0, 0.6)), v = new Vector3();
    for (let i = 0; i < n; i++) {
      const band = i >= few && rnd() < 0.4, r = 9000 + rnd() * 9000;
      if (band) { const a = rnd() * 6.2832, lat = gauss() * 0.12; v.set(Math.cos(a) * Math.cos(lat), Math.sin(lat), Math.sin(a) * Math.cos(lat)).applyMatrix4(tilt); }
      else { const u = rnd() * 2 - 1, a = rnd() * 6.2832, s = Math.sqrt(1 - u * u); v.set(Math.cos(a) * s, u, Math.sin(a) * s); }
      p[i * 3] = v.x * r; p[i * 3 + 1] = v.y * r; p[i * 3 + 2] = v.z * r;
      const bright = Math.pow(rnd(), band ? 7 : 4), w = rnd();
      size[i] = i < few ? 20 + rnd() * 50 : (band ? 12 : 14) + bright * 70;
      this.starA[i] = i < few ? 0.15 + rnd() * 0.35 : (band ? 0.08 : 0.12) + Math.min(0.75, bright * 1.2 + rnd() * 0.25);
      this.starCol.set(w < 0.06 ? [1, 0.78, 0.6] : w < 0.2 ? [1, 0.92, 0.8] : w < 0.28 ? [0.82, 0.88, 1] : [1, 0.98, 0.95], i * 3);
      ph[i] = rnd();
    }
    setAttrs(this.sgeo, [["position", p, 3], ["color", col, 3], ["size", size, 1], ["alpha", alpha, 1], ["fx", fx, 2], ["seed", ph, 1]]);
  }
  private setU(k: string, v: number) { this.pmat.uniforms[k].value = this.smat.uniforms[k].value = v; }

  theme() {
    const lit = light(), blend = lit ? NormalBlending : AdditiveBlending;
    for (const m of [this.smat, this.lmat, this.pmat]) { m.blending = blend; m.needsUpdate = true; }
    this.setU("uLight", lit ? 1 : 0); this.setU("uTw", lit ? 0 : 1);
    const sc = this.sgeo.getAttribute("color") as BufferAttribute, sa = this.sgeo.getAttribute("alpha") as BufferAttribute;
    for (let i = 0; i < sc.count; i++) {
      if (lit) sc.setXYZ(i, 0.35, 0.38, 0.5); else sc.setXYZ(i, this.starCol[i * 3], this.starCol[i * 3 + 1], this.starCol[i * 3 + 2]);
      sa.setX(i, lit && i >= Space.FEW ? 0 : this.starA[i]);
    }
    sc.needsUpdate = sa.needsUpdate = true;
    this.stars.visible = true;
    this.host.classList.toggle("g3-space", !lit);
    for (const c of this.clouds) { c.core.visible = !lit; for (const w of c.wisps) w.s.visible = !lit; }
    this.need();
  }

  setNodes(pos: any, n: number) {
    this.n = n; this.pos = pos;
    if (this.col.length !== n * 3) { this.col = new Float32Array(n * 3); this.size = new Float32Array(n).fill(4); this.alpha = new Float32Array(n).fill(1); this.fx = new Float32Array(n * 2); this.shape = new Float32Array(n); }
    if (this.seed.length !== n) { this.seed = new Float32Array(n); for (let i = 0; i < n; i++) { const x = Math.sin(i * 12.9898 + 4.1414) * 43758.5453; this.seed[i] = x - Math.floor(x); } }
    setAttrs(this.pgeo, [["position", pos, 3], ["color", this.col, 3], ["size", this.size, 1], ["alpha", this.alpha, 1], ["fx", this.fx, 2], ["shape", this.shape, 1], ["seed", this.seed, 1]]);
    this.pgeo.setDrawRange(0, n); this.hovered = -1;
  }

  setLinks(pairs: ArrayLike<number>) {
    this.pairs = Uint32Array.from(pairs);
    const m = this.pairs.length / 2;
    this.lpos = new Float32Array(m * 6); this.lcol = new Float32Array(m * 8); this.dcol = new Float32Array(m * 8); this.vis = new Uint32Array(m); this.nvis = 0;
    this.lgeo.setAttribute("position", new BufferAttribute(this.lpos, 3).setUsage(DynamicDrawUsage));
    this.lgeo.setAttribute("color", new BufferAttribute(this.dcol, 4).setUsage(DynamicDrawUsage));
    this.lgeo.setDrawRange(0, 0); this.moved();
  }

  moved() {
    const p = this.pos, L = this.pairs, lp = this.lpos, V = this.vis;
    for (let k = 0; k < this.nvis; k++) {
      const e = V[k], a = L[e * 2] * 3, b = L[e * 2 + 1] * 3, o = k * 6;
      lp[o] = p[a]; lp[o + 1] = p[a + 1]; lp[o + 2] = p[a + 2]; lp[o + 3] = p[b]; lp[o + 4] = p[b + 1]; lp[o + 5] = p[b + 2];
    }
    const pa = this.pgeo.getAttribute("position"), la = this.lgeo.getAttribute("position") as BufferAttribute;
    if (pa) pa.needsUpdate = true;
    if (la && this.nvis) { la.clearUpdateRanges(); la.addUpdateRange(0, this.nvis * 6); la.needsUpdate = true; }
    this.placeClouds();
  }

  private clearClouds() {
    for (const c of this.clouds) { this.scene.remove(c.core); c.core.material.dispose(); for (const w of c.wisps) { this.scene.remove(w.s); w.s.material.dispose(); } }
    this.clouds = [];
  }

  setClouds(of: ArrayLike<number>, colors: RGB[]) {
    let same = of.length === this.cloudOf.length;
    for (let i = 0; same && i < of.length; i++) if (of[i] !== this.cloudOf[i]) same = false;
    if (!same) { this.cloudOf = Int32Array.from(of); this.cloudMine = []; }
    const count = new Array(colors.length).fill(0), lim = Math.min(this.n, this.cloudOf.length);
    for (let i = 0; i < lim; i++) { const g = this.cloudOf[i]; if (g >= 0 && g < colors.length) count[g]++; }
    const sig = count.join(","), fresh = sig !== this.cloudSig;
    if (fresh) {
      this.cloudSig = sig; this.cloudMine = []; this.clearClouds();
      if (!this.cloudTex.length) this.cloudTex = [1, 2, 3, 4].map(cloudTexture);
      const lit = light(), sprite = (map: Texture, op: number) => {
        const s = new Sprite(new SpriteMaterial({ map, transparent: true, opacity: op, blending: AdditiveBlending, depthWrite: false, depthTest: false }));
        s.renderOrder = -0.5; s.visible = !lit; this.scene.add(s); return s;
      };
      const members: number[][] = count.map(() => []);
      for (let i = 0; i < lim; i++) { const g = this.cloudOf[i]; if (g >= 0 && g < colors.length) members[g].push(i); }
      count.forEach((m, g) => {
        if (!m) return;
        const { rnd, gauss } = prng(g * 7919 + 13), k = Math.min(48, 5 + Math.round(m / 9)), fade = 40 / (k * 4 + 20) + 0.6, wisps = [];
        for (let j = 0; j < k; j++) {
          const op = (0.05 + rnd() * 0.05) * fade, s = sprite(this.cloudTex[j % 4], op);
          s.material.rotation = rnd() * 6.2832;
          wisps.push({ s, i: members[g][Math.floor(rnd() * m)], at: [gauss() * 0.35, gauss() * 0.25, gauss() * 0.35] as [number, number, number], k: (2.4 + rnd() * 1.8) * 1.5, op, r: 40 });
        }
        this.clouds.push({ g, core: sprite(this.glow, 0.07), wisps });
      });
    }
    for (const c of this.clouds) {
      const g = colors[c.g] || [1, 1, 1], l = (g[0] + g[1] + g[2]) / 3, rich = (v: number) => Math.max(0, Math.min(1, l + (v - l) * 1.6));
      const col = new Color(rich(g[0]), rich(g[1]), rich(g[2]));
      c.core.material.color.copy(col); for (const w of c.wisps) w.s.material.color.copy(col);
    }
    if (!same || fresh) this.placeClouds(true);
    this.need();
  }

  private thin() {
    if (!this.clouds.length || light()) return;
    const cam = this.camera.position, fade = (s: Sprite) => Math.max(0, Math.min(1, (cam.distanceTo(s.position) - s.scale.x * 0.12) / (s.scale.x * 0.5)));
    for (const c of this.clouds) {
      const f = fade(c.core); c.core.material.opacity = 0.07 * f; c.core.visible = f > 0.01;
      for (const w of c.wisps) { const g = fade(w.s); w.s.material.opacity = w.op * g; w.s.visible = g > 0.01; }
    }
  }

  private placeClouds(force = false) {
    if (!this.clouds.length) return;
    const G = this.clouds.reduce((m, c) => Math.max(m, c.g + 1), 0), sum = new Float64Array(G * 4), p = this.pos, of = this.cloudOf, n = Math.min(this.n, of.length);
    for (let i = 0; i < n; i++) { const g = of[i]; if (g >= 0 && g < G) { sum[g * 4] += p[i * 3]; sum[g * 4 + 1] += p[i * 3 + 1]; sum[g * 4 + 2] += p[i * 3 + 2]; sum[g * 4 + 3]++; } }
    const spread = new Float64Array(G);
    for (let i = 0; i < n; i++) {
      const g = of[i], m = g >= 0 && g < G ? sum[g * 4 + 3] : 0; if (!m) continue;
      spread[g] += (p[i * 3] - sum[g * 4] / m) ** 2 + (p[i * 3 + 1] - sum[g * 4 + 1] / m) ** 2 + (p[i * 3 + 2] - sum[g * 4 + 2] / m) ** 2;
    }
    const now = performance.now(), size = force || !this.cloudMine.length || now - this.cloudSized > 330;
    if (size) {
      this.cloudSized = now;
      if (this.cloudMine.length !== G) {
        const mine: number[][] = Array.from({ length: G }, () => []);
        for (let i = 0; i < n; i++) { const g = of[i]; if (g >= 0 && g < G) mine[g].push(i); }
        this.cloudMine = mine.map((l) => Int32Array.from(l));
      }
    }
    for (const c of this.clouds) {
      const m = sum[c.g * 4 + 3]; if (!m) continue;
      const cx = sum[c.g * 4] / m, cy = sum[c.g * 4 + 1] / m, cz = sum[c.g * 4 + 2] / m, s = Math.max(22, Math.sqrt(spread[c.g] / (3 * m)));
      const q = Math.min(m - 1, Math.max(6, Math.round(m / Math.max(1, c.wisps.length)))), list = this.cloudMine[c.g];
      let local = 0;
      if (this.cloudD.length < list.length) this.cloudD = new Float64Array(list.length);
      for (const w of c.wisps) {
        const a = w.i * 3;
        if (size) {
          const d = this.cloudD;
          for (let k = 0; k < list.length; k++) { const j = list[k] * 3; d[k] = (p[j] - p[a]) ** 2 + (p[j + 1] - p[a + 1]) ** 2 + (p[j + 2] - p[a + 2]) ** 2; }
          w.r = Math.max(40, Math.min(Math.max(40, s), Math.sqrt(kth(d, list.length, q)) * 0.7));
        }
        const r = w.r; local += r;
        w.s.position.set(p[a] + w.at[0] * r, p[a + 1] + w.at[1] * r, p[a + 2] + w.at[2] * r); w.s.scale.set(w.k * r, w.k * r, 1);
      }
      const r = c.wisps.length ? local / c.wisps.length : s;
      c.core.position.set(cx, cy, cz); c.core.scale.set(r * 2.6, r * 2.6, 1);
    }
  }

  sized() { const a = this.pgeo.getAttribute("size"); if (a) a.needsUpdate = true; this.need(); }
  looked() {
    for (const k of ["color", "size", "alpha", "fx", "shape"]) { const a = this.pgeo.getAttribute(k); if (a) a.needsUpdate = true; }
    const C = this.lcol, D = this.dcol, V = this.vis, m = this.pairs.length / 2; let k = 0;
    for (let e = 0; e < m; e++) {
      if (C[e * 8 + 3] <= 0.001 && C[e * 8 + 7] <= 0.001) continue;
      V[k] = e; for (let j = 0; j < 8; j++) D[k * 8 + j] = C[e * 8 + j]; k++;
    }
    this.nvis = k; this.lgeo.setDrawRange(0, k * 2);
    const lc = this.lgeo.getAttribute("color") as BufferAttribute;
    if (lc && k) { lc.clearUpdateRanges(); lc.addUpdateRange(0, k * 8); lc.needsUpdate = true; }
    this.moved(); this.need();
  }
  setLabels(list: Label[]) { this.labels = list.slice().sort((a, b) => a.rank - b.rank); this.need(); }

  at(i: number) {
    const a = this.project(this.pos[i * 3], this.pos[i * 3 + 1], this.pos[i * 3 + 2]);
    if (!a) return null;
    const f = this.host.clientHeight / (2 * Math.tan(this.camera.fov * Math.PI / 360));
    return { x: a.x, y: a.y, depth: a.depth, r: this.size[i] * 0.3 * f / a.depth };
  }
  project(x: number, y: number, z: number) {
    const v = this.v.set(x, y, z).applyMatrix4(this.camera.matrixWorldInverse), depth = -v.z;
    v.applyMatrix4(this.camera.projectionMatrix);
    if (depth <= 0 || v.z > 1) return null;
    return { x: (v.x + 1) / 2 * this.host.clientWidth, y: (1 - v.y) / 2 * this.host.clientHeight, depth };
  }
  screen(i: number) { const b = box(this.host), a = this.n > i ? this.at(i) : null; return a ? { x: a.x * b.z + b.left, y: a.y * b.z + b.top } : { x: 0, y: 0 }; }
  hit(x: number, y: number) {
    let best = -1, bd = 1e9;
    this.camera.updateMatrixWorld();
    for (let i = 0; i < this.n; i++) {
      if (this.alpha[i] <= 0.01) continue;
      const a = this.at(i); if (!a) continue;
      const d = Math.hypot(a.x - x, a.y - y), score = d + a.depth * 1e-4;
      if (d < Math.max(5, a.r) + 4 && score < bd) { bd = score; best = i; }
    }
    return best;
  }

  distFor(r: number) {
    const v = this.camera.fov * Math.PI / 360, hz = Math.atan(Math.tan(v) * this.camera.aspect * (1 - this.lead() / Math.max(1, this.host.clientWidth)));
    return Math.max(30, r / Math.sin(Math.min(v, hz)) * 1.18);
  }
  bounds() {
    const p = this.pos, n = this.n;
    if (!n) return { c: new Vector3(), r: 100 };
    const lo = [Infinity, Infinity, Infinity], hi = [-Infinity, -Infinity, -Infinity];
    for (let i = 0; i < n; i++) for (let d = 0; d < 3; d++) { const v = p[i * 3 + d]; if (v < lo[d]) lo[d] = v; if (v > hi[d]) hi[d] = v; }
    const c = new Vector3((lo[0] + hi[0]) / 2, (lo[1] + hi[1]) / 2, (lo[2] + hi[2]) / 2);
    let r = 0; for (let i = 0; i < n; i++) r = Math.max(r, Math.hypot(p[i * 3] - c.x, p[i * 3 + 1] - c.y, p[i * 3 + 2] - c.z) + this.size[i] * 0.3);
    return { c, r: Math.max(r, 20) };
  }
  private go(t: Vector3, dist: number, ms: number) {
    const c = this.controls, dir = this.camera.position.clone().sub(c.target);
    this.zoomGoal = 0;
    if (dir.lengthSq() < 1e-6) dir.set(0, 0, 1);
    const p = t.clone().addScaledVector(dir.normalize(), dist);
    if (this.hooks.still() || ms <= 0) { c.target.copy(t); this.camera.position.copy(p); this.anim = null; c.update(); this.need(); return; }
    this.anim = { t0: performance.now(), dur: ms, t: [c.target.clone(), t.clone()], p: [this.camera.position.clone(), p] };
    this.need();
  }
  fit(ms = 700) { const b = this.bounds(); this.mine = false; this.go(b.c, this.distFor(b.r), ms); }
  frameAt(c: ArrayLike<number>, r: number, ms = 800) { this.mine = true; this.go(new Vector3(c[0], c[1], c[2]), this.distFor(r), ms); }
  orbit() { const t = this.controls.target; return { t: [t.x, t.y, t.z], d: this.camera.position.distanceTo(t), cam: [this.camera.position.x, this.camera.position.y, this.camera.position.z] }; }
  flyTo(i: number, ms = 900) {
    if (i < 0 || i >= this.n) return;
    this.mine = true;
    this.go(new Vector3(this.pos[i * 3], this.pos[i * 3 + 1], this.pos[i * 3 + 2]),
      Math.max(40, Math.min(this.camera.position.distanceTo(this.controls.target), this.distFor(this.bounds().r) * 0.28)), ms);
  }
  private follow(dt: number) {
    if (this.mine || this.anim || !this.n) return false;
    const b = this.bounds(), c = this.controls, want = this.distFor(b.r), dir = this.camera.position.clone().sub(c.target), d = dir.length() || 1;
    dir.divideScalar(d);
    const near = Math.abs(want - d) < want * 0.004 && c.target.distanceTo(b.c) < want * 0.002;
    const k = this.hooks.still() || near ? 1 : 1 - Math.pow(0.92, dt > 0 ? dt / 16.667 : 1);
    c.target.lerp(b.c, k); this.camera.position.copy(c.target).addScaledVector(dir, d + (want - d) * k);
    return !near;
  }

  setInset(px: number) { px = Math.max(0, Math.round(px)); if (px !== this.insetTo) { this.insetTo = px; this.need(); } }
  private slide(dt: number) {
    if (this.inset === this.insetTo) return false;
    const d = this.insetTo - this.inset, k = this.hooks.still() || Math.abs(d) < 0.5 ? 1 : 1 - Math.pow(0.85, dt > 0 ? dt / 16.667 : 1);
    this.inset = k === 1 ? this.insetTo : this.inset + d * k;
    this.view(); return this.inset !== this.insetTo;
  }
  private lead() { return Math.max(0, -this.host.offsetLeft); }
  private view() {
    const w = Math.max(1, this.host.clientWidth), h = Math.max(1, this.host.clientHeight);
    const off = this.inset - this.lead();
    if (off) this.camera.setViewOffset(w, h, off / 2, 0, w, h); else this.camera.clearViewOffset();
    this.camera.updateProjectionMatrix();
  }

  need() { this.asked = true; this.ask(); }
  private ask() { if (!this.raf && this.hooks.seen()) this.raf = requestAnimationFrame((t) => this.frame(t)); }
  needLabels() {
    if (this.raf || this.lraf || !this.hooks.seen()) return;
    this.lraf = requestAnimationFrame(() => { this.lraf = 0; if (!this.raf && this.hooks.seen()) { this.camera.updateMatrixWorld(); this.place(); } });
  }
  get waiting() { return !!this.raf; }
  sleep() { for (const id of [this.raf, this.lraf, this.hraf]) if (id) cancelAnimationFrame(id); this.raf = this.lraf = this.hraf = 0; }

  private frame(now: number) {
    this.raf = 0; this.frames++;
    const asked = this.asked; this.asked = false;
    const dt = Math.min(100, Math.max(0, now - (this.then || now))); this.then = now;
    if (!this.hooks.seen()) return;
    const still = this.hooks.still(); this.controls.enableDamping = !still;
    const st = this.hooks.step(now), moving = st > 0;
    if (moving) this.moved();
    if (!moving && this.wasMoving) this.placeClouds(true);
    this.wasMoving = moving;
    if (st === 2) { this.ask(); return; }
    let flying = false;
    if (this.anim) {
      const a = this.anim, t = Math.min(1, (now - a.t0) / a.dur), e = ease(t);
      this.controls.target.lerpVectors(a.t[0], a.t[1], e); this.camera.position.lerpVectors(a.p[0], a.p[1], e);
      if (t >= 1) this.anim = null; else flying = true;
    }
    const zooming = this.zoom(dt, still), easing = this.follow(dt) || this.slide(dt);
    this.controls.dampingFactor = still ? this.baseDamping : 1 - Math.pow(1 - this.baseDamping, (dt || 16.667) / 16.667);
    const turning = this.controls.update();
    const pulsing = !still && (!light() || this.hooks.pulsing());
    const busy = moving || flying || easing || turning || zooming;
    this.draw(now, busy || asked || !pulsing || now - this.placed > 250);
    if (busy || pulsing) this.ask();
  }

  private zoom(dt: number, still: boolean) {
    if (!this.zoomGoal) return false;
    const t = this.controls.target, v = this.v.copy(this.camera.position).sub(t), d = v.length() || 1, g = this.zoomGoal;
    let nd = still ? g : d + (g - d) * (1 - Math.exp(-dt / 70));
    if (Math.abs(nd - g) < g * 0.002) { nd = g; this.zoomGoal = 0; }
    this.camera.position.copy(t).addScaledVector(v, nd / d);
    return true;
  }
  private draw(now: number, layout = true) {
    this.thin();
    this.setU("uTime", now / 1000); this.setU("uStill", this.hooks.still() ? 1 : 0);
    this.renderer.render(this.scene, this.camera);
    if (layout) { this.place(); this.placed = now; }
    this.drawn++;
  }

  private place() {
    const taken: number[][] = [], seen = new Set<string>(), named = new Set<number>(), W = this.host.clientWidth, H = this.host.clientHeight;
    const f = H / (2 * Math.tan(this.camera.fov * Math.PI / 360));
    this.camera.updateMatrixWorld();
    const more = this.hooks.labels ? this.hooks.labels() : [];
    const all = more.length ? this.labels.concat(more).sort((a, b) => a.rank - b.rank) : this.labels;
    const prep: { l: Label; key: string; a: { x: number; y: number; depth: number; r?: number }; o: number; tag: HTMLDivElement }[] = [], needSize: HTMLDivElement[] = [];
    for (const l of all) {
      const o = l.o ?? 1;
      if (o < 0.02 || (!l.p && l.i >= this.n)) continue;
      const key = l.key || `${l.cls}|${l.i}`;
      if (seen.has(key) || (!l.p && named.has(l.i))) continue;
      const a = l.p ? this.project(l.p[0], l.p[1], l.p[2]) : this.at(l.i);
      if (!a || a.x < -200 || a.x > W + 200 || a.y < -100 || a.y > H + 100) continue;
      let tag = this.tags.get(key);
      if (!tag) { tag = document.createElement("div"); tag.style.opacity = "0"; tag.setAttribute("aria-hidden", "true"); this.overlay.appendChild(tag); this.tags.set(key, tag); }
      const cls = "g3-l " + l.cls.split(" ").map((c) => "l-" + c).join(" ") + (l.key && this.hooks.label ? " g3-hit" : "");
      const said = l.text + (l.sub ? "\n" + l.sub : "");
      if (tag.dataset.said !== said || tag.className !== cls) {
        tag.textContent = l.text; tag.dataset.said = said; tag.className = cls; tag.dataset.w = ""; if (l.key) tag.dataset.key = l.key; if (l.title) tag.title = l.title;
        if (l.sub) tag.appendChild(Object.assign(document.createElement("small"), { textContent: l.sub }));
        if (l.key && this.hooks.label) { tag.tabIndex = 0; tag.setAttribute("role", "button"); tag.removeAttribute("aria-hidden"); tag.setAttribute("aria-label", l.title || l.text); }
      }
      if (!tag.dataset.w) needSize.push(tag);
      seen.add(key); if (!l.p) named.add(l.i);
      prep.push({ l, key, a, o, tag });
    }
    for (const tag of needSize) { tag.dataset.w = String(tag.offsetWidth); tag.dataset.h = String(tag.offsetHeight); }
    const shown = new Set<string>();
    for (const { l, key, a, o, tag } of prep) {
      const w = +tag.dataset.w!, h = +tag.dataset.h!, x0 = a.x - w / 2, up = l.p && l.pr ? l.pr * f / a.depth : 0;
      const y0 = l.p ? (up && up < H * 0.28 ? a.y - up - h - 2 : a.y - h / 2) : a.y + Math.min(40, Math.max(3, (a as any).r)) + 4;
      if (l.rank > 0 && taken.some((t) => x0 < t[2] && x0 + w > t[0] && y0 < t[3] && y0 + h > t[1])) continue;
      taken.push([x0 - 8, y0 - 5, x0 + w + 8, y0 + h + 5]);
      tag.style.transform = `translate(${Math.round(x0)}px,${Math.round(y0)}px)`;
      if ((tag.style.color || "") !== (l.color || "")) tag.style.color = l.color || "";
      const op = String(Math.round(o * 100) / 100);
      if (tag.style.opacity !== op) tag.style.opacity = op;
      shown.add(key);
    }
    for (const [key, tag] of this.tags) {
      if (shown.has(key)) continue;
      if (tag === document.activeElement) { if (tag.style.opacity !== "0") tag.style.opacity = "0"; continue; }
      tag.remove(); this.tags.delete(key);
    }
  }

  private lastW = 0;
  private lastH = 0;
  private lastPr = 0;

  private resize() {
    const cw = this.host.clientWidth, ch = this.host.clientHeight;
    if (!cw || !ch) return;
    const w = Math.max(1, cw), h = Math.max(1, ch), pr = Math.min(2, this.hooks.density());
    if (w === this.lastW && h === this.lastH && pr === this.lastPr) return;
    this.lastW = w; this.lastH = h; this.lastPr = pr;
    this.renderer.setPixelRatio(pr); this.renderer.setSize(w, h, false);
    this.camera.aspect = w / h; this.view();
    const scale = h * pr / (2 * Math.tan(this.camera.fov * Math.PI / 360));
    this.setU("uScale", scale); this.setU("uPr", pr);
    this.need();
  }

  private events() {
    const on = (t: EventTarget, name: string, f: (ev: any) => void, how?: AddEventListenerOptions) => { t.addEventListener(name, f, how); this.off.push(() => t.removeEventListener(name, f, how)); };
    const where = (ev: MouseEvent) => { const b = box(this.host); return { x: (ev.clientX - b.left) / b.z, y: (ev.clientY - b.top) / b.z }; };
    const hitLabel = (ev: Event) => {
      const t = (ev.target as HTMLElement).closest?.(".g3-hit") as HTMLElement | null;
      if (t?.dataset.key && this.hooks.label) { ev.preventDefault(); this.hooks.label(t.dataset.key); }
    };
    on(this.canvas, "pointerdown", (ev: PointerEvent) => { if (ev.button === 0) this.down = { ...where(ev), moved: false }; });
    on(this.canvas, "pointermove", (ev: PointerEvent) => {
      const p = where(ev); this.pointer = p;
      if (this.down) { if (Math.hypot(p.x - this.down.x, p.y - this.down.y) > 4) this.down.moved = true; return; }
      if (ev.buttons) return;
      if (this.hooks.labels) this.needLabels();
      if (!this.hraf) this.hraf = requestAnimationFrame(() => {
        this.hraf = 0; const pt = this.pointer;
        if (!pt || this.down || this.gone) return;
        const i = this.hit(pt.x, pt.y);
        if (i !== this.hovered) { this.hovered = i; this.canvas.classList.toggle("over", i >= 0); this.hooks.hover(i); this.need(); }
      });
    });
    on(window, "pointerup", (ev: PointerEvent) => {
      const d = this.down; this.down = null;
      if (!d || d.moved || ev.button !== 0 || ev.target !== this.canvas) return;
      const p = where(ev), i = this.hit(p.x, p.y); if (i >= 0) this.hooks.pick(i);
    });
    on(window, "blur", () => { this.down = null; });
    on(this.overlay, "click", hitLabel);
    on(this.overlay, "keydown", (ev: KeyboardEvent) => { if (ev.key === "Enter" || ev.key === " ") hitLabel(ev); });
    on(this.overlay, "focusout", () => this.needLabels());
    on(this.overlay, "dblclick", (ev: MouseEvent) => { if ((ev.target as HTMLElement).closest?.(".g3-hit")) ev.stopPropagation(); });
    on(this.overlay, "wheel", (ev: WheelEvent) => { ev.preventDefault(); this.canvas.dispatchEvent(new WheelEvent("wheel", ev)); }, { passive: false });
    on(this.canvas, "pointerleave", () => {
      this.pointer = null; if (this.hooks.labels) this.needLabels();
      if (this.hovered >= 0 && !this.down) { this.hovered = -1; this.canvas.classList.remove("over"); this.hooks.hover(-1); this.need(); }
    });
    on(this.canvas, "dblclick", () => this.fit());
    on(this.canvas, "wheel", (ev: WheelEvent) => {
      ev.preventDefault(); ev.stopPropagation(); this.mine = true; this.anim = null;
      const dy = ev.deltaY * (ev.deltaMode === 1 ? 16 : ev.deltaMode === 2 ? 100 : 1) * (ev.ctrlKey ? 10 : 1);
      if (!dy) return;
      const c = this.controls, now = this.zoomGoal || this.camera.position.distanceTo(c.target);
      this.zoomGoal = Math.min(c.maxDistance, Math.max(c.minDistance, now * Math.pow(0.95, -c.zoomSpeed * dy * 0.01)));
      this.need();
    }, { passive: false });
    const ro = new ResizeObserver(() => this.resize()); ro.observe(this.host); this.off.push(() => ro.disconnect());
    on(window, "themechange", () => this.theme());
    let mq: MediaQueryList | null = null;
    const moved = () => { this.resize(); density(); };
    const density = () => { mq?.removeEventListener("change", moved); mq = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`); mq.addEventListener("change", moved); };
    density(); this.off.push(() => { mq?.removeEventListener("change", moved); mq = null; });
  }

  dispose() {
    this.gone = true; this.sleep();
    this.off.forEach((f) => f()); this.off = [];
    this.controls.dispose(); this.glow.dispose();
    this.clearClouds(); this.cloudTex.forEach((t) => t.dispose()); this.cloudTex = [];
    for (const g of [this.pgeo, this.lgeo, this.sgeo]) g.dispose();
    for (const m of [this.pmat, this.lmat, this.smat]) m.dispose();
    this.renderer.dispose(); this.renderer.forceContextLoss();
    this.canvas.remove(); this.overlay.remove(); this.tags.clear();
  }
}
