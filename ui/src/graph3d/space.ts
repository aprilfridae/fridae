/* One 3D view: a cloud of glowing points and the faint lines between them, under a camera the pointer moves. Drag
   turns the camera round the middle (the right button, or two fingers, slides it), the wheel brings it nearer or
   further, and a double-click fits everything in view again. Names are sharp HTML text laid over the picture.
   It draws only while something changes: the layout settling, the camera moving or easing somewhere, or a point
   pulsing; and on the dark theme, where its sky is space with nebulas round each group of points, while its stars
   twinkle (25 times a second, on a timer between, and not at all with less motion asked for). Nothing turns by itself. With nothing to do no frame is asked for at all (`raf` 0), and with the view out
   of sight (`seen()` false) none is asked for even then.
   Every point is in one geometry and every line in another, so 1,500 notes and their links are two draws. */
import * as THREE from "three";
import { OrbitControls } from "../../vendor/three/addons/OrbitControls.js";
import { cloudTexture, glowTexture, light, type RGB } from "./look";

export type Hooks = {
  seen(): boolean;                  /* the view is in front and the window can be seen */
  still(): boolean;                 /* less motion is asked for: nothing drifts, pulses or flies */
  density(): number;                /* canvas pixels per page pixel */
  step(now: number): number;        /* move the layout on: 1 while it moves, 0 at rest, 2 still moving but not to be drawn yet */
  pulsing(): boolean;               /* something pulses (only asked when motion is allowed) */
  pick(i: number): void;            /* a press on point i, without dragging */
  hover(i: number): void;           /* the pointer is over point i now (-1: over nothing) */
  labels?(): Label[];               /* more names, asked for each time the picture is drawn (they follow the camera) */
  label?(key: string): void;        /* a press on a name that can be pressed (its `key`) */
};
/* A name over the picture: over point `i`, or at `p` (x, y, z, for a cluster's name: just over the top of a ball of
   radius `pr` round that place, or on its middle when the ball fills much of the view).
   `o`: how clearly it shows (0 to 1, fading with the camera's distance); `key`: it can be pressed. The names are
   placed most important (lowest rank) first, and one that would lie across a name already placed is left out. */
export type Label = { i: number; text: string; cls: string; rank: number; p?: ArrayLike<number>; pr?: number; o?: number; key?: string; title?: string; color?: string; sub?: string };

/* the far stars of the sky; on the dark theme each twinkles a little at its own pace (`ph`), unless less motion is asked
   for (`uTw` 0) */
const SVERT = `
attribute float size; attribute vec3 color; attribute float alpha; attribute vec2 fx; attribute float ph;
uniform float uTime; uniform float uScale; uniform float uStill; uniform float uPr; uniform float uTw;
varying vec3 vColor; varying float vAlpha; varying float vRing;
void main() {
  vec4 mv = modelViewMatrix * vec4(position, 1.0);
  float p = fx.x * (uStill > 0.5 ? 0.6 : 0.5 + 0.5 * sin(uTime * 2.4));
  float tw = uTw * (1.0 - uStill) * 0.3 * sin(uTime * (0.8 + fract(ph * 7.31) * 2.2) + ph * 6.2832);
  gl_PointSize = clamp(size * (1.0 + 0.55 * p + tw) * uScale / max(-mv.z, 0.001), 1.5 * uPr, 160.0 * uPr);
  vColor = color; vAlpha = alpha * (1.0 + 0.6 * p) * (1.0 + tw); vRing = fx.y;
  gl_Position = projectionMatrix * mv;
}`;
const SFRAG = `
uniform sampler2D uMap; uniform float uLight;
varying vec3 vColor; varying float vAlpha; varying float vRing;
void main() {
  float r = length(gl_PointCoord - 0.5) * 2.0;
  if (r > 1.0) discard;
  float glow = texture2D(uMap, gl_PointCoord).a;
  float core = smoothstep(0.36, 0.24, r);
  float ring = vRing * smoothstep(0.09, 0.0, abs(r - 0.7));
  vec3 col = mix(vColor, vec3(1.0), core * 0.22 * (1.0 - uLight));
  float a = uLight > 0.5 ? max(core, glow * 0.35) : max(core * 0.9, glow * 0.6);
  col = mix(col, uLight > 0.5 ? vColor * 0.55 : vec3(1.0), ring * 0.7);   /* a ring: white on the dark theme, deep on the light */
  gl_FragColor = vec4(col, min(1.0, (a + ring) * vAlpha));
}`;
/* the points: a soft dot in its own colour (a diamond for a skill), with a ring when asked. A point drawn small (far
   off) is drawn solid, so a far cluster keeps its colour instead of fading to a few dim specks; none is drawn under
   3.5 px. */
const VERT = `
attribute float size; attribute vec3 color; attribute float alpha; attribute vec2 fx; attribute float shape; attribute float seed;
uniform float uTime; uniform float uScale; uniform float uStill; uniform float uPr; uniform float uTw;
varying vec3 vColor; varying float vAlpha; varying float vRing; varying float vShape; varying float vPx;
void main() {
  vec4 mv = modelViewMatrix * vec4(position, 1.0);
  float p = fx.x * (uStill > 0.5 ? 0.6 : 0.5 + 0.5 * sin(uTime * 2.4));
  /* (a star twinkles at its own pace, from its own fixed seed: worked out from where it is, a point still finding its
     place took a new pace and phase every frame, and flickered fast until it came to rest) */
  float ph = seed;
  float tw = uTw * (1.0 - uStill) * 0.32 * sin(uTime * (0.9 + fract(ph * 7.31) * 2.2) + ph * 6.2832);
  gl_PointSize = clamp(size * (1.0 + 0.55 * p + tw) * uScale / max(-mv.z, 0.001), 3.5 * uPr, 160.0 * uPr);
  vColor = color; vAlpha = alpha * (1.0 + 0.6 * p) * (1.0 + 0.8 * tw); vRing = fx.y; vShape = shape; vPx = gl_PointSize / uPr;
  gl_Position = projectionMatrix * mv;
}`;
const FRAG = `
uniform sampler2D uMap; uniform float uLight;
varying vec3 vColor; varying float vAlpha; varying float vRing; varying float vShape; varying float vPx;
void main() {
  vec2 q = gl_PointCoord - 0.5;
  float r = vShape > 0.5 ? (abs(q.x) + abs(q.y)) * 1.7 : length(q) * 2.0;
  if (r > 1.0) discard;
  float soft = texture2D(uMap, vec2(0.5 + 0.5 * r, 0.5)).a;
  float small = clamp((12.0 - vPx) / 8.0, 0.0, 1.0);
  float core = smoothstep(0.5 + 0.45 * small, 0.36 + 0.4 * small, r);
  float ring = vRing * smoothstep(0.09, 0.0, abs(r - 0.72));
  float a = max(core * (uLight > 0.5 ? 1.0 : 0.92), soft * 0.12);
  /* On the night sky a note is a star: light added, a white-hot middle in a soft glow of its colour, with faint glints
     across it, whatever its size. */
  /* (a skill is a star too, with longer, brighter glints) */
  if (uLight < 0.5) {
    r = length(q) * 2.0;
    float c2 = exp(-r * r * 16.0), halo = exp(-r * 4.0) * 0.4;
    float sp = (vShape > 0.5 ? 0.6 : 0.25) * (exp(-abs(q.x) * 70.0) * exp(-abs(q.y) * 5.5) + exp(-abs(q.y) * 70.0) * exp(-abs(q.x) * 5.5));
    vec3 star = mix(mix(vColor, vec3(1.0), 0.45), vec3(1.0), clamp(c2 * 0.7 + sp * 0.5, 0.0, 1.0));
    gl_FragColor = vec4(mix(star, vec3(1.0), ring * 0.7), min(1.0, (c2 + halo + sp) * (1.0 - smoothstep(0.7, 1.0, r)) + ring) * vAlpha);
    return;
  }
  vec3 col = mix(vColor, uLight > 0.5 ? vColor * 0.55 : vec3(1.0), ring * 0.7);   /* a ring: white on the dark theme, deep on the light */
  gl_FragColor = vec4(col, min(1.0, (a + ring) * vAlpha));
}`;
const LVERT = `attribute vec4 color; varying vec4 vColor; void main() { vColor = color; gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0); }`;
const LFRAG = `varying vec4 vColor; void main() { gl_FragColor = vColor; }`;

