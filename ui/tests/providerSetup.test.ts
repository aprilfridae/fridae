import {test} from "node:test";
import assert from "node:assert/strict";
import {readyProviders, setupBusy, canRetrySignIn} from "../src/providerSetup.ts";

test("installing a CLI or reading stale sign-in data never finishes setup", () => {
  const installed = {chatgpt:true, gemini:false};
  assert.deepEqual(readyProviders({installed}), []);
  assert.deepEqual(readyProviders({installed,sign_in:{gemini:{offered:true,state:"in"}}}), []);
  assert.deepEqual(readyProviders({installed,sign_in:{chatgpt:{offered:true,state:"in"}}}), ["chatgpt"]);
  assert.deepEqual(readyProviders({installed:{opencode:true},opencode:{signed_in:["OpenCode"]}}), ["opencode"]);
});
test("fast updates through install, the browser handoff and the final account probe", () => {
  for(const state of [{install:{now:"claude"}},{install:{waiting:["gemini"]}},{opencode:{login:{state:"waiting"}}},
    {installed:{chatgpt:true},sign_in:{chatgpt:{offered:true,checked:false,state:"unknown",login:{state:"done"}}}}])
    assert.equal(setupBusy(state),true);
  assert.equal(setupBusy({sign_in:{chatgpt:{state:"in",checked:true}}}),false);
});
test("every inconclusive provider check has a recovery path without bypassing confirmation", () => {
  const s={offered:true,state:"unknown",checked:true};
  assert.equal(canRetrySignIn(s),true);
  assert.equal(canRetrySignIn({...s,login:{state:"waiting"}}),false);
  assert.equal(canRetrySignIn({...s,offered:false}),false);
  assert.equal(canRetrySignIn({...s,verify:true}),false);
});
test("an unsupported chat runner or a sign-in in progress cannot complete setup", () => {
  const installed={cursor:true,opencode:true};
  assert.deepEqual(readyProviders({installed,offered:["chatgpt"],sign_in:{cursor:{offered:true,state:"in"}}}),[]);
  assert.deepEqual(readyProviders({installed,opencode:{signed_in:["Demo"],login:{state:"waiting"}}}),[]);
  assert.equal(setupBusy({installed,opencode:{known:true,checked:false,login:{state:"done"}}}),true);
});
