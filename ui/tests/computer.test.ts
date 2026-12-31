/* The live view of a Bot's computer: what the server's answer means, and what goes to its mouse and keyboard. */
import { test } from "node:test";
import assert from "node:assert/strict";
import { keyMove, pack, placeOf, readLook, type Move } from "../src/computer/state";
import { signInAsk } from "../src/computer/ask";

const key = (key: string, more = {}) => keyMove({ key, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...more });

test("a chat without a computer, and a server from before there were any, show none", () => {
  for (const r of [null, undefined, {}, { ok: true, has: false }, { error: "not found" }]) assert.equal(readLook("c1", r).has, false);
  const l = readLook("c1", { ok: true, has: true, computer: "abc", on: true, by: "you", bot: "Vera", width: 1280, height: 800 });
  assert.deepEqual([l.has, l.id, l.on, l.by, l.bot], [true, "abc", true, "you", "Vera"]);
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

test("only an open sign-in card is one to answer from the view", () => {
  const card = (more: object) => ({ id: "c1", asks: { x: { k: "appcard", card: "x", title: "Sign in to a.test", text: "To see it.", private: { site: "a.test", fields: [], url: "" }, said: "", shut: false, ...more } } });
  assert.deepEqual(signInAsk(card({})), { chat: "c1", card: "x", title: "Sign in to a.test", text: "To see it." });
  for (const no of [card({ said: "allowed" }), card({ shut: true }), card({ private: null }), card({ private: { fields: [], url: "" } }), { id: "c1" }, null]) assert.equal(signInAsk(no), null);
});
