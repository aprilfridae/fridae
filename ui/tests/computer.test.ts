/* The live view of a Bot's computer: what the server's answer means, and what goes to its mouse and keyboard. */
import { test } from "node:test";
import assert from "node:assert/strict";
import { film, keyMove, pack, placeOf, readFrame, readLook, type Frame, type Move } from "../src/computer/state";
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

const pack4 = (said: unknown, pic: number[]) => { const j = new TextEncoder().encode(JSON.stringify(said)), b = new Uint8Array(4 + j.length + pic.length); new DataView(b.buffer).setUint32(0, j.length); b.set(j, 4); b.set(pic, 4 + j.length); return b.buffer; };
test("a picture comes as it is behind what is said of it, or without one", async () => {
  const r = readFrame(pack4({ n: 5, name: "Zoë" }, [255, 216, 1]));
  assert.deepEqual([r.said, [...new Uint8Array(await r.pic!.arrayBuffer())]], [{ n: 5, name: "Zoë" }, [255, 216, 1]]);
  assert.equal(readFrame(pack4({ ok: true }, [])).pic, null);
});

/* a server whose every answer the test gives by hand */
function rig(two = true) {
  const calls: { after: number; more: boolean; give: (n: number, more?: Partial<Frame>) => void; fail: () => void }[] = [], shown: string[] = [], state = { seen: true, off: 0, hold: null as null | (() => void) };
  const on = readLook("c", { has: true, on: true });
  const end = film("c", {
    seen: () => state.seen, off: () => { state.off++; }, wait: () => new Promise((f) => setTimeout(f, 1)),
    show: async (pic) => { shown.push(await pic.text()); if (state.hold) await new Promise<void>((f) => { state.hold = f; }); },
    get: (_c, after, more) => new Promise((f) => calls.push({ after, more: !!more, give: (n, m = {}) => f({ n, pic: new Blob([String(n)]), look: on, two, slow: 1, ...m }), fail: () => f(null) })),
  });
  return { calls, shown, state, end, on };
}
const soon = () => new Promise((f) => setTimeout(f, 15));

test("two calls take turns, and no picture comes after a newer one", async () => {
  const r = rig(); await soon();
  assert.deepEqual(r.calls.map((c) => c.more), [false, true]);
  r.calls[1].give(20); await soon(); r.calls[0].give(10); await soon();
  assert.deepEqual(r.calls.slice(2).map((c) => c.more), [true, true]);
  assert.equal(r.calls[2].after, 20);
  r.calls[2].give(30); await soon();
  assert.equal(r.shown.at(-1), "30"); assert.equal(r.shown.indexOf("10") > r.shown.indexOf("20"), false);
  r.end();
});
test("while one is being shown the newest waits and those before it are skipped", async () => {
  const r = rig(); r.state.hold = () => {}; await soon();
  r.calls[0].give(1); await soon(); r.calls[1].give(2); await soon(); r.calls[2].give(3); await soon();
  assert.deepEqual(r.shown, ["1"]);
  const go = r.state.hold!; r.state.hold = null; go(); await soon();
  assert.deepEqual(r.shown, ["1", "3"]);
  r.end();
});
test("an older server and a slow line have one call at a time, and a line that got quick again has two", async () => {
  for (const m of [{ two: false }, { slow: 500 }]) {
    const r = rig(); await soon(); r.calls[1].give(1, m); await soon(); r.calls[0].give(2, m); await soon();
    assert.equal(r.calls.length, 3); assert.equal(r.calls[2].more, false);
    r.calls[2].give(3); await soon(); assert.equal(r.calls.length, 5);
    r.end();
  }
});
test("nothing is asked for while nobody looks, one that failed is asked for again, and off is told", async () => {
  const r = rig(); r.state.seen = false; await soon(); const n = r.calls.length; r.calls.forEach((c) => c.fail()); await soon();
  assert.equal(r.calls.length, n); r.state.seen = true; await soon();
  assert.equal(r.calls[n].more, false); assert.equal(r.calls[n].after, 0);
  r.calls[n].give(0, { pic: null, look: { ...r.on, on: false } }); await soon();
  assert.equal(r.state.off, 1); r.end(); const all = r.calls.length; r.calls.forEach((c) => c.fail()); await soon();
  assert.equal(r.calls.length, all, "the view is shut");
});
