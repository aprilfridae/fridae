/* How a Bot's face moves (BotFace.tsx draws it). Its eyes sit on a ball and turn towards the pointer on a spring, always
   upright. It blinks at its own pace, reads line by line while it works, hops when it needs the user, is glad when it is
   pointed at, and breathes in its sleep.
   `Life` is one face, worked out from time alone. Under it is the one loop for all of them: it runs only while a face in
   sight has something to do, and otherwise sleeps until the next blink. */
import { BUSY_MS, onStill, Pace, still } from "../motion";
import { clamp } from "../util";
import { frameOf, type Lamp } from "./botDither";

export type Mood = "calm" | "busy" | "needs" | "asleep";
export type Pose = { /** where the light is over it */ lamp: Lamp; x: number; y: number; turn: number; wide: number; tall: number; eyes: { x: number; y: number; w: number; h: number }[]; /** the eyes as arcs: 1 glad, -1 asleep, 0 open */ bend: number; arc: boolean };
type Point = { x: number; y: number };

/** A value on a spring: `stiff` pulls it to `to`, `damp` calms it. */
class Spring {
  v = 0;
  constructor(public at: number, public to = at) {}
  step(dt: number, stiff: number, damp: number) { this.v += ((this.to - this.at) * stiff - this.v * damp) * dt; this.at += this.v * dt; }
  /** What is left to go is less than a tenth of a pixel. */
  get rests() { return Math.abs(this.to - this.at) < 0.008 && Math.abs(this.v) < 0.08; }
}

const BALL = 9.2, APART = 0.4, TURN = 0.52, NOD = 0.42;
const LINES = 3, WORDS = 5;
const GRAVITY = 430;

export class Life {
  mood: Mood = "calm";
  private gx = new Spring(0); private gy = new Spring(0); private squash = new Spring(0); private lean = new Spring(0); private bend = new Spring(0);
  private lampX = new Spring(0); private lampY = new Spring(0);   /* the light goes where it looks, slower than the eyes */
  private lid = 1; private arc = false; private big = new Spring(1);
  private up = 0; private vy = 0; private crouch = 0;           /* a hop: height, speed, and the moment it gathers itself */
  private blink = -1; private nextBlink = 1; private again = false; private nextHop = 1.4;
  private glance: Point = { x: 0, y: 0 }; private nextGlance = 0;
  private line = 0; private word = 0; private nextWord = 0; private pause = false;
  private gladTill = -1; private held = false; private started = false;
  t = 0;
  /** Nobody has moved the pointer for a while: it looks around and blinks less, so a page left open rests. */
  quiet = false;
  constructor(private rand: () => number = Math.random) { this.nextBlink = 0.8 + rand() * 3; }

  private between(a: number, b: number) { return a + (b - a) * this.rand(); }

  become(mood: Mood) {
    const was = this.mood;
    if (was === mood && this.started) return;
    this.mood = mood;
    if (!this.started) { this.started = true; if (mood === "asleep") { this.arc = true; this.bend.at = this.bend.to = -1; this.lid = 0; } return; }
    if (was === "asleep") { this.squash.v = 5; this.gladTill = this.t + 1.1; this.nextBlink = this.t + 1.5; }   /* wakes with a stretch */
    if (mood === "busy") { this.line = this.word = 0; this.pause = false; this.nextWord = this.t + 0.25; this.doBlink(); }
    if (mood === "needs") this.nextHop = this.t + 0.15;
  }
  point(on: boolean) { if (on && !this.held && this.mood !== "asleep") this.squash.v += 2.6; this.held = on; }
  poke() { this.squash.v -= this.mood === "asleep" ? 2 : 5.5; }
  /** Something is done. */
  cheer() { if (this.mood === "asleep") return; this.gladTill = this.t + 1.6; this.hop(); }
  private hop() { if (!this.up && !this.crouch) this.crouch = 0.12; }
  private doBlink() { if (this.blink < 0) { this.blink = 0; this.again = this.rand() < 0.18; } }

