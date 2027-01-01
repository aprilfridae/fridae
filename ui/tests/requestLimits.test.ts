import { test } from "node:test";
import assert from "node:assert/strict";
import { limitsOf } from "../src/manager/requestLimits.ts";

test("blank budget fields disable each limit and reject partial or negative numbers", () => {
  assert.deepEqual(limitsOf("", "", ""), {usd:0,attempts:0,minutes:0});
  assert.deepEqual(limitsOf("1.25","4","10"),{usd:1.25,attempts:4,minutes:10});
  assert.equal(limitsOf("1.25x","1",""), null);
  assert.equal(limitsOf("","1.5",""), null);
  assert.equal(limitsOf("-1","","3"), null);
});
