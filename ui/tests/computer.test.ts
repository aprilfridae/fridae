/* The live view of a Bot's computer: what the server's answer means, and what goes to its mouse and keyboard. */
import { test } from "node:test";
import assert from "node:assert/strict";
import { keyMove, pack, placeOf, readLook, type Move } from "../src/computer/state";
import { BASE, CHAT, MAX, MIN, fit, kept } from "../src/computer/width";

const key = (key: string, more = {}) => keyMove({ key, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...more });

test("a chat without a computer, and a server from before there were any, show none", () => {
  for (const r of [null, undefined, {}, { ok: true, has: false }, { error: "not found" }]) assert.equal(readLook("c1", r).has, false);
  const l = readLook("c1", { ok: true, has: true, computer: "abc", on: true, by: "you", width: 1280, height: 800 });
  assert.deepEqual([l.has, l.id, l.on, l.by, l.h], [true, "abc", true, "you", 800]);
  assert.equal(readLook("c1", { has: true, by: "constructor" }).by, "");
});

test("a place in the picture is that place on the screen, at any size and never off it", () => {
  const box = { left: 100, top: 50, width: 640, height: 400 };
  assert.deepEqual(placeOf(box, 100, 50, 1280, 800), { x: 0, y: 0 });
  assert.deepEqual(placeOf(box, 420, 250, 1280, 800), { x: 640, y: 400 });
  assert.deepEqual(placeOf(box, 5000, -9, 1280, 800), { x: 1279, y: 0 });
});

test("letters go as they are, keys by name, and Cmd is Ctrl there", () => {
  assert.deepEqual(key("a"), { t: "text", s: "a" });
  assert.deepEqual(key("É", { shiftKey: true }), { t: "text", s: "É" });
  assert.deepEqual(key("Enter"), { t: "key", k: "Enter" });
  assert.deepEqual(key("Tab", { shiftKey: true }), { t: "key", k: "shift+Tab" });
  assert.deepEqual(key("A", { metaKey: true, shiftKey: true }), { t: "key", k: "ctrl+shift+a" });
  for (const k of ["Shift", "Meta", "Dead", "Process", "F13", "MediaPlayPause"]) assert.equal(key(k), null, k);
  assert.equal(key("v", { ctrlKey: true }), null, "a paste brings its own words");
});

test("what waits is packed, and nothing that was pressed is lost or turned round", () => {
  const all: Move[] = [{ t: "move", x: 1, y: 1 }, { t: "move", x: 2, y: 2 }, { t: "down", x: 2, y: 2, b: 1 }, { t: "move", x: 3, y: 3 }, { t: "up", x: 4, y: 4, b: 1 }, { t: "text", s: "a" }, { t: "text", s: "b" }, { t: "key", k: "Enter" }, { t: "text", s: "c" }, { t: "wheel", x: 1, y: 1, dx: 0, dy: 1 }, { t: "wheel", x: 1, y: 1, dx: 0, dy: 2 }];
  assert.deepEqual(pack(all), [{ t: "down", x: 2, y: 2, b: 1 }, { t: "up", x: 4, y: 4, b: 1 }, { t: "text", s: "ab" }, { t: "key", k: "Enter" }, { t: "text", s: "c" }, { t: "wheel", x: 1, y: 1, dx: 0, dy: 3 }]);
});

test("the panel's width keeps to its limits, leaves the chat its room, and nonsense that was kept is the ordinary one", () => {
  assert.deepEqual([fit(100), fit(500.4), fit(5000)], [MIN, 500, MAX]);
  assert.equal(fit(700, 1000), 1000 - CHAT);
  assert.equal(fit(700, 500), MIN, "never too narrow to use, also in a small window");
  for (const v of [null, "", "wide", "-4", "0"]) assert.equal(kept(v), BASE, String(v));
  assert.deepEqual([kept("512"), kept("9999"), kept("12")], [512, MAX, MIN]);
});
