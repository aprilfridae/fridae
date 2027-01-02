/* How the Jobs line turns into the Jobs menu and back. One number, `p`, goes from the line (0) to the menu (1), and
   everything is placed from it, so it can be turned round, held or pulled by hand at any point. The words of the line
   ("1 working · 4 failed") are the headings of the menu: each goes down to its place, and its jobs come out from behind
   the next one. The message box grows upwards by as much as its margin takes back, so what you write, its buttons and the
   conversation stay where they are. */
import { still } from "../motion";
import { clamp, cssZoom } from "../util";

/** A heading at rest in the menu: `y` from the top, its height, its jobs' height, and how far right it is in the line. */
export type Word = { y: number; head: number; rows: number; dx: number };
export type Spring = { p: number; v: number; h: number; hv: number };
const mix = (a: number, b: number, t: number) => a + (b - a) * t;

/** Where each word is at `p`, and how much of its jobs is still covered. Down first, then left: no word crosses another. */
export function placeWords(p: number, bar: number, words: readonly Word[]): { y: number; x: number; cut: number }[] {
  const e = clamp((p - 0.42) / 0.58), side = e * e * (3 - 2 * e);
  const at = words.map((w) => mix((bar - w.head) / 2, w.y, p));
  return words.map((w, i) => ({
    y: at[i] - w.y, x: w.dx * (1 - side),
    cut: p >= 1 || i + 1 >= words.length ? 0 : clamp(w.rows - Math.max(0, at[i + 1] - at[i] - w.head), 0, w.rows),
  }));
}

/** One step in time of the way to `to`, and of the menu's own height to `want`. It closes faster than it opens. */
export function stepJobs(s: Spring, to: 0 | 1, want: number, secs: number, held = false) {
  const k = to ? 320 : 720, c = to ? 32 : 54;
  for (let left = secs; left > 0; left -= 0.004) {
    const dt = Math.min(0.004, left);
    if (!held) { s.v += (k * (to - s.p) - c * s.v) * dt; s.p += s.v * dt; }
    s.hv += (900 * (want - s.h) - 60 * s.hv) * dt; s.h += s.hv * dt;
  }
}
/** Let go of: a throw decides, else the nearer end. `v` in menus a second, up being more. */
export const letGo = (p: number, v: number): 0 | 1 => (Math.abs(v) > 0.6 ? (v > 0 ? 1 : 0) : p > 0.5 ? 1 : 0);

type Parts = { shell: HTMLElement; bar: HTMLElement; label: HTMLElement; scroll: HTMLElement; list: HTMLElement };
type Group = Word & { el: HTMLElement; word: HTMLElement; ul: HTMLElement };
const MOST = 580, GAP = 10, DOT = 4;

export class JobsMorph {
  private s: Spring = { p: 0, v: 0, h: 0, hv: 0 };
  private to: 0 | 1 = 0; private want = 0; private raf = 0; private then = 0; private from = 0;
  private bar = 0; private groups: Group[] = []; private dots: HTMLElement[] = []; private rest: HTMLElement[] = [];
  private pull: { id: number; y: number; p: number; ly: number; lt: number; v: number; moved: boolean } | null = null;
  private box: HTMLElement | null; private keep: { el: HTMLElement; until: number } | null = null;
  constructor(private at: Parts) { this.box = at.shell.closest<HTMLElement>(".composer"); }

  get p() { return this.s.p; }
  get settled() { return this.to === 1 && this.s.p === 1 && !this.pull; }

  /** Where everything is when the menu is open. Called after each drawing of the list and whenever something changes size. */
  measure() {
    const { bar, label, list, shell } = this.at;
    this.bar = bar.offsetHeight;
    let x = label.offsetLeft + label.offsetWidth + GAP;
    this.groups = [...list.querySelectorAll<HTMLElement>("[data-group]")].map((el) => {
      const word = el.querySelector<HTMLElement>(".mg-word")!, head = word.parentElement!, ul = el.querySelector<HTMLElement>("ul")!;
      const g = { el, word, ul, y: this.bar + el.offsetTop, head: head.offsetHeight, rows: ul.scrollHeight, dx: x - word.offsetLeft };
      x += word.offsetWidth + 3 * DOT;
      return g;
    });
    this.dots = [...shell.querySelectorAll<HTMLElement>(".mg-sep")];
    this.rest = [...list.querySelectorAll<HTMLElement>("[data-tail]")];
    this.want = Math.max(this.bar + 20, Math.min(this.bar + list.offsetHeight, this.bar + this.room(), MOST));
    if (!this.s.h || still()) this.s.h = this.want;
  }
  /** How much higher the message box can get: up to the chat's bar, less what already stands on it. */
  private room() {
    const main = this.box?.closest(".main"), head = main?.querySelector(".chathead");
    if (!this.box || !main) return MOST;
    const z = cssZoom(), top = this.box.getBoundingClientRect().top / z + (parseFloat(this.at.shell.style.height) || this.bar) - this.bar;
    const over = Math.max(0, ...[...this.box.querySelectorAll<HTMLElement>(":scope > .sprout.on")].map((e) => e.offsetHeight));
    return Math.max(120, top - (head || main).getBoundingClientRect()[head ? "bottom" : "top"] / z - 16 - over);
  }