  /** `look`: where the pointer is from its middle, in its own size, or null when it has been still for a while. */
  step(dt: number, look: Point | null) {
    this.t += dt;
    const t = this.t, asleep = this.mood === "asleep", glad = !asleep && (this.held || t < this.gladTill);
    // where it looks
    let to: Point = { x: 0, y: 0 }, stiff = 150, damp = 19;
    const near = look && Math.hypot(look.x, look.y) < 2.2;
    if (asleep) { to = { x: 0, y: 0.35 }; stiff = 40; damp = 12; }
    else if (this.mood === "busy" && !near && !glad) {
      if (t >= this.nextWord) this.read(look);
      to = this.pause ? (look ? follow(look) : { x: 0.55, y: -0.7 }) : { x: -0.82 + (1.64 * this.word) / (WORDS - 1), y: 0.2 + this.line * 0.3 };
      if (!this.pause) { stiff = 620; damp = 44; }
    } else if (look) to = follow(look);
    else if (this.mood === "calm") {
      if (t >= this.nextGlance) {
        this.glance = this.rand() < 0.42 ? { x: 0, y: 0 } : { x: this.between(-0.75, 0.75), y: this.between(-0.5, 0.45) };
        this.nextGlance = t + this.between(1.3, 4.2) * (this.quiet ? 6 : 1);
        if (this.rand() < 0.3) this.doBlink();
      }
      to = this.glance;
    }
    if (Math.abs(to.x - this.gx.to) > 1.2 && this.rand() < 0.3) this.doBlink();   /* a big turn of the eyes often brings a blink */
    this.gx.to = to.x; this.gy.to = to.y; this.gx.step(dt, stiff, damp); this.gy.step(dt, stiff, damp);
    this.lean.to = this.gx.at; this.lean.step(dt, 60, 11);
    const calm = this.mood === "busy" && !near ? 0.6 : 1;       /* reading, the eyes run along the lines; the light only sways */
    this.lampX.to = this.gx.to * calm; this.lampY.to = this.gy.to * calm - Math.min(0.5, this.up * 0.09);
    this.lampX.step(dt, 34, 10.5); this.lampY.step(dt, 34, 10.5);

    // hops: it gathers itself, jumps, and lands softly
    if (this.mood === "needs" && t >= this.nextHop && !this.held) { this.hop(); this.nextHop = t + this.between(2.6, 4.4); }
    let rest = 0;
    if (this.crouch > 0) { rest = -0.17; this.crouch -= dt; if (this.crouch <= 0) { this.crouch = 0; this.vy = 58; this.squash.v = 3.4; this.up = 0.001; } }
    else if (this.up > 0) {
      this.vy -= GRAVITY * dt; this.up += this.vy * dt;
      if (this.up <= 0) { const hit = -this.vy; this.squash.v = -hit * 0.07; this.up = 0; this.vy = 0; if (hit > 40) { this.up = 0.001; this.vy = hit * 0.34; } }
    }
    this.squash.to = rest; this.squash.step(dt, 260, 15);
    this.big.to = this.mood === "needs" ? 1.13 : this.mood === "busy" && !this.pause && !near ? 0.86 : 1; this.big.step(dt, 120, 16);

    // the lids. Open eyes shut first, and only then curve: glad upwards, asleep downwards
    if (!asleep && !glad && t >= this.nextBlink) { this.doBlink(); this.nextBlink = t + this.between(2.2, 6.2) * (this.quiet ? 2 : 1); }
    let lid = 1;
    if (this.blink >= 0) {
      this.blink += dt;
      const b = this.blink;
      lid = b < 0.07 ? 1 - ease(b / 0.07) : b < 0.1 ? 0 : b < 0.25 ? ease((b - 0.1) / 0.15) : 1;
      if (b >= 0.25) { this.blink = this.again ? -0.0001 : -1; if (this.again) { this.blink = 0; this.again = false; } }
    }
    const want = asleep ? -1 : glad ? 1 : 0;
    this.bend.to = this.arc ? want : 0;
    this.bend.step(dt, 340, 26);
    if (want) { this.lid = Math.max(0, this.lid - dt / 0.07); if (!this.lid) this.arc = true; }
    else if (this.arc) { if (Math.abs(this.bend.at) < 0.16) this.arc = false; }
    else this.lid = Math.min(1, this.lid + dt / 0.11);
    this.shown = lid * ease(this.lid);
  }
  private shown = 1;
  private read(look: Point | null) {
    if (this.pause) { this.pause = false; this.line = this.word = 0; this.nextWord = this.t + 0.16; return; }
    if (++this.word < WORDS) { this.nextWord = this.t + this.between(0.13, 0.3); return; }
    this.word = 0; this.line++;
    this.squash.v -= 0.5;                                        /* a small nod with each new line */
    this.nextWord = this.t + 0.2;
    if (this.line >= LINES) { this.pause = true; this.line = LINES - 1; this.nextWord = this.t + this.between(0.7, look ? 1.5 : 1.1); this.doBlink(); }
  }

