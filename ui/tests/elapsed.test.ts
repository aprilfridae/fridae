import { test } from "node:test";
import assert from "node:assert/strict";
import { elapsed } from "../src/util.ts";

test("the working timer counts in hours once there is one", () => {
  assert.equal(elapsed(0), "0s");
  assert.equal(elapsed(59), "59s");
  assert.equal(elapsed(60), "1m 0s");
  assert.equal(elapsed(3599), "59m 59s");
  assert.equal(elapsed(3600), "1h 0m 0s");
  assert.equal(elapsed(1204 * 60 + 26), "20h 4m 26s");
});

test("a clock set back never shows a time below zero", () => {
  assert.equal(elapsed(-5), "0s");
});
