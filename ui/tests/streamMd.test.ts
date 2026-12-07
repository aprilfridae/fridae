// CRLF streaming regression: block `ends` and `settledRawLen` must share one (normalized) coordinate space.
// Run (esbuild resolves the app's extensionless imports; the banner stubs the page globals the bundle touches):
//   esbuild ui/tests/streamMd.test.ts --bundle --platform=node --format=esm --outfile=/tmp/streamMd.test.mjs \
//     --alias:preact=$PWD/ui/vendor/preact --alias:preact/hooks=$PWD/ui/vendor/preact/hooks \
//     --alias:preact/jsx-runtime=$PWD/ui/vendor/preact/jsx-runtime \
//     --banner:js='globalThis.location={search:"",hash:"",pathname:"/"};globalThis.window=globalThis;'
//   node --test /tmp/streamMd.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { incrementalTail, normalizeStreamText } from "../src/chat/streamMd.ts";

const state = () => ({ settledRawLen: 0, settledRaw: "", settledPrefixBlocks: [] as string[] });

test("raw CRLF text commits each block once, without duplicating or stalling", () => {
  const st = state();
  const first = incrementalTail(st, "a\r\nb\r\nc\r\n\r\nd");
  assert.deepEqual(first.tailBlocks, ["d"]);
  assert.deepEqual(st.settledPrefixBlocks, ["a\nb\nc"]);
  assert.equal(st.settledRawLen, normalizeStreamText("a\r\nb\r\nc\r\n\r\n").length);
  assert.equal(st.settledRaw, "a\nb\nc\n\n");

  // The next token continues from the normalized offset: "c" is not rendered a second time.
  const next = incrementalTail(st, "a\r\nb\r\nc\r\n\r\nd\r\ne");
  assert.deepEqual(next.tailBlocks, ["d\ne"]);
  assert.deepEqual(st.settledPrefixBlocks, ["a\nb\nc"]);

  // A later block settles too, still exactly once.
  const later = incrementalTail(st, "a\r\nb\r\nc\r\n\r\nd\r\n\r\ne");
  assert.deepEqual(st.settledPrefixBlocks, ["a\nb\nc", "d"]);
  assert.deepEqual(later.tailBlocks, ["e"]);
  assert.equal(st.settledRaw, "a\nb\nc\n\nd\n\n");
});

test("normalized input behaves the same as raw CRLF", () => {
  const raw = state();
  const clean = state();
  const a = incrementalTail(raw, "a\r\nb\r\nc\r\n\r\nd");
  const b = incrementalTail(clean, "a\nb\nc\n\nd");
  assert.deepEqual(a, b);
  assert.deepEqual(raw, clean);
});
