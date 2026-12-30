/* Whether the interface moves, and how often it is drawn while it does.
   Animations (Settings, Appearance) is on, off, or what the system asks for. Scripts ask `still()`. Stylesheets keep
   their ordinary prefers-reduced-motion blocks, and the setting decides which of those hold. */
import { cell } from "./store";

export type Motion = "system" | "on" | "off";
const KEY = "motion";
const kept = (): Motion => { try { const v = localStorage.getItem(KEY); return v === "on" || v === "off" ? v : "system"; } catch { return "system"; } };
export const motion = cell<Motion>(kept());

const system = typeof matchMedia === "function" ? matchMedia("(prefers-reduced-motion: reduce)") : null;
export const still = (): boolean => { const m = motion.get(); return m === "system" ? !!system?.matches : m === "off"; };

const watchers = new Set<() => void>();
/** `f` is called when `still()` may say something else than before. Gives back how to stop that. */
export function onStill(f: () => void) { watchers.add(f); return () => { watchers.delete(f); }; }
const tell = () => watchers.forEach((f) => f());
system?.addEventListener?.("change", () => { if (motion.get() === "system") tell(); });

const TERM = /\(\s*prefers-reduced-motion\s*(?::\s*(reduce|no-preference)\s*)?\)/g;
/** A media condition as the setting has it: a term about motion becomes one that always holds, or never does. */
export const underMotion = (text: string, m: Motion) => m === "system" ? text
  : text.replace(TERM, (_term, want) => ((want === "no-preference") === (m === "on") ? "(min-width: 0px)" : "(max-width: 0px)"));

const written = new WeakMap<object, string>();   /* a switched rule's own condition */
export function switchSheets(sheets: Iterable<CSSStyleSheet>, m: Motion) {
  const walk = (rules: Iterable<any>) => {
    for (const r of rules) {
      const own: string = written.get(r) ?? r.media?.mediaText ?? "";
      if (own.includes("prefers-reduced-motion")) { written.set(r, own); r.media.mediaText = underMotion(own, m); }
      if (r.cssRules?.length) walk(r.cssRules);
    }
  };
  for (const s of sheets) {
    let rules: CSSRuleList;
    try { rules = s.cssRules; } catch { continue; }   /* a stylesheet from elsewhere is not readable */
    walk(rules);
  }
}

let switched = false;
/** Puts the setting on the page's stylesheets. Called again whenever one is loaded or replaced. */
export function dressPage() {
  const m = motion.get();
  if (m === "system" && !switched) return;
  switched = m !== "system";
  switchSheets(document.styleSheets, m);
}
export function setMotion(m: Motion) {
  motion.set(m);
  try { if (m === "system") localStorage.removeItem(KEY); else localStorage.setItem(KEY, m); } catch {}
  dressPage(); tell();
}
dressPage();
window.addEventListener("usertheme", dressPage);

/** How far apart the frames of a drawing that runs for as long as an AI works are: about 30 a second. */
export const BUSY_MS = 33;
/* Everything that is drawn at one pace is drawn in the same frames: two loops of thirty frames a second that each keep
   their own time have the browser style and paint the page sixty times. */
class Beat {
  private raf = 0; private timer: any = 0; private last = -Infinity; private due = new Map<Pace, (now: number) => void>();
  constructor(private ms: number) {}
  has(p: Pace) { return this.due.has(p); }
  join(p: Pace, fn: (now: number) => void) {
    this.due.set(p, fn);
    if (this.raf || this.timer) return;
    const frame = () => {
      this.timer = 0;
      this.raf = requestAnimationFrame((now) => { this.raf = 0; this.last = performance.now(); const all = [...this.due.values()]; this.due.clear(); for (const f of all) try { f(now); } catch (e) { setTimeout(() => { throw e; }); } });   /* one that fails does not stop the others */
    };
    /* a few ms early, so the frame it is meant for is not missed. (Counted from when the last one was really drawn: its own
       time can lie well before that.) */
    const left = this.ms - 4 - (performance.now() - this.last);
    if (left > 0) this.timer = setTimeout(frame, left); else frame();
  }
  leave(p: Pace) {
    if (!this.due.delete(p) || this.due.size) return;
    clearTimeout(this.timer); if (this.raf) cancelAnimationFrame(this.raf); this.timer = this.raf = 0;
  }
}
const beats = new Map<number, Beat>();
/** A loop drawn at most every `ms`, whatever the screen's refresh rate. It waits on a timer: a frame that is asked for
    makes the browser lay out and paint the page, also when nothing is drawn in it. */
export class Pace {
  private beat: Beat;
  constructor(ms: number) { this.beat = beats.get(ms) || new Beat(ms); beats.set(ms, this.beat); }
  get on() { return this.beat.has(this); }
  ask(fn: (now: number) => void) { if (!this.on) this.beat.join(this, fn); }
  stop() { this.beat.leave(this); }
}
