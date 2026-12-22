import { test } from "node:test";
import assert from "node:assert/strict";
import { askOf, mergeOf, sayOf, sizeOf, toneOf, unsettled, type Pull } from "../src/chat/pull";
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

test("a chat is asked for what is in the way, by name", () => {
  const conflict = askOf(pull("conflicts", { conflicts: ["shop.luau", "GAME.md"] }))!;
  assert.equal(conflict.hint, "shop.luau, GAME.md");
  assert.match(conflict.text, /^Pull request #12 conflicts with main in shop\.luau, GAME\.md\. Bring main into your branch/);
  assert.match(askOf(pull("failing", { checks: { done: 2, total: 2, failed: ["tests", "lint"] } }))!.text, /^Checks failed on pull request #12: tests, lint\./);
  assert.match(askOf(pull("changes"))!.text, /review of pull request #12/);
  for (const step of ["ready", "running", "waiting", "draft"]) assert.equal(askOf(pull(step)), null, step);
  assert.equal(askOf(pull("conflicts", { state: "closed" })), null);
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