  /** Nothing moves until `wakes`. */
  get rests() {
    return this.mood !== "asleep" && this.mood !== "busy" && this.blink < 0 && !this.up && !this.crouch && this.t >= this.gladTill
      && (this.held ? this.arc : !this.arc && this.lid === 1) && [this.gx, this.gy, this.squash, this.lean, this.bend, this.big, this.lampX, this.lampY].every((s) => s.rests);
  }
  /** It moves so much that thirty frames a second would show: a hop, or being glad. */
  get lively() { return this.up > 0 || this.crouch > 0 || this.held || this.t < this.gladTill; }
  /** Seconds until it does something by itself. */
  get wakes() {
    if (this.held) return 60;
    return Math.max(0, Math.min(this.nextBlink, this.mood === "needs" ? this.nextHop : this.nextGlance) - this.t);
  }

  pose(): Pose {
    const breath = this.mood === "asleep" ? Math.sin(this.t * 1.9) * 0.028 : 0, s = clamp(this.squash.at + breath, -0.3, 0.3);
    const turn = this.gx.at * TURN, nod = this.gy.at * NOD;
    const eye = (side: number) => {
      const a = turn + side * APART, c = Math.cos(a) / Math.cos(APART);
      return { x: 16 + Math.sin(a) * BALL, y: 15.7 + Math.sin(nod) * BALL * 0.86, w: clamp(c, 0.5, 1.1) * this.big.at * (1 + (1 - this.shown) * 0.16), h: Math.max(0.12, this.shown) * Math.cos(nod) * this.big.at };
    };
    return { lamp: { x: this.lampX.at, y: this.lampY.at }, x: this.lean.at * 0.55, y: -this.up, turn: this.lean.at * 2.4, wide: 1 - s * 0.72, tall: 1 + s, eyes: [eye(-1), eye(1)], bend: this.bend.at, arc: this.arc };
  }
}
const ease = (x: number) => { const c = clamp(x); return c * c * (3 - 2 * c); };
/** The nearer the pointer the less the eyes turn; far away they are all the way over. */
export function follow(p: Point): Point { const d = Math.hypot(p.x, p.y); if (d < 0.05) return { x: 0, y: 0 }; const m = 1 - Math.exp(-d / 2.4); return { x: (p.x / d) * m, y: (p.y / d) * m }; }

/** How a face stands when nothing may move. */
export function stillPose(mood: Mood): Pose {
  const l = new Life(() => 0.99); l.become(mood);
  const p = l.pose();
  return mood === "needs" ? { ...p, eyes: p.eyes.map((e) => ({ ...e, w: e.w * 1.13, h: e.h * 1.13 })) } : p;
}

