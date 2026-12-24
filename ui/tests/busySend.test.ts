import { test } from "node:test";
import assert from "node:assert/strict";
import { busyKey, sendFlags } from "../src/chat/busySend.ts";

const key = (more: Partial<KeyboardEvent> = {}) => ({ key: "Enter", ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...more }) as KeyboardEvent;

test("Alt+Enter interrupts, and Ctrl+Enter still does the opposite of the default", () => {
  assert.equal(busyKey(key({ altKey: true }), "queue", false), "interrupt");
  assert.equal(busyKey(key({ altKey: true }), "steer", false), "interrupt");
  assert.equal(busyKey(key({ ctrlKey: true }), "queue", false), "steer");
  assert.equal(busyKey(key({ ctrlKey: true }), "steer", false), "queue");
  assert.equal(busyKey(key({ metaKey: true }), "queue", true), "steer");
});

test("nothing else can stop a turn by accident", () => {
  assert.equal(busyKey(key(), "steer", false), null, "plain Enter follows the setting");
  assert.equal(busyKey(key({ altKey: true, ctrlKey: true }), "queue", false), null, "AltGr on many keyboards");
  assert.equal(busyKey(key({ altKey: true, shiftKey: true }), "queue", false), null);
  assert.equal(busyKey(key({ altKey: true, key: "a" }), "queue", false), null);
  assert.equal(busyKey(key({ ctrlKey: true, shiftKey: true }), "queue", false), null, "that one steers the oldest queued message");
});

test("an interrupt also says steer, so another computer on an older version still gives it over at once", () => {
  assert.deepEqual(sendFlags("interrupt"), { steer: true, interrupt: true });
  assert.deepEqual(sendFlags("steer"), { steer: true });
  assert.deepEqual(sendFlags("queue"), { steer: false });
  assert.deepEqual(sendFlags(undefined), {}, "a free chat is told nothing");
});
