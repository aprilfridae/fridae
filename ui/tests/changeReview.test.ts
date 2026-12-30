import { test } from "node:test";
import assert from "node:assert/strict";
import { anchor, classify, reviewFor, sendReview } from "../src/changes/reviewNotes.ts";

const file = { path: "worker.ts", status: "M", add: 2, del: 1,
  diff: "@@ -6 +6 @@\n-a\n+b\n@@ -20,3 +20,4 @@\n before\n-return run()\n+if (live) return\n+return resume()\n after" };
const note = { ...anchor(file, "sha-one", 3), text: "Also test offline." };

test("review quotes the selected hunk with changed line numbers and nearby context", () => {
  assert.equal(note.range, "21–22");
  assert.equal(note.path, file.path);
  assert.match(note.quote, /before[\s\S]*return resume\(\)[\s\S]*after/);
  assert.ok(!note.quote.includes("-a\n"));
  assert.equal(anchor({ ...file, diff:"@@ -4 +3,0 @@\n-gone" }, "two", 0).range, "old 4");
  assert.equal(anchor({ ...file, diff:"", binary:true }, "two", -1).range, "");
});

test("send one review to its original paired chat, even on a double click", async () => {
  const store = reviewFor("box~worker");
  const other = reviewFor("worker");
  store.set({ drafts: [note, { ...note, path:"queue.ts", after:"sha-two", text:"Second comment" }] });
  const calls: any[] = [];
  const send = async (p: any) => { calls.push(p); return { ok: true }; };
  await Promise.all([sendReview("box~worker", {}, send), sendReview("box~worker", {}, send)]);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].agent, "box~worker");
  assert.match(calls[0].text, /worker.ts[\s\S]*sha-one[\s\S]*Also test offline[\s\S]*queue.ts[\s\S]*sha-two[\s\S]*Second comment/);
  assert.equal(other.get().drafts.length, 0);
  assert.equal(store.get().drafts.length, 0);
  assert.equal(store.get().sent?.length, 2);
});

test("lost reply keeps the draft and reuses the request id without automatic resend", async () => {
  const store = reviewFor("lost");
  store.set({ drafts:[note] });
  const ids: string[] = [];
  await sendReview("lost", {}, async p => { ids.push(p.client_request_id); throw Error("offline"); });
  assert.equal(ids.length, 1);
  assert.ok(store.get().error);
  assert.deepEqual(store.get().drafts, [note]);
  await sendReview("lost", {}, async p => { ids.push(p.client_request_id); return {ok:true}; });
  assert.ok(ids[0] && ids[0] === ids[1]);
  assert.equal(store.get().drafts.length, 0);
});

test("a changed line needs verification, ambiguous moves never count as fixed", () => {
  const next = { ...file, diff:"@@ -21 +21 @@\n-if (live) return\n+if (pending) return" };
  assert.equal(classify(note, []), "No new edits");
  assert.equal(classify(note, [next]), "Updated · verify");
  assert.equal(classify(note, [{...next, diff:next.diff+"\n@@ -34 +34 @@\n+if (live) return"}]), "Check location");
  assert.equal(classify(note, [{...next, old:note.path, path:"new.ts"}]), "Check location");
  assert.equal(classify(note, [{...next, big:true}]), "Check location");
});

test("no empty submissions, oversized partial batches or sends while editing", async () => {
  const book = reviewFor("bounds");
  const send = async () => assert.fail("must not submit");
  await sendReview("bounds", {}, send);
  book.set({drafts:[note], editing:{index:0,note}});
  await sendReview("bounds", {}, send);
  book.set({drafts:Array.from({length:18}, () => ({...note,text:"x".repeat(4000)}))});
  await sendReview("bounds", {}, send);
  assert.equal(book.get().drafts.length,18);
  assert.match(book.get().error!, /too long/);
});

test("rejection preserves prior feedback and the unsent review", async () => {
  const book = reviewFor("closed");
  book.set({sent:[note],drafts:[{...note, text:"another"}]});
  await sendReview("closed", {}, async () => ({ok:false, error:"Original chat closed"}));
  assert.equal(book.get().sent?.length,1);
  assert.equal(book.get().drafts[0].text,"another");
  assert.match(book.get().error!, /closed/);
});

test("ambiguous matches and unrelated replacements require a fresh look", () => {
  assert.equal(classify(note,[{...file,diff:"@@ -21 +21 @@\n-old unrelated code\n+new code"}]),"Check location");
  assert.equal(classify(note,[{...file,diff:"@@ -21 +21 @@\n-if (live) return\n+if (pending) return\n@@ -45 +45 @@\n-if (live) return\n+if (pending) return"}]),"Check location");
});

test("matching uses the whole path even when two files have the same name", () => {
  assert.equal(classify({...note,path:"src/worker.ts"},[{...file,path:"tests/worker.ts"}]),"No new edits");
});
