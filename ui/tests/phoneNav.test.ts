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
const names = () => nav.items.get().map((i) => i.screen?.k || "sheet").join(" ");
phone.set(true);
nav.startHistory();
beforeEach(async () => { nav.home("chats"); await settled(); });

test("each screen is one step back", async () => {
  nav.show({ k: "chat", id: "a" }); nav.show({ k: "changes" });
  assert.equal(names(), "chat changes"); assert.equal(at, 2);
  history.back(); await settled();
  assert.equal(names(), "chat");
  history.back(); await settled();
  assert.equal(names(), ""); assert.equal(at, 0);
});

test("back closes a sheet and leaves the screen under it", async () => {
  let shut = 0;
  nav.show({ k: "chat", id: "a" }); nav.sheetOpened(() => { shut++; });
  history.back(); await settled();
  assert.equal(shut, 1); assert.equal(names(), "chat"); assert.equal(at, 1);
});

test("a sheet that closes itself takes its step with it", async () => {
  const id = nav.sheetOpened(() => {});
  assert.equal(at, 1);
  nav.sheetClosed(id); await settled();
  assert.equal(at, 0);
});

test("one sheet after another, and a screen opened from a sheet, leave no stray steps", async () => {
  const one = nav.sheetOpened(() => {});
  nav.sheetClosed(one); nav.sheetOpened(() => {});
  await settled();
  assert.equal(nav.items.get().length, 1); assert.equal(at, 1);
  nav.show({ k: "chat", id: "a" }); await settled();
  assert.equal(names(), "chat"); assert.equal(at, 1);
});

test("a screen already on the way here is gone back to, not stacked again", async () => {
  nav.show({ k: "chat", id: "a" }); nav.show({ k: "changes" }); nav.show({ k: "chat", id: "b" });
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
  nav.show({ k: "project", path: "/a" }); nav.show({ k: "setup", path: "/a" });
  nav.back(); nav.back(); await settled(); await settled();
  assert.equal(names(), ""); assert.equal(at, 0);
});
