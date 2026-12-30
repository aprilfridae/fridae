import { test } from "node:test";
import assert from "node:assert/strict";
import { price, explain, limitsOf } from "../src/manager/jobCost.ts";

test("job value distinguishes reports, estimates and missing prices", () => {
  const total = {turns:3, reported:1, estimated:0.25, unknown:1};
  assert.equal(price(total), "$1.25 API value · 1 unpriced");
  assert.match(explain(total), /\$1.00 reported.*\$0.25 estimated.*1 unpriced/);
  assert.equal(price({...total,reported:0, estimated:0, unknown:3}),"Price unknown");
  assert.equal(price({...total,reported:0,estimated:0.001,unknown:0}),"<$0.01 estimated");
  assert.equal(price(undefined),"");
  assert.equal(price({...total,turns:0}),"");
});

test("blank budget fields disable each limit and reject partial or negative numbers", () => {
  assert.deepEqual(limitsOf("", "", ""), {usd:0,attempts:0,minutes:0});
  assert.deepEqual(limitsOf("1.25","4","10"),{usd:1.25,attempts:4,minutes:10});
  assert.equal(limitsOf("1.25x","1",""), null);
  assert.equal(limitsOf("","1.5",""), null);
  assert.equal(limitsOf("-1","","3"), null);
});
