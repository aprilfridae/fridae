import { test } from "node:test";
import assert from "node:assert/strict";
import { linkedJob, jobChat } from "../src/project/issueJobs";

test("an issue shows its current job and does not confuse adjacent issue numbers",()=>{
  const rows = [{id:"1",job:"old",state:"stopped"},{id:"11",job:"other",state:"done"},{id:"1",job:"current",state:"working"}];
  assert.equal(linkedJob(rows,"1")?.job,"current");
  assert.equal(linkedJob(rows,"11")?.job,"other");
  assert.equal(linkedJob(rows,"2"),undefined);
  assert.equal(linkedJob(rows.slice(0,1),"1"),undefined);
});

test("the worker link resolves on its computer without qualifying a remote chat twice",()=>{
  assert.equal(jobChat("mac","c1"),"mac~c1");
  assert.equal(jobChat("mac","pc~c1"),"pc~c1");
  assert.equal(jobChat("","c1"),"c1");
});