const n = (v: number) => Math.round(v * 100) / 100;
export const bodyAt = (p: Pose) => `translate(${n(16 + p.x)} ${n(28.6 + p.y)}) scale(${n(p.wide)} ${n(p.tall)}) translate(-16 -28.6)`;
/** Where its sheet of dots is pushed to, to have the light there (botDither.ts). */
export const sheetAt = (p: Pose): [number, number] => { const [c, r] = frameOf(p.lamp); return [-32 * c || 0, -32 * r || 0]; };
export const shapeAt = (p: Pose) => `rotate(${n(p.turn)} 16 17)`;
/** An eye: a pill of its real width and height, so its ends stay round however it is turned. Flatter than wide, it is
    pressed together. */
const WIDE = 3.7, TALL = 8;
export function eyeOf(p: Pose, i: number): { d: string; width: number; at: string } {
  const e = p.eyes[i], at = `translate(${n(e.x)} ${n(e.y)})`;
  if (p.arc) return { d: `M${n(-2.1 * e.w)} ${n(p.bend * 0.95)}Q0 ${n(-p.bend * 2.5)} ${n(2.1 * e.w)} ${n(p.bend * 0.95)}`, width: 1.9, at };
  const w = WIDE * e.w, h = TALL * e.h, half = Math.max(0.01, (h - w) / 2);
  return { d: `M0 ${n(-half)}V${n(half)}`, width: n(w), at: h < w ? at + ` scale(1 ${n(h / w)})` : at };
}

// ------------------------------------------------------------------------------------------------------- all of them

type Face = { life: Life; svg: SVGSVGElement; body: SVGElement; shape: SVGElement; dots: SVGElement | null; eyes: SVGElement[]; seen: boolean; box: DOMRect | null; boxAt: number; /** what each attribute was last given */ was: string[] };
const faces = new Set<Face>(), byEl = new WeakMap<Element, Face>();
const quick = new Pace(16), slow = new Pace(BUSY_MS);   /* quick: only while it follows the pointer, hops or is glad */
const pointer = { x: 0, y: 0, at: -1e9 };
const IDLE = 5000;        /* a pointer that has not moved for so long is no longer looked at */
const QUIET = 20000;      /* and after so long they calm down */
let last = 0, nap: any = 0, sight: IntersectionObserver | null = null, listening = false;

/* Only what changed is written: any attribute that is set has the browser style and paint again, the same value too. */
function draw(f: Face, p: Pose) {
  let i = 0;
  const put = (el: SVGElement, name: string, v: string) => { if (f.was[i] !== v) { f.was[i] = v; el.setAttribute(name, v); } i++; };
  put(f.body, "transform", bodyAt(p)); put(f.shape, "transform", shapeAt(p));
  if (f.dots) { const [x, y] = sheetAt(p); put(f.dots, "x", String(x)); put(f.dots, "y", String(y)); }
  f.eyes.forEach((e, k) => { const o = eyeOf(p, k); put(e, "transform", o.at); put(e, "d", o.d); put(e, "stroke-width", String(o.width)); });
}
function lookOf(f: Face, now: number): Point | null {
  if (now - pointer.at > IDLE) return null;
  if (!f.box || now - f.boxAt > 250) { f.box = f.svg.getBoundingClientRect(); f.boxAt = now; }
  const b = f.box, half = b.width / 2 || 1;
  if (!b.width || !b.height) return { x: 0, y: 0 };   // (not shown at the moment)
  return { x: (pointer.x - b.left - half) / b.width, y: (pointer.y - b.top - b.height / 2) / b.height };
}
function frame(now: number) {
  const dt = Math.min(0.06, last ? (now - last) / 1000 : 0.016); last = now;
  const quiet = now - pointer.at > QUIET, seen = [...faces].filter((f) => f.seen), looks = seen.map((f) => lookOf(f, now));   /* read them all, then write */
  let run = false, fast = now - pointer.at < 500, next = 60;
  for (const [k, f] of seen.entries()) {
    f.life.quiet = quiet;
    const look = looks[k], steps = Math.max(1, Math.ceil(dt / 0.009));
    for (let i = 0; i < steps; i++) f.life.step(dt / steps, look);
    draw(f, f.life.pose());
    if (!f.life.rests) { run = true; if (f.life.lively) fast = true; }
    else next = Math.min(next, f.life.wakes);
  }
  if (run) go(fast); else sleepFor(next);
}
function sleepFor(s: number) { last = 0; clearTimeout(nap); if ([...faces].some((f) => f.seen)) { const from = performance.now(); nap = setTimeout(() => { for (const f of faces) f.life.t += (performance.now() - from) / 1000; nap = 0; go(false); }, s * 1000 + 8); napFrom = from; } }
let napFrom = 0;
/** Wake up now: the time slept has passed for them too. */
function wake() { if (still() || document.hidden) return; if (nap) { clearTimeout(nap); nap = 0; for (const f of faces) f.life.t += (performance.now() - napFrom) / 1000; } go(performance.now() - pointer.at < 500); }
function go(fast: boolean) { if (still() || document.hidden) return halt(); if (fast) { slow.stop(); quick.ask(frame); } else if (!quick.on) slow.ask(frame); }
function halt() { quick.stop(); slow.stop(); clearTimeout(nap); nap = 0; last = 0; }

