import assert from "node:assert/strict";
import test from "node:test";
import { store } from "../src/store";
import { unique, type Manager } from "../src/manager/model";

const one = (key: string, more: Partial<Manager> = {}): Manager => ({
  key, project: key.split("~").pop() || key, id: "", role: "", name: "upkeep Bot", on: true, chat: "c-" + key, by: "fridae", at_once: 3,
  jobs: [], ready: true, there: true, share: "upkeep", ...more,
});

test("a project on two computers has one Bot, the one here: the other is a twin and not shown", () => {
  store.set({ ...store.get(), machines: [{ id: "mac", name: "Mac", online: true }] as any });
  const out = unique({ "mac~/Users/a/upkeep": one("mac~/Users/a/upkeep"), "/home/a/upkeep": one("/home/a/upkeep") });
  assert.equal(out["/home/a/upkeep"].twin, false);
  assert.equal(out["mac~/Users/a/upkeep"].twin, true);
});

test("two projects of the same name on one computer are both shown", () => {
  const out = unique({ "/home/a/upkeep": one("/home/a/upkeep"), "/home/b/upkeep": one("/home/b/upkeep") });
  assert.equal(out["/home/a/upkeep"].twin, false);
  assert.equal(out["/home/b/upkeep"].twin, false);
});

test("projects with different names on two computers are both shown", () => {
  const out = unique({ "mac~/Users/a/voice": one("mac~/Users/a/voice", { share: "voice" }), "/home/a/upkeep": one("/home/a/upkeep") });
  assert.equal(out["mac~/Users/a/voice"].twin, false);
  assert.equal(out["/home/a/upkeep"].twin, false);
});
