import { test } from "node:test";
import assert from "node:assert/strict";
import { mergeOf, sayOf, sizeOf, toneOf, unsettled, type Pull } from "../src/chat/pull";
import { back } from "../src/remote/route";

const pull = (step: string, more: Partial<Pull> = {}): Pull => ({ number: 12, title: "Shine", url: "", repo: "", base: "main", state: "open", step, say: "Said", ...more });

test("Merge goes straight in only from a request that is ready", () => {
  assert.deepEqual(mergeOf(pull("ready")), { name: "Merge into main", send: {} });
  assert.deepEqual(mergeOf(pull("running"))!.send, { when_ready: true });
  assert.deepEqual(mergeOf(pull("waiting"))!.send, { when_ready: true });
  assert.equal(mergeOf(pull("running", { auto: true })), null, "it is already going to");
  for (const step of ["failing", "changes", "review"]) assert.deepEqual(mergeOf(pull(step))!.send, { anyway: true }, step);
  assert.equal(mergeOf(pull("failing"))!.name, "Merge anyway");
  for (const step of ["conflicts", "draft"]) assert.equal(mergeOf(pull(step)), null, step + " can't be merged from here");
  for (const state of ["merged", "closed"] as const) assert.equal(mergeOf(pull(state, { state })), null);
});

test("how it looks follows where it stands", () => {
  assert.deepEqual(["ready", "merged", "failing", "conflicts", "changes", "running", "waiting", "draft", "review"].map((s) => toneOf(pull(s))),
    ["good", "good", "bad", "bad", "bad", "quiet", "quiet", "quiet", "quiet"]);
  assert.deepEqual([sayOf(pull("ready")), sayOf(pull("running", { auto: true })), sayOf(pull("ready", { held: "It needs the merge queue." })), sayOf(pull("merged", { state: "merged", held: "x" }))],
    ["Said", "Merges when its checks pass", "It didn’t merge by itself. It needs the merge queue.", "Said"]);
  assert.equal(toneOf(pull("ready", { held: "x" })), "bad");
  assert.equal(unsettled(pull("running")) && unsettled(pull("waiting")) && unsettled(pull("")), true);
  assert.equal(unsettled(pull("ready")) || unsettled(pull("running", { state: "merged" })) || unsettled(null), false);
  assert.equal(sizeOf(pull("ready", { files: 1, add: 1200, del: 3 })), "1 file +1,200 −3");
  assert.equal(sizeOf(pull("ready", { files: 2, add: 7, del: 0 })), "2 files +7");
  assert.equal(sizeOf(pull("ready")), "");
});

test("another computer's requests name its own chats", () => {
  const r = back("srv", "/api/pulls", { ok: true, pulls: [{ number: 1, chat: "c1" }, { number: 2, chat: "" }] });
  assert.deepEqual(r.pulls.map((x: any) => x.chat), ["srv~c1", ""]);
});
