import { test } from "node:test";
import assert from "node:assert/strict";
import { Pace, motion, onStill, setMotion, still, switchSheets, underMotion } from "../src/motion";
import { searchSettings } from "../src/settings/search";
import { shine } from "../src/chat/Twinkle";

/* a screen that refreshes `hz` times a second, on a clock the test moves */
let clock = 1000;   /* it goes on from one test to the next: loops of one pace share when they last drew */
function screenAt(hz: number) {
  const g = globalThis as any, was = [g.requestAnimationFrame, g.cancelAnimationFrame, g.setTimeout, g.clearTimeout, performance.now] as const;
  let now = (clock += 10_000), ids = 0, frames = 0;
  const raf = new Map<number, (t: number) => void>(), timers = new Map<number, { at: number; fn: () => void }>();
  g.requestAnimationFrame = (fn: any) => { raf.set(++ids, fn); return ids; };
  g.cancelAnimationFrame = (id: number) => { raf.delete(id); };
  g.setTimeout = (fn: any, ms = 0) => { timers.set(++ids, { at: now + ms, fn }); return ids; };
  g.clearTimeout = (id: number) => { timers.delete(id); };
  performance.now = () => now;
  return {
    /* frames the page asked for: each one makes the browser lay out and paint, changed or not */
    asked: () => frames,
    run(ms: number) {
      const end = now + ms, gap = 1000 / hz;
      while (now + gap <= end) {
        now += gap;
        for (const [id, t] of [...timers]) if (t.at <= now) { timers.delete(id); t.fn(); }
        const due = [...raf.values()]; raf.clear();
        if (due.length) frames++;
        due.forEach((fn) => fn(now));
      }
    },
    off() { [g.requestAnimationFrame, g.cancelAnimationFrame, g.setTimeout, g.clearTimeout] = was; performance.now = was[4]; clock = now; },
  };
}

for (const hz of [60, 144, 240]) test(`a paced loop asks a ${hz} Hz screen for about 30 frames a second, not ${hz}`, () => {
  const s = screenAt(hz), pace = new Pace(33);
  try {
    let drawn = 0;
    const draw = () => { drawn++; pace.ask(draw); };
    pace.ask(draw);
    s.run(1000);
    assert.ok(drawn >= 26 && drawn <= 36, `drew ${drawn} times`);
    assert.equal(s.asked(), drawn, "no frame is asked for only to be thrown away");
  } finally { pace.stop(); s.off(); }
});

test("loops of one pace are drawn in the same frames", () => {
  const s = screenAt(144), one = new Pace(33), two = new Pace(33);
  try {
    let a = 0, b = 0;
    const first = () => { a++; one.ask(first); }, second = () => { b++; two.ask(second); };
    one.ask(first); s.run(12); two.ask(second);
    s.run(1000);
    assert.ok(a >= 26 && b >= 26, `${a} ${b}`);
    assert.ok(s.asked() <= a + 1, `${s.asked()} frames for ${a}`);
    one.stop(); const was = b; s.run(500);
    assert.ok(b > was + 10, "one that stops leaves the other running");
  } finally { one.stop(); two.stop(); s.off(); }
});

Object.assign(document, { styleSheets: [], visibilityState: "visible" });   /* the tests' page has neither */

test("a paced loop starts on the next frame, asks once at a time and stops when told", () => {
  const s = screenAt(144), pace = new Pace(33);
  try {
    let drawn = 0;
    pace.ask(() => { drawn++; }); pace.ask(() => { drawn++; });
    assert.equal(pace.on, true);
    s.run(8);
    assert.equal(drawn, 1);
    assert.equal(pace.on, false);
    pace.ask(() => { drawn++; });
    pace.stop();
    s.run(200);
    assert.equal(drawn, 1);
    assert.equal(pace.on, false);
  } finally { s.off(); }
});

test("the Animations setting wins over the system, and tells those who draw", () => {
  let told = 0;
  const off = onStill(() => { told++; });
  try {
    assert.equal(motion.get(), "system");
    assert.equal(still(), false, "the system here asks for nothing");
    setMotion("off"); assert.equal(still(), true);
    setMotion("on"); assert.equal(still(), false);
    assert.equal(told, 2);
  } finally { off(); setMotion("system"); }
  assert.equal(told, 2, "not after it stopped listening");
});

