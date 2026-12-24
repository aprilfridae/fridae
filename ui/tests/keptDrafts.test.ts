import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";
import { loadKept, readKept, sentElsewhere, writeKept } from "../src/chat/keptDrafts.ts";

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

test("a draft that another window sent stays gone, whatever is typed here", () => {
  box.set("fridae_drafts", JSON.stringify({ a: { ...draft("please deploy"), at: 5 } }));
  const here: Record<string, any> = { ...loadKept() };
  box.set("fridae_drafts", "{}");
  here.b = draft("hello");
  writeKept(here);
  assert.deepEqual(Object.keys(readKept()), ["b"]);
  assert.deepEqual(sentElsewhere(), [["a", "please deploy"]]);
  assert.deepEqual(sentElsewhere(), [], "said once");
  here.a = draft("please deploy, then test");
  writeKept(here);
  assert.equal(readKept().a.v, "please deploy, then test", "changed here since, so it is this window's own");
});

test("clearing a draft here leaves what another window has typed there since", () => {
  box.set("fridae_drafts", JSON.stringify({ a: { ...draft("first"), at: 5 } }));
  loadKept();
  box.set("fridae_drafts", JSON.stringify({ a: { ...draft("second message"), at: 9 } }));
  writeKept({});
  assert.equal(readKept().a.v, "second message");
});