function listenOnce() {
  if (listening) return; listening = true;
  const moved = (e: PointerEvent) => { pointer.x = e.clientX; pointer.y = e.clientY; pointer.at = performance.now(); if (faces.size) wake(); };
  addEventListener("pointermove", moved, { passive: true }); addEventListener("pointerdown", moved, { passive: true });
  document.addEventListener("visibilitychange", () => (document.hidden ? halt() : wake()));
  onStill(() => { if (still()) { halt(); for (const f of faces) draw(f, stillPose(f.life.mood)); } else wake(); });
  if (typeof IntersectionObserver === "function") sight = new IntersectionObserver((all) => { for (const e of all) { const f = byEl.get(e.target); if (f) { f.seen = e.isIntersecting; f.box = null; } } wake(); });
}

/** Bring a drawn face to life. Gives back what it can be told, and how to let it go. */
export function enliven(svg: SVGSVGElement, mood: Mood) {
  listenOnce();
  const one = (s: string) => svg.querySelector(s) as SVGElement, life = new Life();
  life.become(mood);
  const f: Face = { life, svg, body: one(".bf-body"), shape: one(".bf-shape"), dots: one(".bf-dots"), eyes: [...svg.querySelectorAll<SVGElement>(".bf-eye")], seen: !sight, box: null, boxAt: 0, was: [] };
  faces.add(f); byEl.set(svg, f); sight?.observe(svg);
  draw(f, still() ? stillPose(mood) : life.pose());
  const on = svg.closest("button, a, .pmg-block") || svg;
  const tell = (what: () => void) => () => { what(); wake(); };
  const enter = tell(() => life.point(true)), leave = tell(() => life.point(false)), down = tell(() => life.poke());
  const mouse = (g: () => void) => (e: Event) => { if ((e as PointerEvent).pointerType !== "touch") g(); };
  const enterM = mouse(enter), leaveM = mouse(leave);
  on.addEventListener("pointerenter", enterM); on.addEventListener("pointerleave", leaveM); on.addEventListener("pointerdown", down);
  wake();
  return {
    become(m: Mood) { life.become(m); if (still()) draw(f, stillPose(m)); else wake(); },
    cheer: tell(() => life.cheer()),
    leave() { faces.delete(f); byEl.delete(svg); sight?.unobserve(svg); on.removeEventListener("pointerenter", enterM); on.removeEventListener("pointerleave", leaveM); on.removeEventListener("pointerdown", down); if (!faces.size) halt(); },
  };
}