test("a stylesheet's reduced-motion conditions follow the setting", () => {
  const reduce = "(prefers-reduced-motion: reduce)", moves = "(hover: hover) and (prefers-reduced-motion: no-preference)";
  const YES = "(min-width: 0px)", NO = "(max-width: 0px)";
  assert.equal(underMotion(reduce, "off"), YES);
  assert.equal(underMotion(reduce, "on"), NO);
  assert.equal(underMotion(moves, "off"), "(hover: hover) and " + NO);
  assert.equal(underMotion(moves, "on"), "(hover: hover) and " + YES);
  assert.equal(underMotion("(prefers-reduced-motion)", "off"), YES);
  assert.equal(underMotion(reduce, "system"), reduce);
  assert.equal(underMotion("(max-width: 600px)", "off"), "(max-width: 600px)");
});

test("switching back to the system gives every rule its own words again", () => {
  const rule = (mediaText: string, cssRules: any[] = []) => ({ media: { mediaText }, cssRules });
  const inner = rule("(prefers-reduced-motion: no-preference)"), outer = rule("(max-width: 600px)", [inner]), plain = rule("(prefers-reduced-motion: reduce)");
  const locked = { get cssRules(): any { throw new Error("another site's stylesheet"); } };
  const sheets = [locked, { cssRules: [plain, outer, { selectorText: ".a" }] }] as any;
  switchSheets(sheets, "off");
  assert.deepEqual([plain, outer, inner].map((r) => r.media.mediaText), ["(min-width: 0px)", "(max-width: 600px)", "(max-width: 0px)"]);
  switchSheets(sheets, "on");
  assert.deepEqual([plain, inner].map((r) => r.media.mediaText), ["(max-width: 0px)", "(min-width: 0px)"]);
  switchSheets(sheets, "system");
  assert.deepEqual([plain, outer, inner].map((r) => r.media.mediaText), ["(prefers-reduced-motion: reduce)", "(max-width: 600px)", "(prefers-reduced-motion: no-preference)"]);
});

test("the setting is found by the words people use for it", () => {
  for (const q of ["animations", "motion", "slow", "performance"]) assert.ok(searchSettings(q).some((h) => h.target === "set-motion"), q);
});

test("the light over the words of a busy chat moves about 30 times a second on any screen, and not at all when still", () => {
  const s = screenAt(144), moves: number[] = [];
  let paused = false, ended = false;
  const run = { pause() { paused = true; }, cancel() { ended = true; }, set currentTime(v: number) { moves.push(v); } };
  const words = { animate: () => run } as unknown as HTMLElement;
  let off = () => {};
  try {
    off = shine(words);
    assert.ok(paused, "the browser does not run it by itself: that would be a frame at every refresh");
    s.run(1000);
    assert.ok(moves.length >= 26 && moves.length <= 36, `moved ${moves.length} times`);
    assert.equal(s.asked(), moves.length, "no frame is asked for only to be thrown away");
    assert.equal(new Set(moves).size, moves.length, "every move goes somewhere");
    setMotion("off"); s.run(200); moves.length = 0;
    s.run(500);
    assert.equal(moves.length, 0, "still");
    setMotion("on"); s.run(500);
    assert.ok(moves.length > 5, "it runs again as soon as it may");
    off(); s.run(100); moves.length = 0;
    s.run(500);
    assert.equal(moves.length, 0, "and ends with the words");
    assert.ok(ended);
  } finally { off(); setMotion("system"); s.off(); }
});

test("no style rule looks at the style attribute", async () => {
  const { readFileSync, readdirSync } = await import("node:fs"), src = "ui/src";   /* the tests run at the top of the repository */
  /* inside :has() one such rule has every inline style that is written, anywhere, restyle all that is around it */
  for (const f of readdirSync(src, { recursive: true }) as string[]) if (f.endsWith(".css")) assert.doesNotMatch(readFileSync(src + "/" + f, "utf8"), /\[style/, f);
});
