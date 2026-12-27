import { test } from "node:test";
import assert from "node:assert/strict";

/* a page with a hand on it: what is listened for, and what has the keyboard */
const g = globalThis as any, on: Record<string, (e: any) => void> = {}, kept: Record<string, string> = {};
g.addEventListener = (name: string, fn: any) => { on[name] = fn; };
g.sessionStorage = { getItem: (k: string) => kept[k] ?? null, setItem: (k: string, v: string) => { kept[k] = v; }, removeItem: (k: string) => { delete kept[k]; } };
let holds = false, reloads = 0;
const { freshPage, inHand, keepPlace, ownVersion, takePlace, watchHands } = await import("../src/app/fresh");
const { app } = await import("../src/app/state");
g.fridae = { chat: { holds: () => holds, keepDrafts() {}, place: () => ({ back: 0, dy: -40 }) } };
g.location.reload = () => { reloads++; };
document.getSelection = () => null;
Object.assign(document, { activeElement: null });
watchHands();

test("a page knows its own version, and one built without says nothing", () => {
  assert.equal(ownVersion("app.js?v=e82959195e8a"), "e82959195e8a");
  for (const src of ["app.js", "", null, "app.js?v="]) assert.equal(ownVersion(src), "");
});

test("the page is not taken away under a press, a word or a recording", () => {
  assert.equal(inHand(performance.now() + 5000), "");
  on.pointerdown({}); assert.ok(inHand(performance.now() + 60_000), "a button held down");
  on.pointermove({ buttons: 1 }); assert.ok(inHand(performance.now() + 60_000));
  on.pointermove({ buttons: 0 }); assert.equal(inHand(performance.now() + 5000), "", "let go of outside the window");
  on.keydown({}); assert.ok(inHand(), "typing"); assert.equal(inHand(performance.now() + 5000), "");
  holds = true; assert.ok(inHand(performance.now() + 900_000), "a recording, however long"); holds = false;
  const field = (id: string, value: string, type = "text") => { (document as any).activeElement = { id, value, type, matches: () => true }; };
  field("np-name", "My proj"); assert.ok(inHand(performance.now() + 60_000)); assert.equal(inHand(performance.now() + 400_000), "", "but not for ever");
  field("np-name", ""); assert.equal(inHand(performance.now() + 5000), "");
  field("box", "a draft"); assert.equal(inHand(performance.now() + 5000), "", "the message box keeps its own words");
  (document as any).activeElement = null;
});

test("where the user was is kept once, and only by a page that was really there", () => {
  Object.assign(app, { booted: false, current: "c1", curProj: "/p", view: "chat" });
  keepPlace(); assert.equal(takePlace(), null);
  app.booted = true; keepPlace(); app.booted = false; app.current = null; keepPlace();
  assert.deepEqual(takePlace(), { proj: "/p", view: "chat", chat: "c1", draft: false, at: { back: 0, dy: -40 }, settings: "", usage: false });
  assert.equal(takePlace(), null);
  kept.fridae_place_now = "{broken"; assert.equal(takePlace(), null);
});

test("a new version is loaded once, after the hand is gone", async () => {
  let said = 0; const real = performance.now, skip = (ms: number) => { const now = real.call(performance) + ms; performance.now = () => now; };
  const wait = (ms: number) => new Promise((ok) => setTimeout(ok, ms));
  try {
    skip(10_000); on.pointerdown({}); freshPage("aaaa", () => { said++; });
    await wait(700); assert.equal(reloads, 0); assert.equal(said, 0);
    on.pointerup({}); skip(20_000);
    await wait(900); assert.equal(reloads, 1); assert.equal(said, 1);
    freshPage("aaaa", () => { said++; }); await wait(400); assert.equal(reloads, 1, "a version that did not come is not asked for again and again");
    freshPage("bbbb", () => { said++; }); await wait(400); assert.equal(reloads, 2);
  } finally { performance.now = real; }
});
