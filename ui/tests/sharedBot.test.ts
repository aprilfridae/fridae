import assert from "node:assert/strict";
import test from "node:test";
import { store } from "../src/store";
import { botOf, managers, onManagerEvent, twinsOf, unique, type Manager } from "../src/manager/model";

const one = (key: string, chat: string, more: Partial<Manager> = {}): Manager => ({
  key, project: key, id: "", role: "", name: "upkeep Bot", on: true, chat, by: "fridae", at_once: 3,
  jobs: [], asks: [], status: "", moves: true, ready: true, there: false, share: "upkeep", used: false, made: false, twin: "", ...more,
});
const all = (...ms: Manager[]) => unique(Object.fromEntries(ms.map((m) => [m.key, m])));
const here = "/a/upkeep", mac = "mac~/b/upkeep";
store.set({ ...store.get(), machines: [{ id: "mac", name: "Mac", online: true }] as any });

test("a project on two computers has the Bot that was used, whichever computer the page is on", () => {
  const served = all(one(here, "c100-1", { used: true, made: true }), one(mac, "mac~c50-2"));
  assert.deepEqual([served[here].twin, served[mac].twin], ["", here]);
  assert.equal(botOf(served, mac)!.key, here);
  assert.deepEqual(twinsOf(served, here).map((m) => m.key), [mac], "nobody wrote to it: it goes with the project's Bot");
  // the same two, as the Mac sees them
  const onMac = all(one(here, "c50-2"), one(mac, "mac~c100-1", { used: true, made: true }));
  assert.deepEqual([onMac[here].twin, onMac[mac].twin], [mac, ""]);
});

test("of two that were used, Grok Bot's is it, then the older one; nothing the user wrote is taken for unused", () => {
  const a = all(one(here, "c100-1", { used: true }), one(mac, "mac~c200-1", { used: true, made: true }));
  assert.equal(a[here].twin, mac);
  assert.deepEqual(twinsOf(a, mac), []);
  assert.equal(all(one(here, "c100-1"), one(mac, "mac~c50-1"))[here].twin, mac);
});

test("a computer that sleeps does not hide the Bot that is here, and gives way when it is back", () => {
  const mine = one(here, "c100-1"), theirs = one(mac, "mac~c50-1", { used: true, made: true });
  const set = (online: boolean) => store.set({ ...store.get(), machines: [{ id: "mac", name: "Mac", online }] as any });
  set(false); assert.deepEqual([all(mine, theirs)[here].twin, all(mine, theirs)[mac].twin], ["", here]);
  set(true); assert.equal(all(mine, theirs)[here].twin, mac);
});

test("a server whose app is older still has its project's Bot, and the empty one here stays out of sight", () => {
  store.set({ ...store.get(), machines: [{ id: "mac", name: "Mac", online: true }] as any, projects: [{ path: "/a/FRIDAE DEBUG", name: "fridae" }, { path: "mac~/b/Fridae", name: "Fridae" }] as any });
  managers.set({});
  const bot = { name: "fridae Bot", state: "ready" };
  onManagerEvent({ project: "/a/FRIDAE DEBUG", manager: { on: true, ready: true, there: false, chat: "c300-2", by: "fridae", jobs: [], bot, share: "fridae", used: false, made: false } });
  onManagerEvent({ project: "mac~/b/Fridae", manager: { on: true, ready: true, there: true, chat: "c100-1", by: "s1", jobs: [{ id: "j1", title: "x", state: "done" }], bot } });
  const all = managers.get();
  assert.equal(all["/a/FRIDAE DEBUG"].twin, "mac~/b/Fridae");
  assert.equal(all["mac~/b/Fridae"].twin, "");
  managers.set({});
});

test("two projects of one name on one computer, other names, more Bots and older apps keep theirs", () => {
  const two = all(one(here, "c1-1"), one("/c/upkeep", "c2-1"));
  assert.deepEqual(Object.values(two).map((m) => m.twin), ["", ""]);
  const more = all(one(here, "c1-1", { used: true }), one(mac + "\x1fb1", "mac~c2-1", { id: "b1" }), one("mac~/b/voice", "mac~c3-1", { share: "voice" }), one("mac~/b/old", "mac~c4-1", { share: "" }));
  assert.ok(Object.values(more).every((m) => !m.twin));
});
