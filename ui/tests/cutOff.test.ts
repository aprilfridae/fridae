import { test } from "node:test";
import assert from "node:assert/strict";
import { canGoOn, GO_ON } from "../src/chat/cutOff.ts";

const cut = { id: 1, v: 0, k: "err", text: "Fridae was closed before this turn was finished.", cut: true };
const chat = (more: object = {}, parts: any[] = [{ id: 0, v: 0, k: "prose", text: "Building" }, cut]) => {
  const row: any = { parts }, p: any = { id: "c1", busy: false, lastTurn: row, ...more };
  row.p = p;
  return { p, row };
};

test("a chat whose last turn was cut off can go on from it", () => {
  const { p, row } = chat();
  assert.equal(canGoOn(p, row, cut, false), true);
  assert.match(GO_ON, /Continue where you left off/);
});

test("not while it works, after another turn, in a helper, or for a plain Stop", () => {
  const { p, row } = chat({ busy: true });
  assert.equal(canGoOn(p, row, cut, false), false);
  const later = chat({ lastTurn: { parts: [] } });
  assert.equal(canGoOn(later.p, later.row, cut, false), false);
  const helper = chat();
  assert.equal(canGoOn(helper.p, helper.row, cut, true), false);
  const stop: any = { id: 2, v: 0, k: "err", text: "Stopped." }, stopped = chat({}, [stop]);
  assert.equal(canGoOn(stopped.p, stopped.row, stop, false), false);
});
