import assert from "node:assert/strict";
import test from "node:test";
import { low } from "../src/ui/botDither";
import { dayAt, dotOf as at, heightOf, placeOf, radii, type Beam } from "../src/usage/ring";

const { from: F, to: T } = radii(300);
/** What stands at a dot of the picture, in words. */
function dotOf(px: number, py: number, dx: number, dy: number, size: number, beams: Beam[], lamp: { x: number; y: number }) {
  const p = placeOf(dx, dy, size, beams.length); if (!p) return null;
  const d = at(p.r, p.side, p.nx, p.ny, low(px, py), low(px + 2, py + 1), beams[p.day], F, T, lamp.x, lamp.y);
  return d === 0 ? null : d === 1 ? { who: -1, tone: 0 } : { who: Math.floor((d - 2) / 3), tone: ((d - 2) % 3) - 1 };
}
const SIZE = 300, UP = { x: -0.62, y: -0.78 };
const beam = (long: number, more: Partial<Beam> = {}): Beam => ({ long, parts: [[0, 0.5], [1, 1]], main: 0, full: 1, ...more });
/** Everything drawn along one day's middle, a few dots wide, by distance from the middle. */
function along(beams: Beam[], i: number, r: number) {
  const a = -Math.PI / 2 + Math.PI * 0.035 + ((Math.PI * 1.93) * (i + 0.5)) / beams.length, out = [];
  for (let k = -4; k < 4; k++) for (let j = 0; j < 4; j++) { const x = Math.cos(a) * (r + j * 2) - Math.sin(a) * k, y = Math.sin(a) * (r + j * 2) + Math.cos(a) * k; out.push(dotOf(Math.floor((x + 150) / 2), Math.floor((y + 150) / 2), x, y, SIZE, beams, UP)); }
  return out;
}

test("the days go round from the top, and there is a gap between today and the first", () => {
  assert.equal(Math.floor(dayAt(-Math.PI / 2 + 0.2, 30)), 0); assert.equal(Math.floor(dayAt(-Math.PI / 2 - 0.2, 30)), 29);
  assert.equal(Math.floor(dayAt(Math.PI / 2, 30)), 15); assert.equal(dayAt(-Math.PI / 2, 30), -1);
  assert.ok(heightOf(4, 400) > 0.15 && heightOf(4, 400) < 0.17 && heightOf(400, 400) === 1 && heightOf(0, 5) === 0);
});

test("a beam is whole at its root, falls apart at its end, and its parts keep their order", () => {
  const beams = Array.from({ length: 14 }, (_, i) => beam(i === 4 ? 80 : 0)), { from } = radii(SIZE), who = (r: number) => along(beams, 4, from + r).filter((d) => d && d.who >= 0);
  assert.equal(who(8).length, 32); assert.ok(who(8).every((d) => d!.who === 0)); assert.ok(who(55).every((d) => d!.who === 1));
  assert.ok(who(70).length > 0 && who(70).length < 32); assert.equal(who(112).length, 0);
});

test("the light side is lighter than the far side, and turns with the lamp", () => {
  const beams = Array.from({ length: 14 }, () => beam(80)), tone = (i: number, lamp: { x: number; y: number }) => {
    const { from } = radii(SIZE); let t = 0;
    for (let y = 0; y < 150; y++) for (let x = 0; x < 150; x++) { const dx = x * 2 - 149, dy = y * 2 - 149; if (Math.floor(dayAt(Math.atan2(dy, dx), 14)) === i) { const r = Math.hypot(dx, dy); if (r > from && r < from + 60) t += dotOf(x, y, dx, dy, SIZE, beams, lamp)?.tone || 0; } }
    return t;
  };
  assert.ok(tone(12, UP) > 0 && tone(5, UP) < 0);
  assert.ok(tone(5, { x: 0.6, y: 0.8 }) > 0 && tone(12, { x: 0.6, y: 0.8 }) < 0);
});

test("days that are not pointed at are thinned out, not gone", () => {
  const all = along([beam(80), beam(80, { full: 0.26 })], 0, radii(SIZE).from + 20).filter(Boolean).length, thin = along([beam(80), beam(80, { full: 0.26 })], 1, radii(SIZE).from + 20).filter((d) => d && d.who >= 0).length;
  assert.ok(all === 32 && thin > 2 && thin < 16, `${thin}`);
});