  draw() {
    const { shell, scroll } = this.at, { bar, groups } = this, p = clamp(this.s.p), full = mix(bar, this.s.h, this.s.p), closed = p === 0;
    const rest = this.settled;
    if (!rest && shell.dataset.rest) this.from = scroll.scrollTop;
    if (rest) shell.dataset.rest = "1"; else delete shell.dataset.rest;
    shell.style.height = closed ? "" : full.toFixed(2) + "px";
    scroll.style.height = this.s.h.toFixed(2) + "px";
    if (this.box) { this.box.style.marginTop = closed ? "" : (bar - full).toFixed(2) + "px"; this.box.style.setProperty("--jobs", p.toFixed(3)); if (closed) delete this.box.dataset.jobs; else this.box.dataset.jobs = "1"; }
    if (!rest) scroll.scrollTop = this.from * p;
    const at = placeWords(p, bar, groups), put = (el: HTMLElement, y: number) => { el.style.transform = p < 1 ? `translateY(${y.toFixed(2)}px)` : ""; };
    groups.forEach((g, i) => {
      const { x, y, cut } = at[i];
      put(g.el, y);
      g.word.style.transform = p < 1 ? `translateX(${x.toFixed(2)}px)` : "";
      // (the margin keeps what comes after it where it is)
      g.ul.style.height = cut ? (g.rows - cut).toFixed(2) + "px" : ""; g.ul.style.marginBottom = cut ? cut.toFixed(2) + "px" : "";
      g.ul.style.visibility = closed ? "hidden" : "";
    });
    for (const el of this.rest) { put(el, at.length ? at[at.length - 1].y : 0); el.style.visibility = closed ? "hidden" : ""; }
    this.dots.forEach((d, i) => { const g = groups[i]; if (g) d.style.transform = `translateX(${g.word.offsetLeft + g.dx + g.word.offsetWidth + DOT}px)`; });
    if (this.keep && rest) this.follow();
  }
  /** A job that was opened stays in sight while the menu makes room for it. */
  show(el: HTMLElement) { this.keep = { el, until: performance.now() + 700 }; }
  private follow() {
    const { el, until } = this.keep!, { scroll } = this.at;
    if (performance.now() > until || !el.isConnected) { this.keep = null; return; }
    const z = cssZoom(), a = el.getBoundingClientRect(), b = scroll.getBoundingClientRect(), over = Math.min(a.bottom - b.bottom + 5, a.top - b.top - this.bar * z) / z;
    if (over > 0) scroll.scrollTop += over;
  }

  kick() {
    if (still()) { if (!this.pull) Object.assign(this.s, { p: this.to, v: 0 }); Object.assign(this.s, { h: this.want, hv: 0 }); this.draw(); return; }
    if (!this.raf) this.raf = requestAnimationFrame(this.tick);
  }
  private tick = (now: number) => {
    this.raf = 0;
    const s = this.s, secs = Math.min(0.05, (now - (this.then || now - 16)) / 1000); this.then = now;
    stepJobs(s, this.to, this.want, secs, !!this.pull);
    const there = !!this.pull || (Math.abs(this.to - s.p) < 0.0008 && Math.abs(s.v) < 0.01), high = Math.abs(this.want - s.h) < 0.2 && Math.abs(s.hv) < 2;
    if (there && !this.pull) { s.p = this.to; s.v = 0; }
    if (high) { s.h = this.want; s.hv = 0; }
    this.draw();
    if (!there || !high) this.kick(); else this.then = 0;
  };
  go(open: boolean) {
    if (open && this.s.p < 0.01) this.from = this.at.scroll.scrollTop = 0;
    this.to = open ? 1 : 0; this.measure(); this.kick();
  }
  /** The list changed: what is new is placed at once. */
  refresh() { this.measure(); this.draw(); this.kick(); }

  /* pulled by hand */
  down(e: PointerEvent) { if (!e.button) this.pull = { id: e.pointerId, y: e.clientY, p: this.s.p, ly: e.clientY, lt: e.timeStamp, v: 0, moved: false }; }
  /** Whether it is being pulled, and no press any more. */
  move(e: PointerEvent): boolean {
    const d = this.pull;
    if (!d || e.pointerId !== d.id || (!d.moved && Math.abs(e.clientY - d.y) < 5)) return false;
    if (!d.moved) { d.moved = true; d.y = e.clientY; this.measure(); try { this.at.bar.setPointerCapture(d.id); } catch {} }
    const span = (this.want - this.bar) * cssZoom(), dt = Math.max(1, e.timeStamp - d.lt);
    d.v = mix(d.v, (d.ly - e.clientY) / span / dt * 1000, 0.6); d.ly = e.clientY; d.lt = e.timeStamp;
    this.s.p = clamp(d.p + (d.y - e.clientY) / span); this.s.v = 0; this.draw();
    return true;
  }
  /** Let go of: which way it goes, or null when it was only a press. */
  up(e: PointerEvent): boolean | null {
    const d = this.pull;
    if (!d || e.pointerId !== d.id) return null;
    this.pull = null;
    if (!d.moved) { this.kick(); return null; }
    const v = e.timeStamp - d.lt > 80 ? 0 : d.v;
    this.s.v = clamp(v, -8, 8); this.to = letGo(this.s.p, v); this.kick();
    return this.to === 1;
  }
  stop() {
    cancelAnimationFrame(this.raf); this.raf = 0;
    if (this.box) { this.box.style.marginTop = ""; this.box.style.removeProperty("--jobs"); delete this.box.dataset.jobs; }
  }
}
