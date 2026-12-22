import { test } from "node:test";
import assert from "node:assert/strict";
import { ended, opened } from "../src/settings/importJob";

const job = (more: any) => ({ running: false, source: "claude", total: 3, done: 3, now: "", chats: [], failed: [], stopped: false, ...more });
const added = (n: number) => Array.from({ length: n }, (_, i) => ({ id: "i" + i, chat: "c" + i }));

test("a computer on an older version is told to update, not shown an empty page", () => {
  assert.deepEqual(opened({ error: "not found" }), { sources: [], why: "Update fridae on this computer to import chats." });
  assert.deepEqual(opened({ ok: false, error: "Could not reach the app." }), { sources: [], why: "Could not reach the app." });
  const claude = { id: "claude", name: "Claude", there: true };
  assert.deepEqual(opened({ ok: true, sources: [claude], job: job({}) }), { sources: [claude], why: "" });
});

test("a finished import says where the chats are, whatever their age", () => {
  assert.equal(ended(job({ chats: added(1) })), "1 chat imported. Find it in the sidebar or with search.");
  assert.equal(ended(job({ chats: added(1200) })), "1,200 chats imported. Find them in the sidebar or with search.");
  assert.equal(ended(job({ chats: added(2), stopped: true })), "2 chats imported. Find them in the sidebar or with search. You stopped the rest.");
  assert.equal(ended(job({ stopped: true })), "Nothing was imported. You stopped it.");
  assert.equal(ended(job({ failed: [{ name: "a", error: "b" }] })), "Nothing was imported.");
});
