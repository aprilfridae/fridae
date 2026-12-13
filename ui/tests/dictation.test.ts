import { test } from "node:test";
import assert from "node:assert/strict";
import { Dictation, dictationPrefix } from "../src/chat/dictation.ts";

const speech = new Float32Array(100).fill(.06), silence = new Float32Array(100);
const feed = (d: Dictation, n: number, sample = speech) => {
  for (let i = 0; i < n; i++) d.push(sample);
};
const tick = () => new Promise(resolve => setImmediate(resolve));

test("live hypotheses replace the tail, preserve earlier phrases, and flush on finish", async () => {
  const words = ["Bring the base", "Bring the bass.", "Leave room."], seen: string[] = [];
  const d = new Dictation(1000, async () => words.shift()!, t => seen.push(t));
  feed(d, 9); await tick();
  assert.deepEqual(seen, ["Bring the base"]);
  feed(d, 7, silence); await tick();
  feed(d, 5);
  assert.equal(await d.finish(), "Bring the bass. Leave room.");
  assert.equal(words.length, 0);
});

test("coalesces slow recognition, then waits for the last audio exactly once", async () => {
  const calls: number[] = [];
  const releases: ((text: string) => void)[] = [];
  const d = new Dictation(1000, parts => {
    calls.push(parts.reduce((n, a) => n + a.length, 0));
    return new Promise(resolve => releases.push(resolve));
  }, () => {});
  feed(d, 35);
  const result = d.finish();
  assert.equal(calls.length, 1);
  releases.shift()!("Before"); await tick();
  assert.equal(calls.length, 2);
  assert.equal(calls[1], 3500);
  releases.shift()!("After");
  assert.equal(await result, "After");
});

test("silence stays quiet and a canceled result cannot update a different draft", async () => {
  const seen: string[] = [];
  const d = new Dictation(1000, async () => "late", t => seen.push(t));
  feed(d, 30, silence); await tick();
  assert.deepEqual(seen, []);
  feed(d, 10); d.cancel(); await tick();
  assert.deepEqual(seen, []);
});

test("continuous speech has bounded windows even without a pause", async () => {
  const sizes: number[] = [];
  const d = new Dictation(1000, async parts => {
    sizes.push(parts.length); return "phrase";
  }, () => {});
  feed(d, 290);
  assert.equal(await d.finish(), "phrase phrase phrase");
  assert.ok(Math.max(...sizes) <= 125);
});

test("a failed last window keeps the latest usable draft", async () => {
  let calls = 0;
  const d = new Dictation(1000, async () => {
    if (calls++) throw new Error("offline");
    return "First pass";
  }, () => {});
  feed(d, 9); await tick(); feed(d, 3);
  await assert.rejects(d.finish(), /offline/);
  assert.equal(d.text, "First pass");
});

test("a blank final decode doesn't erase the visible words", async () => {
  let calls = 0;
  const d = new Dictation(1000, async () => calls++ ? "" : "Last words", () => {});
  feed(d, 9); await tick(); feed(d, 3);
  assert.equal(await d.finish(), "Last words");
});

test("another take appends without changing the existing draft or adding duplicate spaces", () => {
  assert.equal(dictationPrefix(""), "");
  assert.equal(dictationPrefix("First take.") + "Second.", "First take. Second.");
  assert.equal(dictationPrefix("Typed ") + "words", "Typed words");
  assert.equal(dictationPrefix("Line one\n") + "Line two", "Line one\nLine two");
  assert.equal(dictationPrefix("  keep  my spacing"), "  keep  my spacing ");
});
