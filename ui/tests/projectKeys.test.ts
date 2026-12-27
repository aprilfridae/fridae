import { test } from "node:test";
import assert from "node:assert/strict";
import { otherProject, visit } from "../src/app/lastProject.ts";
import { SHORTCUTS, label, match } from "../src/palette/keys.ts";

const all = () => true;
const key = (k: string, code: string, more = {}) => ({ key: k, code, ctrlKey: true, metaKey: false, altKey: false, shiftKey: false, isComposing: false, ...more }) as KeyboardEvent;

test("the key goes back and forth between the last two projects", () => {
  let two = [null, "a", "a", "b", null, "b"].reduce((t, p) => visit(t, p as any), { cur: null, prev: null } as any);
  assert.deepEqual(two, { cur: "b", prev: "a" });
  assert.equal(otherProject(two, "b", all), "a");
  two = visit(two, "a");
  assert.equal(otherProject(two, "a", all), "b");
});

test("from a page of no project it goes back into the one just left, and never to one that is gone", () => {
  const two = { cur: "b", prev: "a" };
  assert.equal(otherProject(two, null, all), "b");
  assert.equal(otherProject(two, "b", (k) => k !== "a"), null);
  assert.equal(otherProject({ cur: "b", prev: null }, "b", all), null);
  assert.equal(otherProject({ cur: "b", prev: "" }, "b", all), "");
});

test("Ctrl+Tab is the project key, and Tab alone or with Alt or Cmd is not", () => {
  assert.deepEqual(match(key("Tab", "Tab")), { cmd: "lastProject" });
  assert.equal(match(key("Tab", "Tab", { ctrlKey: false })), null);
  assert.equal(match(key("Tab", "Tab", { altKey: true })), null);
  assert.equal(match(key("Tab", "Tab", { ctrlKey: false, metaKey: true })), null);
});

test("no two shortcuts share their keys", () => {
  assert.equal(new Set(SHORTCUTS.map((s) => s.keys)).size, SHORTCUTS.length);
  assert.equal(label("esc esc").toLowerCase(), "esc esc");
});

test("nothing on the keyboard leads to timed jobs or scripts: those are told to the project's Bot", () => {
  assert.equal(match(key("j", "KeyJ")), null);
  assert.ok(!SHORTCUTS.some((s) => /routine|cron|schedul|script/i.test(s.cmd + s.what)));
});
