import assert from "node:assert/strict";
import test from "node:test";
import { byBrowser } from "../src/chat/atEnd";

const move = { following: true, readerUp: false, sliding: false, resized: false, gap: 0 };

test("a chat that got shorter and longer again on its way to the end still goes there", () => {
  assert.equal(byBrowser({ ...move, sliding: true, resized: true, gap: 21 }), true);
  assert.equal(byBrowser({ ...move, sliding: true, gap: 152 }), true);
});

test("the reader can stop a chat on its way to the end", () => {
  assert.equal(byBrowser({ ...move, sliding: true, readerUp: true, gap: 152 }), false);
  assert.equal(byBrowser({ ...move, sliding: true, following: false, gap: 152 }), false);
});

test("a chat at its end that got shorter and longer again stays there", () => {
  assert.equal(byBrowser({ ...move, resized: true, gap: 3 }), true);
  assert.equal(byBrowser({ ...move, resized: true, gap: 21 }), true);
});

test("a chat at its end is let go when it is moved away from there", () => {
  assert.equal(byBrowser({ ...move, gap: 3 }), false);
  assert.equal(byBrowser({ ...move, readerUp: true, resized: true, gap: 21 }), false);
});
