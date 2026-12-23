import { beforeEach, test } from "node:test";
import assert from "node:assert/strict";

/* A browser's history: going back answers a moment later, as a real one does. */
const past: any[] = [null];
let at = 0, heard: ((e: any) => void) | null = null;
(globalThis as any).addEventListener = (name: string, f: any) => { if (name === "popstate") heard = f; };
(globalThis as any).history = {
  get state() { return past[at]; },
  pushState(s: any) { past.splice(at + 1); past.push(s); at++; },
  go(n: number) { setTimeout(() => { at = Math.max(0, at + n); heard?.({ state: past[at] }); }, 5); },
  back() { this.go(-1); },
};
const nav = await import("../src/phone/nav.ts"), { phone } = await import("../src/phone/mode.ts");
const settled = () => new Promise((ok) => setTimeout(ok, 40));
const names = () => nav.items.get().map((i) => i.screen?.k || "over").join(" ");
phone.set(true);
nav.startHistory();
beforeEach(async () => { nav.home("chats"); await settled(); });

test("each screen is one step back", async () => {
  nav.show({ k: "chat", id: "a" }); nav.show({ k: "settings", page: "ais" });
  assert.equal(names(), "chat settings"); assert.equal(at, 2);
  history.back(); await settled();
  assert.equal(names(), "chat");
  history.back(); await settled();
  assert.equal(names(), ""); assert.equal(at, 0);
});

test("back folds a drawer or a tray and leaves the screen under it", async () => {
  let shut = 0;
  nav.show({ k: "chat", id: "a" }); nav.sheetOpened(() => { shut++; });
  history.back(); await settled();
  assert.equal(shut, 1); assert.equal(names(), "chat"); assert.equal(at, 1);
});

test("a tray that closes itself takes its step with it", async () => {
  const id = nav.sheetOpened(() => {});
  assert.equal(at, 1);
  nav.sheetClosed(id); await settled();
  assert.equal(at, 0);
});

test("one drawer after another, and a chat opened from a tray, leave no stray steps", async () => {
  const one = nav.sheetOpened(() => {});
  nav.sheetClosed(one); nav.sheetOpened(() => {});
  await settled();
  assert.equal(nav.items.get().length, 1); assert.equal(at, 1);
  nav.show({ k: "chat", id: "a" }); await settled();
  assert.equal(names(), "chat"); assert.equal(at, 1);
});

test("a chat already on the way here is gone back to, not stacked again", async () => {
  nav.show({ k: "chat", id: "a" }); nav.show({ k: "settings", page: "ais" }); nav.show({ k: "chat", id: "b" });
  await settled();
  assert.equal(names(), "chat"); assert.equal((nav.topOf() as any).id, "b"); assert.equal(at, 1);
});

test("a plugin's page is a step into Marketplace; another settings page takes the place of the first", async () => {
  nav.show({ k: "settings", page: "plugins" }); nav.show({ k: "settings", page: "shorts" });
  assert.equal(nav.items.get().length, 2);
  nav.home(); await settled();
  nav.show({ k: "settings", page: "general" }); nav.show({ k: "settings", page: "ais" });
  assert.equal(nav.items.get().length, 1);
});

test("two quick backs go two steps", async () => {
  nav.show({ k: "chat", id: "a" }); nav.show({ k: "settings", page: "ais" });
  nav.back(); nav.back(); await settled(); await settled();
  assert.equal(names(), ""); assert.equal(at, 0);
});

test("deleting a chat leads back to the list only from its own screen", async () => {
  nav.show({ k: "chat", id: "a" });
  nav.leaveChat("b"); assert.equal(nav.leaving.chat, "");
  nav.leaveChat("a"); assert.equal(nav.leaving.chat, "a");
  nav.show({ k: "settings", page: "ais" });
  nav.leaveChat("a"); assert.equal(nav.leaving.chat, "");
});

test("a place of the dock is no step: back leaves from any of them", async () => {
  nav.goTab("map"); nav.goTab("stats"); await settled();
  assert.equal(nav.tab.get(), "stats"); assert.equal(at, 0);
  nav.show({ k: "chat", id: "a" }); history.back(); await settled();
  assert.equal(nav.tab.get(), "stats"); assert.equal(at, 0);
});

test("only the dock's own places are kept over a reload", () => {
  assert.ok(nav.keptTab("map")); assert.ok(!nav.keptTab("projects")); assert.ok(!nav.keptTab(undefined));
});