/* The view's space in the page: its width and height in the page's own px (which the text-size setting scales),
   where it starts in the window, and that scale. Engines disagree on whether an element's rectangle is already
   scaled when the text size is not 100% (its offsetWidth never is), so the rectangle is compared with the offset
   width and brought to window px either way. */
export function box(el: HTMLElement) {
  const r = el.getBoundingClientRect(), z = parseFloat(document.documentElement.style.zoom) || 1;
  const ratio = el.offsetWidth ? r.width / el.offsetWidth : 1, scaled = Math.abs(ratio - z) <= Math.abs(ratio - 1), up = scaled ? 1 : z;
  return { z, left: r.left * up, top: r.top * up, width: r.width * up / z, height: r.height * up / z };
}

/* the k-th smallest of the first n numbers of `a` (0: the smallest), reordering them; in about n steps, not a sort */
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
  host: HTMLElement; canvas: HTMLCanvasElement; hooks: Hooks;
  renderer: THREE.WebGLRenderer; scene = new THREE.Scene(); camera: THREE.PerspectiveCamera; controls: any;
  /* the points: their places (the layout's own array), colours, sizes, brightness and effects (pulse, ring) */
  n = 0; pos = new Float32Array(0); col = new Float32Array(0); size = new Float32Array(0); alpha = new Float32Array(0); fx = new Float32Array(0); shape = new Float32Array(0); seed = new Float32Array(0);
  pairs = new Uint32Array(0); lcol = new Float32Array(0); private lpos = new Float32Array(0);
  /* only the lines that can be seen are drawn (most of a big vault's links are left out at rest): which ones (`vis`,
     `nvis` of them), and their colours as drawn */
  private vis = new Uint32Array(0); private nvis = 0; private dcol = new Float32Array(0);
  private pgeo = new THREE.BufferGeometry(); private lgeo = new THREE.BufferGeometry(); private sgeo = new THREE.BufferGeometry();
  private glow = glowTexture(); private pmat: THREE.ShaderMaterial; private lmat: THREE.ShaderMaterial; private smat: THREE.ShaderMaterial;
  private points: THREE.Points; private lines: THREE.LineSegments; private stars: THREE.Points;
  private icons: { i: number; sprite: THREE.Sprite; spin: boolean; scale: number }[] = [];
  /* the nebulas (dark theme): a few soft wisps of coloured gas round each group of points, a category of the Knowledge
     map or a project of the Chats graph, following its points as they settle. `cloudOf`: each point's group (-1:
     none); each wisp's place and size are in units of how far its group's points reach round their middle. */
  private clouds: { g: number; core: THREE.Sprite; wisps: { s: THREE.Sprite; i: number; at: [number, number, number]; k: number; op: number; r: number }[] }[] = [];
  private cloudMine: Int32Array[] = []; private cloudSized = 0; private cloudD = new Float64Array(0); private wasMoving = false;
  private cloudOf = new Int32Array(0); private cloudSig = ""; private cloudTex: THREE.Texture[] = [];
  /* the sky's stars as drawn on the dark theme: their colours and brightness (the light theme draws fewer, in one ink) */
  private starCol = new Float32Array(0); private starA = new Float32Array(0);
  private iconTex: THREE.Texture | null = null; private gone = false;   /* gone: dispose() has run */
  private overlay: HTMLDivElement; private labels: Label[] = []; private tags = new Map<string, HTMLDivElement>();
  /* where the pointer is over the view (page px), or null; and a frame that only moves the names */
  pointer: { x: number; y: number } | null = null; private lraf = 0; private hraf = 0;
  /* the camera easing somewhere (a fit, or a flight to a point), and whether the user has moved it themselves */
  private anim: null | { t0: number; dur: number; t: [THREE.Vector3, THREE.Vector3]; p: [THREE.Vector3, THREE.Vector3] } = null;
  mine = false;
  /* px on the right covered by a panel: the view's middle (what the camera looks at) moves to the middle of the
     part left uncovered, easing there (`inset` now, `insetTo` where it goes) */
  private inset = 0; private insetTo = 0;
  raf = 0; private tm = 0; private asked = false; private zoomGoal = 0; private then = 0; private lastInput = 0; frames = 0; drawn = 0; private last = 0; private down: null | { x: number; y: number; moved: boolean } = null; hovered = -1;
  private off: (() => void)[] = [];
  private v = new THREE.Vector3();

  constructor(host: HTMLElement, hooks: Hooks) {
    this.host = host; this.hooks = hooks;
    this.canvas = document.createElement("canvas"); this.canvas.className = "g3-canvas";
    this.overlay = document.createElement("div"); this.overlay.className = "g3-labels";
    this.canvas.tabIndex = -1;   /* focus goes here when a focused name leaves the view */
    host.prepend(this.overlay); host.prepend(this.canvas);
    /* (smoothed edges only on a coarse screen: a sharp one's pixels are already too small to see steps, and smoothing
       there costs four times the drawing) */
    try { this.renderer = new THREE.WebGLRenderer({ canvas: this.canvas, antialias: (window.devicePixelRatio || 1) < 2, alpha: true, powerPreference: "low-power" }); }
    catch (e) { this.canvas.remove(); this.overlay.remove(); throw e; }   /* this window cannot draw in 3D */
    this.renderer.setClearColor(0x000000, 0);
    this.camera = new THREE.PerspectiveCamera(50, 1, 1, 40000);
    this.camera.position.set(0, 0, 600);
    const lit = light();
    this.pmat = new THREE.ShaderMaterial({ vertexShader: VERT, fragmentShader: FRAG, transparent: true, depthWrite: false, depthTest: false,
      uniforms: { uMap: { value: this.glow }, uTime: { value: 0 }, uScale: { value: 300 }, uStill: { value: 0 }, uPr: { value: 1 }, uLight: { value: lit ? 1 : 0 }, uTw: { value: 0 } } });
    this.lmat = new THREE.ShaderMaterial({ vertexShader: LVERT, fragmentShader: LFRAG, transparent: true, depthWrite: false, depthTest: false });
    this.smat = new THREE.ShaderMaterial({ vertexShader: SVERT, fragmentShader: SFRAG, transparent: true, depthWrite: false, depthTest: false,
      uniforms: { uMap: { value: this.glow }, uTime: { value: 0 }, uScale: { value: 300 }, uStill: { value: 1 }, uPr: { value: 1 }, uLight: { value: lit ? 1 : 0 }, uTw: { value: 0 } } });
    this.points = new THREE.Points(this.pgeo, this.pmat); this.lines = new THREE.LineSegments(this.lgeo, this.lmat); this.stars = new THREE.Points(this.sgeo, this.smat);
    for (const o of [this.points, this.lines, this.stars]) o.frustumCulled = false;
    this.lines.renderOrder = 0; this.stars.renderOrder = -1; this.points.renderOrder = 1;
    this.scene.add(this.stars, this.lines, this.points);
    this.makeStars(); this.theme();
    this.lastInput = performance.now();
    /* the camera: drag turns it round the middle, the right button slides it, the wheel brings it nearer */
    const c = this.controls = new OrbitControls(this.camera, this.canvas);
    c.enableDamping = !hooks.still(); c.enableZoom = false; c.dampingFactor = 0.12; c.rotateSpeed = 0.7; c.zoomSpeed = 0.9; c.minDistance = 4; c.maxDistance = 30000;
    c.addEventListener("change", () => this.need());
    c.addEventListener("start", () => { this.mine = true; this.anim = null; });
    this.events();
    this.resize();
  }

  /* The sky behind everything; it moves only with the camera. On the dark theme it is space as it is: black, not
     blue, and full of stars of every brightness, most of them white, some warm (yellow, a few orange) and a few a cool
     blue-white, more of the faint ones crowded in one band across the sky, as the Milky Way. The light theme keeps a
     few faint specks in one ink (the first `FEW`). */
  private makeStars() {
    const n = 5200, few = Space.FEW, p = new Float32Array(n * 3), col = new Float32Array(n * 3), size = new Float32Array(n), alpha = new Float32Array(n), fx = new Float32Array(n * 2), ph = new Float32Array(n);
    this.starCol = new Float32Array(n * 3); this.starA = new Float32Array(n);
    let seed = 7; const rnd = () => ((seed = (seed * 16807) % 2147483647) / 2147483647);
    const gauss = () => { let u = 0; while (!u) u = rnd(); return Math.sqrt(-2 * Math.log(u)) * Math.cos(6.2832 * rnd()); };
    /* the band's tilt across the sky */
    const tilt = new THREE.Matrix4().makeRotationFromEuler(new THREE.Euler(0.42, 0, 0.6)), v = new THREE.Vector3();
    for (let i = 0; i < n; i++) {
      const band = i >= few && rnd() < 0.4, r = 9000 + rnd() * 9000;
      if (band) { const a = rnd() * 6.2832, lat = gauss() * 0.12; v.set(Math.cos(a) * Math.cos(lat), Math.sin(lat), Math.sin(a) * Math.cos(lat)).applyMatrix4(tilt); }
      else { const u = rnd() * 2 - 1, a = rnd() * 6.2832, s = Math.sqrt(1 - u * u); v.set(Math.cos(a) * s, u, Math.sin(a) * s); }
      p[i * 3] = v.x * r; p[i * 3 + 1] = v.y * r; p[i * 3 + 2] = v.z * r;
      const bright = Math.pow(rnd(), band ? 7 : 4);
      size[i] = i < few ? 20 + rnd() * 50 : (band ? 12 : 14) + bright * 70;
      this.starA[i] = i < few ? 0.15 + rnd() * 0.35 : (band ? 0.08 : 0.12) + Math.min(0.75, bright * 1.2 + rnd() * 0.25);
      const w = rnd(), c = w < 0.06 ? [1, 0.78, 0.6] : w < 0.2 ? [1, 0.92, 0.8] : w < 0.28 ? [0.82, 0.88, 1] : [1, 0.98, 0.95];
      this.starCol.set(c, i * 3); ph[i] = rnd();
    }
    this.sgeo.setAttribute("position", new THREE.BufferAttribute(p, 3)); this.sgeo.setAttribute("color", new THREE.BufferAttribute(col, 3));
    this.sgeo.setAttribute("size", new THREE.BufferAttribute(size, 1)); this.sgeo.setAttribute("alpha", new THREE.BufferAttribute(alpha, 1)); this.sgeo.setAttribute("fx", new THREE.BufferAttribute(fx, 2));
    this.sgeo.setAttribute("ph", new THREE.BufferAttribute(ph, 1));
  }
  /* how many of the sky's stars the light theme draws */
  static FEW = 700;
  /* the colours changed (the theme): the sky's specks and the lines add light on the dark theme and are laid on like
     paint on the light one; the points are laid on like paint on both, so a crowd of them keeps its own colour
     instead of burning to white */
  theme() {
    const lit = light(), blend = lit ? THREE.NormalBlending : THREE.AdditiveBlending;
    for (const m of [this.smat, this.lmat]) { m.blending = blend; m.needsUpdate = true; }
    this.pmat.blending = THREE.NormalBlending; this.pmat.needsUpdate = true;
    this.pmat.uniforms.uLight.value = this.smat.uniforms.uLight.value = lit ? 1 : 0;
    const sc = this.sgeo.getAttribute("color") as THREE.BufferAttribute, sa = this.sgeo.getAttribute("alpha") as THREE.BufferAttribute;
    for (let i = 0; i < sc.count; i++) {
      if (lit) sc.setXYZ(i, 0.35, 0.38, 0.5); else sc.setXYZ(i, this.starCol[i * 3], this.starCol[i * 3 + 1], this.starCol[i * 3 + 2]);
      sa.setX(i, lit && i >= Space.FEW ? 0 : this.starA[i]);
    }
    sc.needsUpdate = true; sa.needsUpdate = true;
    this.smat.uniforms.uTw.value = this.pmat.uniforms.uTw.value = lit ? 0 : 1;
    /* (the notes are stars there too: their light added, as the sky's) */
    this.pmat.blending = lit ? THREE.NormalBlending : THREE.AdditiveBlending; this.pmat.needsUpdate = true;
    this.stars.visible = true;
    /* the dark theme's black of space behind it all; the nebulas only there */
    this.host.classList.toggle("g3-space", !lit);
    for (const c of this.clouds) { c.core.visible = !lit; for (const w of c.wisps) w.s.visible = !lit; }
    this.need();
  }

  /* The points from now on: `pos` is the layout's array (x, y, z each), the rest are made here to fill in. */
  setNodes(pos: Float32Array, n: number) {
    this.n = n; this.pos = pos;
    if (this.col.length !== n * 3) { this.col = new Float32Array(n * 3); this.size = new Float32Array(n).fill(4); this.alpha = new Float32Array(n).fill(1); this.fx = new Float32Array(n * 2); this.shape = new Float32Array(n); }
    const g = this.pgeo;
    g.setAttribute("position", new THREE.BufferAttribute(pos, 3)); g.setAttribute("color", new THREE.BufferAttribute(this.col, 3));
    g.setAttribute("size", new THREE.BufferAttribute(this.size, 1)); g.setAttribute("alpha", new THREE.BufferAttribute(this.alpha, 1)); g.setAttribute("fx", new THREE.BufferAttribute(this.fx, 2));
    g.setAttribute("shape", new THREE.BufferAttribute(this.shape, 1));
    if (this.seed.length !== n) { this.seed = new Float32Array(n); for (let i = 0; i < n; i++) { const x = Math.sin(i * 12.9898 + 4.1414) * 43758.5453; this.seed[i] = x - Math.floor(x); } }
    g.setAttribute("seed", new THREE.BufferAttribute(this.seed, 1));
    g.setDrawRange(0, n);
    this.hovered = -1;
  }
  /* the lines from now on: two point numbers each. Their colours (`lcol`, r g b a at each end) are filled in by the view. */
  setLinks(pairs: ArrayLike<number>) {
    this.pairs = Uint32Array.from(pairs as ArrayLike<number>);
    const m = this.pairs.length / 2;
    this.lpos = new Float32Array(m * 6); this.lcol = new Float32Array(m * 8); this.dcol = new Float32Array(m * 8); this.vis = new Uint32Array(m); this.nvis = 0;
    this.lgeo.setAttribute("position", new THREE.BufferAttribute(this.lpos, 3).setUsage(THREE.DynamicDrawUsage));
    this.lgeo.setAttribute("color", new THREE.BufferAttribute(this.dcol, 4).setUsage(THREE.DynamicDrawUsage));
    this.lgeo.setDrawRange(0, 0);
    this.moved();
  }
  /* the points moved: the lines follow, and so do the pictures on them */
  moved() {
    const p = this.pos, L = this.pairs, lp = this.lpos, V = this.vis;
    for (let k = 0; k < this.nvis; k++) {
      const e = V[k], a = L[e * 2] * 3, b = L[e * 2 + 1] * 3, o = k * 6;
      lp[o] = p[a]; lp[o + 1] = p[a + 1]; lp[o + 2] = p[a + 2]; lp[o + 3] = p[b]; lp[o + 4] = p[b + 1]; lp[o + 5] = p[b + 2];
    }
    const pa = this.pgeo.getAttribute("position"), la = this.lgeo.getAttribute("position") as THREE.BufferAttribute;
    if (pa) pa.needsUpdate = true;
    if (la && this.nvis) { la.clearUpdateRanges(); la.addUpdateRange(0, this.nvis * 6); la.needsUpdate = true; }
    for (const ic of this.icons) ic.sprite.position.set(p[ic.i * 3], p[ic.i * 3 + 1], p[ic.i * 3 + 2]);
    this.placeClouds();
  }
  /* The nebulas from now on: `of` is each point's group (-1: none), `colors` each group's colour. The wisps are made
     again only when the groups themselves change (how many points each has); otherwise only coloured again. */
  setClouds(of: ArrayLike<number>, colors: RGB[]) {
    /* (the same groups as before, as when only the pointer moved: only coloured again, nothing worked out anew) */
    let same = of.length === this.cloudOf.length;
    for (let i = 0; same && i < of.length; i++) if (of[i] !== this.cloudOf[i]) same = false;
    if (!same) { this.cloudOf = Int32Array.from(of as ArrayLike<number>); this.cloudMine = []; }
    const count = new Array(colors.length).fill(0);
    for (let i = 0; i < Math.min(this.n, this.cloudOf.length); i++) { const g = this.cloudOf[i]; if (g >= 0 && g < colors.length) count[g]++; }
    const sig = count.join(",");
    const fresh = sig !== this.cloudSig;
    if (fresh) {
      this.cloudSig = sig; this.cloudMine = [];
      for (const c of this.clouds) { this.scene.remove(c.core); c.core.material.dispose(); for (const w of c.wisps) { this.scene.remove(w.s); w.s.material.dispose(); } }
      this.clouds = [];
      if (!this.cloudTex.length) this.cloudTex = [0, 1, 2, 3].map((k) => cloudTexture(k + 1));
      const lit = light(), sprite = (map: THREE.Texture, op: number) => {
        const s = new THREE.Sprite(new THREE.SpriteMaterial({ map, transparent: true, opacity: op, blending: THREE.AdditiveBlending, depthWrite: false, depthTest: false }));
        s.renderOrder = -0.5; s.visible = !lit; this.scene.add(s); return s;
      };
      const members: number[][] = count.map(() => []);
      for (let i = 0; i < Math.min(this.n, this.cloudOf.length); i++) { const g = this.cloudOf[i]; if (g >= 0 && g < colors.length) members[g].push(i); }
      count.forEach((m, g) => {
        if (!m) return;
        /* (each group's wisps are the same every time: a seed of its own) */
        let x = g * 7919 + 13; const rnd = () => ((x = (x * 16807) % 2147483647) / 2147483647);
        const gauss = () => { let u = 0; while (!u) u = rnd(); return Math.sqrt(-2 * Math.log(u)) * Math.cos(6.2832 * rnd()); };
        /* (more wisps for more points, each fainter, so a big group's cloud is fuller, not brighter; each wisp hangs
           near one of the group's own points, so the cloud takes the group's shape) */
        const k = Math.min(48, 5 + Math.round(m / 9)), fade = 40 / (k * 4 + 20) + 0.6, wisps = [];
        for (let j = 0; j < k; j++) {
          const op = (0.05 + rnd() * 0.05) * fade, s = sprite(this.cloudTex[j % 4], op);
          s.material.rotation = rnd() * 6.2832;
          wisps.push({ s, i: members[g][Math.floor(rnd() * m)], at: [gauss() * 0.35, gauss() * 0.25, gauss() * 0.35] as [number, number, number], k: (2.4 + rnd() * 1.8) * 1.5, op, r: 40 });
        }
        this.clouds.push({ g, core: sprite(this.glow, 0.07), wisps });
      });
    }
    for (const c of this.clouds) {
      /* (the gas a little richer in colour than the stars, so light heaped up keeps its hue instead of going grey) */
      const g = colors[c.g] || [1, 1, 1], l = (g[0] + g[1] + g[2]) / 3, rich = (v: number) => Math.max(0, Math.min(1, l + (v - l) * 1.6));
      const col = new THREE.Color(rich(g[0]), rich(g[1]), rich(g[2]));
      c.core.material.color.copy(col); for (const w of c.wisps) w.s.material.color.copy(col);
    }
    if (!same || fresh) this.placeClouds(true);
    this.need();
  }
  /* A wisp the camera comes near (or into) fades away, so going close to a group of points never fills the view with
     fog: it is fully there only from about its own size away. */
  private thin() {
    if (!this.clouds.length || light()) return;
    const cam = this.camera.position, fade = (s: THREE.Sprite) => Math.max(0, Math.min(1, (cam.distanceTo(s.position) - s.scale.x * 0.12) / (s.scale.x * 0.5)));
    for (const c of this.clouds) {
      /* (one faded right out is not drawn at all: up close, a wisp round the camera would cover the whole view) */
      const f = fade(c.core); c.core.material.opacity = 0.07 * f; c.core.visible = f > 0.01;
      for (const w of c.wisps) { const g = fade(w.s); w.s.material.opacity = w.op * g; w.s.visible = g > 0.01; }
    }
  }
  /* each group's wisps by their points, as big as the group's points are spread (`s`: how far they lie from its middle
     along one direction, on the average); its glow in its middle */
  private placeClouds(force = false) {
    if (!this.clouds.length) return;
    const G = this.clouds.reduce((m, c) => Math.max(m, c.g + 1), 0), sum = new Float64Array(G * 4), p = this.pos, of = this.cloudOf;
    const n = Math.min(this.n, of.length);
    for (let i = 0; i < n; i++) { const g = of[i]; if (g < 0 || g >= G) continue; sum[g * 4] += p[i * 3]; sum[g * 4 + 1] += p[i * 3 + 1]; sum[g * 4 + 2] += p[i * 3 + 2]; sum[g * 4 + 3]++; }
    const spread = new Float64Array(G);
    for (let i = 0; i < n; i++) {
      const g = of[i]; if (g < 0 || g >= G || !sum[g * 4 + 3]) continue;
      const m = sum[g * 4 + 3]; spread[g] += (p[i * 3] - sum[g * 4] / m) ** 2 + (p[i * 3 + 1] - sum[g * 4 + 1] / m) ** 2 + (p[i * 3 + 2] - sum[g * 4 + 2] / m) ** 2;
    }
    /* (the clumps' sizes take a while to work out for a big group, and change slowly as the points settle: worked out
       again at most three times a second, and once more when the points come to rest; in between each wisp keeps its
       size and only follows its point) */
    const now = performance.now(), size = force || !this.cloudMine.length || now - this.cloudSized > 330;
    if (size) {
      this.cloudSized = now;
      if (this.cloudMine.length !== G) { const mine: number[][] = Array.from({ length: G }, () => []); for (let i = 0; i < n; i++) { const g = of[i]; if (g >= 0 && g < G) mine[g].push(i); } this.cloudMine = mine.map((l) => Int32Array.from(l)); }
    }
    for (const c of this.clouds) {
      const m = sum[c.g * 4 + 3]; if (!m) continue;
      const cx = sum[c.g * 4] / m, cy = sum[c.g * 4 + 1] / m, cz = sum[c.g * 4 + 2] / m, s = Math.max(22, Math.sqrt(spread[c.g] / (3 * m)));
      /* A big group lies in many clumps, so each wisp is only as big as the clump round its own point (how far its
         nearest few of the group lie), not the whole group: the cloud follows the clumps instead of one wide haze. */
      const q = Math.min(m - 1, Math.max(6, Math.round(m / Math.max(1, c.wisps.length)))), list = this.cloudMine[c.g];
      let local = 0;
      if (this.cloudD.length < list.length) this.cloudD = new Float64Array(list.length);
      for (const w of c.wisps) {
        const a = w.i * 3;
        if (size) {
          const d = this.cloudD;
          for (let k = 0; k < list.length; k++) { const j = list[k] * 3, dx = p[j] - p[a], dy = p[j + 1] - p[a + 1], dz = p[j + 2] - p[a + 2]; d[k] = dx * dx + dy * dy + dz * dz; }
          w.r = Math.max(40, Math.min(Math.max(40, s), Math.sqrt(kth(d, list.length, q)) * 0.7));
        }
        const r = w.r; local += r;
        w.s.position.set(p[a] + w.at[0] * r, p[a + 1] + w.at[1] * r, p[a + 2] + w.at[2] * r); w.s.scale.set(w.k * r, w.k * r, 1);
      }
      /* (the glow in the middle only as wide as the clumps, so a big group is not one pale disc) */
      const r = c.wisps.length ? local / c.wisps.length : s;
      c.core.position.set(cx, cy, cz); c.core.scale.set(r * 2.6, r * 2.6, 1);
    }
  }
  /* only the points' sizes changed (a small category's grow as the camera leaves it): nothing else is gone over */
  sized() { const a = this.pgeo.getAttribute("size"); if (a) a.needsUpdate = true; this.need(); }
  /* the colours, sizes or brightness changed */
  looked() {
    for (const k of ["color", "size", "alpha", "fx", "shape"]) { const a = this.pgeo.getAttribute(k); if (a) a.needsUpdate = true; }
    /* the lines to draw now: those with any light at either end, packed together with their colours */
    const C = this.lcol, D = this.dcol, V = this.vis, m = this.pairs.length / 2; let k = 0;
    for (let e = 0; e < m; e++) {
      if (C[e * 8 + 3] <= 0.001 && C[e * 8 + 7] <= 0.001) continue;
      V[k] = e; for (let j = 0; j < 8; j++) D[k * 8 + j] = C[e * 8 + j]; k++;
    }
    this.nvis = k; this.lgeo.setDrawRange(0, k * 2);
    const lc = this.lgeo.getAttribute("color") as THREE.BufferAttribute;
    if (lc && k) { lc.clearUpdateRanges(); lc.addUpdateRange(0, k * 8); lc.needsUpdate = true; }
    this.moved();
    this.need();
  }
  /* pictures drawn on some points (Overview's projects wear the logo); `spin`: it turns slowly */
  setIcons(list: { i: number; spin: boolean; scale: number; alpha: number }[], src: string) {
    if (!this.iconTex) { this.iconTex = new THREE.TextureLoader().load(src, () => { if (!this.gone) this.need(); }); this.iconTex.colorSpace = THREE.SRGBColorSpace; }
    while (this.icons.length > list.length) { const ic = this.icons.pop()!; this.scene.remove(ic.sprite); ic.sprite.material.dispose(); }
    while (this.icons.length < list.length) {
      const sprite = new THREE.Sprite(new THREE.SpriteMaterial({ map: this.iconTex, transparent: true, depthWrite: false, depthTest: false }));
      sprite.renderOrder = 2; this.scene.add(sprite); this.icons.push({ i: 0, sprite, spin: false, scale: 1 });
    }
    list.forEach((x, k) => { const ic = this.icons[k]; ic.i = x.i; ic.spin = x.spin; ic.scale = x.scale; ic.sprite.scale.set(x.scale, x.scale, 1); ic.sprite.material.opacity = x.alpha; if (!x.spin) ic.sprite.material.rotation = 0; });
    this.moved(); this.need();
  }
  /* the names to show now, the most important first (a name that would lie across one already shown is left out) */
  setLabels(list: Label[]) { this.labels = list.slice().sort((a, b) => a.rank - b.rank); this.need(); }

  /* where point i is in the view, in page px from its corner, and how big its round middle is there (px); null when
     it is behind the camera */
  at(i: number) {
    const a = this.project(this.pos[i * 3], this.pos[i * 3 + 1], this.pos[i * 3 + 2]);
    if (!a) return null;
    const f = this.host.clientHeight / (2 * Math.tan(this.camera.fov * Math.PI / 360));
    return { x: a.x, y: a.y, depth: a.depth, r: this.size[i] * 0.3 * f / a.depth };
  }
  /* where the place (x, y, z) is in the view, in page px from its corner, and how far from the camera; null when it
     is behind the camera */
  project(x: number, y: number, z: number) {
    const v = this.v.set(x, y, z).applyMatrix4(this.camera.matrixWorldInverse);
    const depth = -v.z;
    v.applyMatrix4(this.camera.projectionMatrix);
    if (depth <= 0 || v.z > 1) return null;
    const w = this.host.clientWidth, h = this.host.clientHeight;
    return { x: (v.x + 1) / 2 * w, y: (1 - v.y) / 2 * h, depth };
  }
  /* where point i is in the window (for checks), in window px */
  screen(i: number) { const b = box(this.host), a = this.n > i ? this.at(i) : null; return a ? { x: a.x * b.z + b.left, y: a.y * b.z + b.top } : { x: 0, y: 0 }; }
  /* the point under page px (x, y) in the view: the nearest within its own size and a few px, the nearer to the
     camera when two are as near */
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

  /* how far the camera must be to see a sphere of radius r whole */
  distFor(r: number) {
    const v = this.camera.fov * Math.PI / 360, hz = Math.atan(Math.tan(v) * this.camera.aspect);
    return Math.max(30, r / Math.sin(Math.min(v, hz)) * 1.18);
  }
  /* the middle of the points and how far out they reach */
  bounds() {
    const p = this.pos, n = this.n; let x0 = Infinity, y0 = Infinity, z0 = Infinity, x1 = -Infinity, y1 = -Infinity, z1 = -Infinity;
    for (let i = 0; i < n; i++) { const x = p[i * 3], y = p[i * 3 + 1], z = p[i * 3 + 2]; if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y; if (z < z0) z0 = z; if (z > z1) z1 = z; }
    if (!n) return { c: new THREE.Vector3(), r: 100 };
    const c = new THREE.Vector3((x0 + x1) / 2, (y0 + y1) / 2, (z0 + z1) / 2);
    let r = 0; for (let i = 0; i < n; i++) r = Math.max(r, Math.hypot(p[i * 3] - c.x, p[i * 3 + 1] - c.y, p[i * 3 + 2] - c.z) + this.size[i] * 0.3);
    return { c, r: Math.max(r, 20) };
  }
  /* ease the camera to look at `t` from `dist` away (straight there with less motion) */
  private go(t: THREE.Vector3, dist: number, ms: number) {
    const c = this.controls, dir = this.camera.position.clone().sub(c.target);
    this.zoomGoal = 0;   /* (a glide of the wheel's stops: the camera goes here instead) */
    if (dir.lengthSq() < 1e-6) dir.set(0, 0, 1);
    dir.normalize();
    const p = t.clone().addScaledVector(dir, dist);
    if (this.hooks.still() || ms <= 0) { c.target.copy(t); this.camera.position.copy(p); this.anim = null; c.update(); this.need(); return; }
    this.anim = { t0: performance.now(), dur: ms, t: [c.target.clone(), t.clone()], p: [this.camera.position.clone(), p] };
    this.need();
  }
  /* everything in view (double-click; and while the user has not moved the camera, as the layout settles) */
  fit(ms = 700) { const b = this.bounds(); this.mine = false; this.go(b.c, this.distFor(b.r), ms); }
  /* look at the place (x, y, z) with a ball of radius r round it in view, easing there */
  frameAt(c: ArrayLike<number>, r: number, ms = 800) { this.mine = true; this.go(new THREE.Vector3(c[0], c[1], c[2]), this.distFor(r), ms); }
  /* what the camera looks at, and from how far */
  orbit() { const t = this.controls.target; return { t: [t.x, t.y, t.z], d: this.camera.position.distanceTo(t), cam: [this.camera.position.x, this.camera.position.y, this.camera.position.z] }; }
  /* fly to point i and look at it from near */
  flyTo(i: number, ms = 900) {
    if (i < 0 || i >= this.n) return;
    this.mine = true;
    const t = new THREE.Vector3(this.pos[i * 3], this.pos[i * 3 + 1], this.pos[i * 3 + 2]);
    const now = this.camera.position.distanceTo(this.controls.target), near = Math.max(40, Math.min(now, this.distFor(this.bounds().r) * 0.28));
    this.go(t, near, ms);
  }
  /* while the user has not moved the camera, it keeps everything in view as the points settle: true while it eases */
  private follow() {
    if (this.mine || this.anim || !this.n) return false;
    const b = this.bounds(), c = this.controls, want = this.distFor(b.r);
    const dir = this.camera.position.clone().sub(c.target); const d = dir.length() || 1; dir.divideScalar(d);
    const near = Math.abs(want - d) < want * 0.004 && c.target.distanceTo(b.c) < want * 0.002;
    const k = this.hooks.still() || near ? 1 : 0.08;
    c.target.lerp(b.c, k);
    this.camera.position.copy(c.target).addScaledVector(dir, d + (want - d) * k);
    return !near;
  }

  /* a panel now covers `px` on the right of the view (0: none) */
  setInset(px: number) { px = Math.max(0, Math.round(px)); if (px === this.insetTo) return; this.insetTo = px; this.need(); }
  /* the camera's picture slid so its middle is the uncovered part's middle; true while it is still sliding */
  private slide() {
    if (this.inset === this.insetTo) return false;
    const d = this.insetTo - this.inset;
    this.inset = this.hooks.still() || Math.abs(d) < 0.5 ? this.insetTo : this.inset + d * 0.15;
    this.view();
    return this.inset !== this.insetTo;
  }
  private view() {
    const w = Math.max(1, this.host.clientWidth), h = Math.max(1, this.host.clientHeight);
    if (this.inset) this.camera.setViewOffset(w, h, this.inset / 2, 0, w, h); else this.camera.clearViewOffset();
    this.camera.updateProjectionMatrix();
  }

  /* Draw once more soon (something changed). Only while the view can be seen. */
  need() { this.asked = true; this.lastInput = performance.now(); this.ask(); }
  /* (a frame soon, without saying anything changed: the view's own next step, or a twinkle) */
  private ask() {
    if (this.tm) { clearTimeout(this.tm); this.tm = 0; }
    if (!this.raf && this.hooks.seen()) this.raf = requestAnimationFrame((t) => this.frame(t));
  }
  /* the next twinkle: only the sky and the stars' own light changing, so it waits for its turn instead of waking the
     window every time the screen is refreshed */
  private twinkle(wait: number) {
    if (this.tm || this.raf) return;
    this.tm = window.setTimeout(() => { this.tm = 0; this.ask(); }, Math.max(0, wait));
  }
  /* Move the names once more soon, without drawing the picture again (the pointer moved: names near it come and go) */
  needLabels() {
    if (this.raf || this.lraf || !this.hooks.seen()) return;
    this.lraf = requestAnimationFrame(() => { this.lraf = 0; if (this.raf || !this.hooks.seen()) return; this.camera.updateMatrixWorld(); this.place(); });
  }
  /* a frame (or the next twinkle) is waiting to be drawn */
  get waiting() { return !!(this.raf || this.tm); }
  /* the view went out of sight: no frame is waiting */
  sleep() { if (this.tm) clearTimeout(this.tm); this.tm = 0; if (this.raf) cancelAnimationFrame(this.raf); this.raf = 0; if (this.lraf) cancelAnimationFrame(this.lraf); this.lraf = 0; if (this.hraf) cancelAnimationFrame(this.hraf); this.hraf = 0; }

  private frame(now: number) {
    this.raf = 0; this.frames++;
    /* (something asked for this frame: the wheel, the pointer, a new look; drawn now, not at the twinkle's pace) */
    const asked = this.asked; this.asked = false;
    const dt = Math.min(100, Math.max(0, now - (this.then || now))); this.then = now;
    if (!this.hooks.seen()) return;
    const still = this.hooks.still();
    this.controls.enableDamping = !still;
    const st = this.hooks.step(now), moving = st > 0;
    if (moving) this.moved();
    /* (come to rest: the nebulas sized once more for where the points ended up) */
    if (!moving && this.wasMoving) this.placeClouds(true);
    this.wasMoving = moving;
    if (st === 2) { this.ask(); return; }
    let flying = false;
    if (this.anim) {
      const a = this.anim, t = Math.min(1, (now - a.t0) / a.dur), e = ease(t);
      this.controls.target.lerpVectors(a.t[0], a.t[1], e); this.camera.position.lerpVectors(a.p[0], a.p[1], e);
      if (t >= 1) this.anim = null; else flying = true;
    }
    const zooming = this.zoom(dt, still);
    const easing = this.follow() || this.slide();
    const turning = this.controls.update();
    /* (the dark sky's stars twinkle while recently active, auto-pausing after 30s idle; pulses & spins keep going) */
    const activePulse = this.hooks.pulsing() || this.icons.some((ic) => ic.spin);
    const busy = moving || flying || easing || turning || zooming;
    if (busy || asked) this.lastInput = now;
    const idleTwinkleOnly = !busy && !asked && !activePulse && !light();
    const idlePaused = idleTwinkleOnly && (now - this.lastInput > 30000);
    const pulsing = !still && !idlePaused && (!light() || activePulse);
    const interval = activePulse ? 36 : 80;
    /* (a pure twinkle frame moves nothing, so labels are not re-laid out) */
    if (busy || asked || !pulsing || now - this.last >= interval) { this.last = now; this.draw(now, busy || asked || !pulsing); }
    if (busy) this.ask(); else if (pulsing) this.twinkle((activePulse ? 40 : 84) - (performance.now() - this.last));
  }

  /* The wheel brings the camera nearer or farther smoothly: each turn of it moves where the camera is going
     (`zoomGoal`, its distance from the middle), and each frame it goes most of the rest of the way there, so a
     wheel's steps glide instead of jumping (at once, with less motion asked for). */
  private zoom(dt: number, still: boolean) {
    if (!this.zoomGoal) return false;
    const t = this.controls.target, v = this.v.copy(this.camera.position).sub(t), d = v.length() || 1, g = this.zoomGoal;
    let nd = still ? g : d + (g - d) * (1 - Math.exp(-dt / 70));
    if (Math.abs(nd - g) < g * 0.002) { nd = g; this.zoomGoal = 0; }
    this.camera.position.copy(t).addScaledVector(v, nd / d);
    return true;
  }
  private placed = 0;
  private draw(now: number, layout = true) {
    const still = this.hooks.still();
    this.thin();
    this.pmat.uniforms.uTime.value = this.smat.uniforms.uTime.value = now / 1000; this.pmat.uniforms.uStill.value = this.smat.uniforms.uStill.value = still ? 1 : 0;
    for (const ic of this.icons) if (ic.spin && !still) ic.sprite.material.rotation = -(now / 1600) % 6.2832;
    this.renderer.render(this.scene, this.camera);
    if (layout) { this.place(); this.placed = now; }
    this.drawn++;
  }
  /* the names, where their points are now; one that would lie across a name already placed is left out */
  private place() {
    const taken: number[][] = [], seen = new Set<string>(), named = new Set<number>(), W = this.host.clientWidth, H = this.host.clientHeight;
    const f = H / (2 * Math.tan(this.camera.fov * Math.PI / 360));
    this.camera.updateMatrixWorld();
    const more = this.hooks.labels ? this.hooks.labels() : [];
    const all = more.length ? this.labels.concat(more).sort((a, b) => a.rank - b.rank) : this.labels;
    type Prep = { l: Label; key: string; a: { x: number; y: number; depth: number; r?: number }; o: number; tag: HTMLDivElement };
    const prep: Prep[] = [], needSize: HTMLDivElement[] = [];
    for (const l of all) {
      const o = l.o === undefined ? 1 : l.o;
      if (o < 0.02 || (!l.p && l.i >= this.n)) continue;
      const key = l.key || l.cls + "|" + l.i;
      if (seen.has(key) || (!l.p && named.has(l.i))) continue;
      const a = l.p ? this.project(l.p[0], l.p[1], l.p[2]) : this.at(l.i);
      if (!a || a.x < -200 || a.x > W + 200 || a.y < -100 || a.y > H + 100) continue;
      let tag = this.tags.get(key);
      if (!tag) { tag = document.createElement("div"); tag.style.opacity = "0"; tag.setAttribute("aria-hidden", "true"); this.overlay.appendChild(tag); this.tags.set(key, tag); }
      const cls = "g3-l " + l.cls.split(" ").map((c) => "l-" + c).join(" ") + (l.key && this.hooks.label ? " g3-hit" : "");
      const said = l.text + (l.sub ? "\n" + l.sub : "");
      if (tag.dataset.said !== said || tag.className !== cls) {
        tag.textContent = l.text; tag.dataset.said = said; tag.className = cls; tag.dataset.w = ""; if (l.key) tag.dataset.key = l.key; if (l.title) tag.title = l.title;
        if (l.sub) { const sm = document.createElement("small"); sm.textContent = l.sub; tag.appendChild(sm); }
        if (l.key && this.hooks.label) { tag.tabIndex = 0; tag.setAttribute("role", "button"); tag.removeAttribute("aria-hidden"); tag.setAttribute("aria-label", l.title || l.text); }
      }
      if (!tag.dataset.w) needSize.push(tag);
      seen.add(key); if (!l.p) named.add(l.i);
      prep.push({ l, key, a, o, tag });
    }
    /* batch all offsetWidth/offsetHeight reads before any transform/opacity writes (zero interleaved forced reflows) */
    for (const tag of needSize) { tag.dataset.w = String(tag.offsetWidth); tag.dataset.h = String(tag.offsetHeight); }
    const shown = new Set<string>();
    for (const { l, key, a, o, tag } of prep) {
      const w = +tag.dataset.w!, h = +tag.dataset.h!, x0 = a.x - w / 2;
      const up = l.p && l.pr ? l.pr * f / a.depth : 0;
      const y0 = l.p ? (up && up < H * 0.28 ? a.y - up - h - 2 : a.y - h / 2) : a.y + Math.min(40, Math.max(3, (a as any).r)) + 4;
      if (l.rank > 0 && taken.some((t) => x0 < t[2] && x0 + w > t[0] && y0 < t[3] && y0 + h > t[1])) continue;
      taken.push([x0 - 8, y0 - 5, x0 + w + 8, y0 + h + 5]);
      tag.style.transform = "translate(" + Math.round(x0) + "px," + Math.round(y0) + "px)";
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

  private resize() {
    const w = Math.max(1, this.host.clientWidth), h = Math.max(1, this.host.clientHeight), pr = Math.min(2, this.hooks.density());
    this.renderer.setPixelRatio(pr); this.renderer.setSize(w, h, false);
    this.camera.aspect = w / h; this.view();
    const scale = h * pr / (2 * Math.tan(this.camera.fov * Math.PI / 360));
    for (const m of [this.pmat, this.smat]) { m.uniforms.uScale.value = scale; m.uniforms.uPr.value = pr; }
    this.need();
  }

  private events() {
    const on = (t: EventTarget, name: string, f: (ev: any) => void, how?: AddEventListenerOptions) => { t.addEventListener(name, f, how); this.off.push(() => t.removeEventListener(name, f, how)); };
    const where = (ev: MouseEvent) => { const b = box(this.host); return { x: (ev.clientX - b.left) / b.z, y: (ev.clientY - b.top) / b.z }; };
    on(this.canvas, "pointerdown", (ev: PointerEvent) => { if (ev.button !== 0) return; const p = where(ev); this.down = { x: p.x, y: p.y, moved: false }; });
    on(this.canvas, "pointermove", (ev: PointerEvent) => {
      const p = where(ev);
      this.pointer = p;
      this.lastInput = performance.now();
      if (this.down) { if (Math.hypot(p.x - this.down.x, p.y - this.down.y) > 4) this.down.moved = true; return; }
      if (ev.buttons) return;
      if (this.hooks.labels) this.needLabels();
      if (!this.hraf) {
        this.hraf = requestAnimationFrame(() => {
          this.hraf = 0;
          const pt = this.pointer;
          if (!pt || this.down || this.gone) return;
          const i = this.hit(pt.x, pt.y);
          if (i !== this.hovered) { this.hovered = i; this.canvas.classList.toggle("over", i >= 0); this.hooks.hover(i); this.need(); }
        });
      }
    });
    on(window, "pointerup", (ev: PointerEvent) => {
      const d = this.down; this.down = null;
      if (!d || d.moved || ev.button !== 0 || ev.target !== this.canvas) return;
      const p = where(ev), i = this.hit(p.x, p.y);
      if (i >= 0) this.hooks.pick(i);
    });
    on(window, "blur", () => { this.down = null; });
    /* a press on a name that can be pressed; the wheel over a name still moves the camera */
    on(this.overlay, "click", (ev: MouseEvent) => {
      const t = (ev.target as HTMLElement).closest?.(".g3-hit") as HTMLElement | null;
      if (t && t.dataset.key && this.hooks.label) { ev.preventDefault(); this.hooks.label(t.dataset.key); }
    });
    on(this.overlay, "keydown", (ev: KeyboardEvent) => {
      if (ev.key !== "Enter" && ev.key !== " ") return;
      const t = (ev.target as HTMLElement).closest?.(".g3-hit") as HTMLElement | null;
      if (t && t.dataset.key && this.hooks.label) { ev.preventDefault(); this.hooks.label(t.dataset.key); }
    });
    /* the focus left a name: one no longer in view can go now */
    on(this.overlay, "focusout", () => this.needLabels());
    on(this.overlay, "dblclick", (ev: MouseEvent) => { if ((ev.target as HTMLElement).closest?.(".g3-hit")) ev.stopPropagation(); });
    on(this.overlay, "wheel", (ev: WheelEvent) => { ev.preventDefault(); this.canvas.dispatchEvent(new WheelEvent("wheel", ev)); }, { passive: false });
    on(this.canvas, "pointerleave", () => { this.pointer = null; if (this.hooks.labels) this.needLabels(); });
    on(this.canvas, "pointerleave", () => { if (this.hovered >= 0 && !this.down) { this.hovered = -1; this.canvas.classList.remove("over"); this.hooks.hover(-1); this.need(); } });
    on(this.canvas, "dblclick", () => this.fit());
    /* the wheel (and a pinch, the wheel with Ctrl or Command) moves the camera and stops here, so it never also
       changes the page's text size */
    on(this.canvas, "wheel", (ev: WheelEvent) => {
      ev.preventDefault(); ev.stopPropagation(); this.mine = true; this.anim = null;
      /* (as far as Three.js's own controls go for a turn of the wheel: a line or a page of it counts as many pixels,
         and a pinch on a trackpad, which comes as the wheel with Ctrl, ten times) */
      const dy = ev.deltaY * (ev.deltaMode === 1 ? 16 : ev.deltaMode === 2 ? 100 : 1) * (ev.ctrlKey ? 10 : 1);
      if (!dy) return;
      const c = this.controls, now = this.zoomGoal || this.camera.position.distanceTo(c.target);
      this.zoomGoal = Math.min(c.maxDistance, Math.max(c.minDistance, now * Math.pow(0.95, -c.zoomSpeed * dy * 0.01)));
      this.need();
    }, { passive: false });
    const ro = new ResizeObserver(() => this.resize()); ro.observe(this.host); this.off.push(() => ro.disconnect());
    on(window, "themechange", () => this.theme());
    /* a sharper or coarser display (the window moved to another screen) */
    /* (one listener at a time, for the density now; taken off when the view closes, so it holds nothing after) */
    let mq: MediaQueryList | null = null;
    const moved = () => { this.resize(); density(); };
    const density = () => { mq?.removeEventListener("change", moved); mq = window.matchMedia("(resolution: " + (window.devicePixelRatio || 1) + "dppx)"); mq.addEventListener("change", moved); };
    density(); this.off.push(() => { mq?.removeEventListener("change", moved); mq = null; });
  }

  /* everything this view made is let go: the GPU's buffers, the textures, the listeners and the canvas */
  dispose() {
    this.gone = true;
    this.sleep();
    this.off.forEach((f) => f()); this.off = [];
    this.controls.dispose();
    for (const ic of this.icons) ic.sprite.material.dispose();
    this.icons = [];
    this.iconTex?.dispose(); this.glow.dispose();
    for (const c of this.clouds) { c.core.material.dispose(); for (const w of c.wisps) w.s.material.dispose(); }
    this.clouds = []; this.cloudTex.forEach((t) => t.dispose()); this.cloudTex = [];
    for (const g of [this.pgeo, this.lgeo, this.sgeo]) g.dispose();
    for (const m of [this.pmat, this.lmat, this.smat]) m.dispose();
    this.renderer.dispose(); this.renderer.forceContextLoss();
    this.canvas.remove(); this.overlay.remove(); this.tags.clear();
  }
}
