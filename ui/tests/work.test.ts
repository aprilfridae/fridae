import { test } from "node:test";
import assert from "node:assert/strict";
import { hasWork, pastWords, spell, workOf } from "../src/chat/work.ts";

const step = (t: string, more = {}) => ({ t, d: "", call: "", out: "", open: false, ...more });
const thought = (id: number, text: string) => ({ id, k: "thinking", text });
const steps = (id: number, ...list: any[]) => ({ id, k: "steps", list });

test("the log keeps thoughts and steps in the order they happened and leaves out everything else", () => {
  const parts = [thought(1, "Plan it"), steps(2, step("Read a file"), step("Making the summary", { app: true })), { id: 3, k: "prose", text: "Hi" }, thought(4, "  "), steps(5, step("Ran a command"))];
  assert.deepEqual(workOf(parts).map((x) => (x.k === "thought" ? x.text : x.step.t)), ["Plan it", "Read a file", "Ran a command"]);
  assert.equal(new Set(workOf(parts).map((x) => x.key)).size, 3);
  assert.equal(hasWork(parts), true);
});

test("a plain reply, an empty thought and the app's own lines are no work", () => {
  assert.equal(hasWork([{ id: 1, k: "prose", text: "Hi" }, thought(2, ""), steps(3), steps(4, step("Waiting", { app: true }))]), false);
});

test("a finished turn says how long it took and how many steps", () => {
  assert.equal(pastWords([steps(1, step("a"), step("b"))], 134.4), "Worked for 2m 14s · 2 steps");
  assert.equal(pastWords([steps(1, step("a"))], 0.3), "Worked for 1s · 1 step");
  assert.equal(pastWords([steps(1, step("a"))], 72266), "Worked for 20h 4m 26s · 1 step");
  assert.equal(pastWords([steps(1, step("a"))], 0), "Worked · 1 step");
  assert.equal(pastWords([thought(1, "Hm")], 12), "Thought for 12s");
  assert.equal(pastWords([{ id: 1, k: "prose", text: "Hi" }], 7), "Worked for 7s");
  assert.equal(pastWords([{ id: 1, k: "prose", text: "Hi" }], 0), "");
  assert.equal(spell(3725), "1h 2m");
});
