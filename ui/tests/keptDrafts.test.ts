import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { readKept, writeKept } from "../src/chat/keptDrafts.ts";

const box = new Map<string, string>();
(globalThis as any).localStorage = { getItem: (k: string) => box.get(k) ?? null, setItem: (k: string, v: string) => { box.set(k, v); }, removeItem: (k: string) => { box.delete(k); } };
beforeEach(() => { writeKept({}); box.clear(); });
const draft = (v: string) => ({ v, s: 0, e: 0 });

test("a draft another tab wrote is left alone, and one sent here is taken away", () => {
  box.set("fridae_drafts", JSON.stringify({ other: { ...draft("theirs"), at: 5 } }));
  writeKept({ mine: draft("hello") }, 10);
  assert.deepEqual(Object.keys(readKept()).sort(), ["mine", "other"]);
  writeKept({}, 20);
  assert.deepEqual(Object.keys(readKept()), ["other"]);
});

test("only the newest 200 are kept, by when their text last changed", () => {
  const many: Record<string, any> = { old: draft("old") };
  writeKept(many, 1);
  for (let i = 0; i < 200; i++) many["c" + i] = draft("t" + i);
  writeKept(many, 2);
  const kept = readKept();
  assert.equal(Object.keys(kept).length, 200);
  assert.equal(kept.old, undefined);
});

test("damaged storage reads as no drafts", () => {
  for (const bad of ["{", "[]", "null", "3"]) { box.set("fridae_drafts", bad); assert.deepEqual(readKept(), {}); }
});
