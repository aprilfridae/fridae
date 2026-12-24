import { test } from "node:test";
import assert from "node:assert/strict";
import { blocksOf } from "../src/chat/Settled";
import type { Part } from "../src/chat/chatStore";

let id = 0;
const pt = (k: string, more: Record<string, any> = {}): Part => ({ id: ++id, k, v: 0, born: 0, text: "words", ...more });
const talk = (n: number) => Array.from({ length: n }, (_, i) => pt(i % 3 === 0 ? "steps" : i % 3 === 1 ? "thinking" : "prose"));
const blocks = (parts: Part[]) => blocksOf(parts).filter((b): b is Part[] => Array.isArray(b));

test("a turn of ordinary length is drawn part by part", () => {
  const parts = talk(40);
  assert.deepEqual(blocksOf(parts), parts);
});

test("a long turn is gathered into blocks, with every part once and in its place", () => {
  const parts = talk(500);
  assert.deepEqual(blocksOf(parts).flat(), parts);
  assert.ok(blocksOf(parts).length < 80, `${blocksOf(parts).length} pieces`);
  const settled = new Set(blocks(parts).flat());
  assert.ok(parts.slice(-24).every((p) => !settled.has(p)), "the end, where the work goes on, stays as it is");
});

test("a block is worth folding: it holds a dozen paragraphs, however many unseen steps lie between them", () => {
  for (const between of [0, 2, 30]) {
    const parts = Array.from({ length: 60 }, () => [...Array.from({ length: between }, () => pt("steps")), pt("prose")]).flat();
    for (const b of blocks(parts)) assert.equal(b.filter((p) => p.k === "prose").length, 12, `${between} steps between`);
    assert.ok(blocks(parts).length >= 3);
  }
});

test("a growing turn never regroups the blocks it has", () => {
  const all = [...talk(200), pt("question"), ...talk(25), pt("apptool"), ...talk(9), pt("apptool"), ...talk(150)];
  let before: number[][] = [];
  for (let n = 1; n <= all.length; n++) {
    const now = blocks(all.slice(0, n)).map((b) => b.map((p) => p.id));
    assert.deepEqual(now.slice(0, before.length), before, `at ${n} parts`);
    before = now;
  }
  assert.ok(before.length > 5);
});

test("what can still change, be pressed or load is not put in a block", () => {
  const odd = [
    pt("prose", { streaming: true }), pt("prose", { unfinalized: true }), pt("prose", { pics: { "a.png": "x" } }), pt("thinking", { streaming: true }),
    pt("steps", { live: true }), pt("question"), pt("appcard"), pt("apptool"), pt("shots"), pt("err"), pt("xp"), pt("tex"), pt("compact"),
  ];
  const parts = odd.flatMap((o) => [...talk(30), o]).concat(talk(30));
  const settled = new Set(blocks(parts).flat());
  assert.ok(settled.size > 200);
  for (const o of odd) assert.ok(!settled.has(o), o.k);
  assert.deepEqual(blocksOf(parts).flat(), parts);
});
