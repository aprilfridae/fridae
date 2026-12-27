import assert from "node:assert/strict";
import test from "node:test";
import { eyeOf, follow, Life, stillPose, type Mood } from "../src/ui/botMotion";

/** Numbers that look random and are the same each time. */
const dice = (seed: number) => () => { seed = (seed * 16807) % 2147483647; return seed / 2147483647; };
const live = (mood: Mood, seed = 7) => { const l = new Life(dice(seed)); l.become(mood); return l; };
const run = (l: Life, secs: number, look: { x: number; y: number } | null, each: () => void = () => {}) => { for (let i = 0; i < secs * 100; i++) { l.step(0.01, look); each(); } };
const middle = (l: Life) => { const [a, b] = l.pose().eyes; return { x: (a.x + b.x) / 2 - 16, y: a.y }; };

test("the eyes turn to where the pointer is, and never tilt", () => {
  for (const [look, x, y] of [[{ x: 9, y: 0 }, 1, 0], [{ x: -9, y: 0 }, -1, 0], [{ x: 0, y: 9 }, 0, 1], [{ x: 0, y: -9 }, 0, -1]] as const) {
    const l = live("calm"), was = middle(live("calm")).y; run(l, 1.2, look);
    const m = middle(l), at = l.pose().eyes;
    assert.equal(Math.sign(Math.round(m.x)), x); assert.equal(Math.sign(Math.round(m.y - was)), y);
    assert.equal(at[0].y, at[1].y, "both at one height");
    for (const i of [0, 1]) assert.ok(!eyeOf(l.pose(), i).at.includes("rotate"));
  }
  assert.ok(Math.hypot(follow({ x: 0.2, y: 0 }).x) < 0.1 && follow({ x: 20, y: 0 }).x > 0.99, "less when it is near");
});
test("they glide there, without a jump", () => {
  const l = live("calm"); let was = middle(l).x, most = 0;
  run(l, 1, { x: 9, y: 0 }, () => { const x = middle(l).x; most = Math.max(most, Math.abs(x - was)); was = x; });
  assert.ok(most < 0.55 && was > 3, `${most} ${was}`);
});
test("it blinks at uneven times", () => {
  const l = live("calm"), at: number[] = []; let shut = false;
  run(l, 60, { x: 3, y: 0 }, () => { const now = l.pose().eyes[0].h < 0.3; if (now && !shut) at.push(l.t); shut = now; });
  assert.ok(at.length > 9 && at.length < 40, String(at.length));
  const gaps = at.slice(1).map((t, i) => Math.round((t - at[i]) * 10)); assert.ok(new Set(gaps).size > 5);
});
test("at work it reads: along a line, back, and a line lower", () => {
  const l = live("busy"); let back = 0, was = middle(l), lowest = 0, right = 0;
  let from = was.x;
  run(l, 12, null, () => { const m = middle(l); if (m.x < was.x - 0.05) { if (from - m.x > 5) { back++; from = m.x; } } else from = m.x; lowest = Math.max(lowest, m.y - 15.7); right = Math.max(right, m.x); was = m; });
  assert.ok(back >= 4, `went back ${back} times`); assert.ok(lowest > 1.5 && right > 2.5, `${lowest} ${right}`);
});
test("when it needs the user it hops, and lands", () => {
  const l = live("needs"); let top = 0, hops = 0, up = false, flat = 1;
  run(l, 12, null, () => { const p = l.pose(), now = p.y < -1.5; if (now && !up) hops++; up = now; top = Math.min(top, p.y); flat = Math.min(flat, p.tall); });
  assert.ok(hops >= 3 && hops < 9, String(hops)); assert.ok(top < -2.5 && top > -8, String(top)); assert.ok(flat < 0.88, "it gathers itself first");
});
test("pointed at it is glad, asleep its eyes stay shut", () => {
  const l = live("calm"); l.point(true); run(l, 0.8, { x: 0, y: 0 }); assert.ok(l.pose().arc && l.pose().bend > 0.9);
  l.point(false); run(l, 0.8, { x: 0, y: 0 }); assert.ok(!l.pose().arc);
  const z = live("asleep"); z.point(true); run(z, 5, { x: 5, y: 0 }, () => assert.ok(z.pose().arc && z.pose().bend < 0));
  z.point(false); z.become("calm"); run(z, 3, null); assert.ok(!z.pose().arc, "and it wakes");
});
test("the eyes stay on the face, and it comes to rest", () => {
  for (const mood of ["calm", "busy", "needs", "asleep"] as Mood[]) for (const look of [{ x: 40, y: 40 }, { x: -40, y: -40 }, null]) {
    const l = live(mood, 11); run(l, 20, look, () => { for (const e of l.pose().eyes) assert.ok(Math.hypot(e.x - 16, e.y - 16) < 10.5, `${mood} ${e.x} ${e.y}`); });
  }
  const l = live("calm"); let still = 0, all = 0;
  run(l, 40, { x: 4, y: 1 }, () => { all++; if (l.rests) { still++; assert.ok(l.wakes >= 0 && l.wakes < 7); } });
  assert.ok(still / all > 0.6, `rests ${Math.round((100 * still) / all)}% of the time`);
  assert.ok(stillPose("asleep").arc && !stillPose("busy").arc);
});
test("on a page left alone it hardly moves", () => {
  const l = live("calm"); l.quiet = true; let moves = 0, all = 0;
  run(l, 120, null, () => { all++; if (!l.rests) moves++; });
  assert.ok(moves / all < 0.12, `moves ${Math.round((100 * moves) / all)}% of the time`);
  assert.ok(moves > 0, "but it still blinks");
});
