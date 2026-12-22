import { test } from "node:test";
import assert from "node:assert/strict";
import { searchSettings } from "../src/settings/search";
import { again, broke, button, ended, hint, landed, newest, opened, outcome, placeOf, plainly, seen, tabsOf, type Folder, type Row } from "../src/settings/importJob";

const job = (more: any = {}) => ({ running: false, source: "claude", total: 3, done: 3, now: "", chats: [], failed: [], stopped: false, ...more });
const added = (n: number) => Array.from({ length: n }, (_, i) => ({ id: "i" + i, chat: "c" + i }));
const row = (id: string, folder = "", more: any = {}): Row => ({ id, name: id, origin: "Claude Code", ai: "claude", updated: 1, folder, imported: null, ...more });
const at = (path: string, more: any = {}): Folder => ({ path, name: path.split("/").pop() || "", there: !!path, project: null, ...more });
const listed = (threads: Row[], folders: Folder[] = []) => ({ list: { source: "claude", threads, folders } });

test("a computer on an older version is told to update, not shown an empty page", () => {
  assert.deepEqual(opened({ error: "not found" }), { sources: [], why: "Update fridae on this computer to import chats." });
  assert.deepEqual(opened({ ok: false, error: "Could not reach the app." }), { sources: [], why: "Could not reach the app." });
  const claude = { id: "claude", name: "Claude", there: true };
  assert.deepEqual(opened({ ok: true, sources: [claude], job: job() }), { sources: [claude], why: "" });
});

test("a finished import says where the chats are, whatever their age", () => {
  assert.equal(ended(job({ chats: added(1) })), "1 chat imported. Find it in the sidebar or with search.");
  assert.equal(ended(job({ chats: added(1200) })), "1,200 chats imported. Find them in the sidebar or with search.");
  assert.equal(ended(job({ chats: added(2), stopped: true })), "2 chats imported. Find them in the sidebar or with search. You stopped the rest.");
  assert.equal(ended(job({ stopped: true })), "Nothing was imported. You stopped it.");
  assert.equal(ended(job({ failed: [{ name: "a", error: "b" }] })), "Nothing was imported.");
});

test("a run that broke off is told apart from a chat that stayed behind", () => {
  const stayed = { name: "Import", error: "There are no messages in it." }, end = { name: "Import", error: "That zip ends too early." };
  assert.equal(broke(job({ done: 3, chats: added(2), failed: [stayed] })), "", "a chat can be called Import");
  assert.equal(broke(job({ done: 2, chats: added(1), failed: [stayed, end] })), end.error);
  assert.equal(broke(job({ done: 0, failed: [end] })), end.error);
  assert.equal(broke(job({ chats: added(3) })), "");
});

test("the chats that stayed behind get a next step that fits", () => {
  assert.equal(again(56, 2), "The others are fine. Try these again.");
  assert.equal(again(57, 1), "The others are fine. Try this one again.");
  assert.equal(again(0, 3), "Check the details before trying again.", "there are no others");
});

test("Open latest opens the latest, whatever order they came over in", () => {
  const { list } = listed([row("i0", "", { updated: 5 }), row("i1", "", { updated: 9 }), row("i2", "", { updated: 7 })]);
  assert.equal(newest(job({ chats: added(3) }), list), "c1");
  assert.equal(newest(job({ chats: added(3) }), undefined), "c0", "without a list, the first");
});

test("an app's row says what is there to bring over", () => {
  assert.equal(hint(undefined, null), "Looking…");
  assert.equal(hint({ busy: true }, null), "Looking…");
  assert.equal(hint(listed([row("a"), row("b")]), null), "2 chats");
  assert.equal(hint({ ...listed([row("a")]), busy: true }, null), "1 chat", "looking again keeps what it showed");
  assert.equal(hint(listed([row("a"), row("b", "", { imported: "c1" })]), null), "1 new");
  assert.equal(hint(listed([row("b", "", { imported: "c1" })]), null), "All imported");
  assert.equal(hint(listed([]), null), "Nothing to import");
  assert.equal(hint({ error: "It is locked." }, null), "Couldn’t be read");
  assert.equal(hint(listed([row("a")]), job({ running: true, done: 48, total: 618 })), "48 of 618");
});

test("another file takes the last one's place, even one that can't be read", () => {
  const was = listed([row("a")]), next = { ok: true, source: "export", threads: [row("b")], folders: [] };
  assert.deepEqual(landed(was, next, true), { list: next });
  assert.deepEqual(landed(was, { ok: false, error: "There are no chats in that file." }, true), { error: "There are no chats in that file." });
  assert.deepEqual(landed({ error: "old" }, { ok: true, cancelled: true }, true), { list: undefined, error: "old" }, "closing the window changes nothing");
  assert.deepEqual(landed(was, { ok: true, cancelled: true }, true), { list: was.list, error: undefined });
});

test("an app that can't be read again keeps what was found before", () => {
  const was = { ...listed([row("a")]), busy: true };
  assert.deepEqual(landed(was, { ok: false, error: "It is locked." }, false), { list: was.list, error: undefined });
  assert.deepEqual(landed({}, { ok: false, error: "It is locked." }, false), { error: "It is locked." });
  assert.deepEqual(landed({}, undefined, false), { error: "Those chats could not be read." });
});

test("folders become tabs, newest first, and the ones past the first few share one", () => {
  const folders = ["/w/site", "/w/game", "", "/w/a", "/w/b", "/w/c", "/w/d", "/w/e"].map((p) => at(p));
  const rows = [row("1", "/w/site"), row("2", "/w/site"), row("3", "/w/game"), row("4"), ...["a", "b", "c", "d", "e"].map((x) => row("r" + x, "/w/" + x))];
  const tabs = tabsOf(rows, folders);
  assert.deepEqual(tabs.map((t) => [t.label, t.count]), [["All", undefined], ["site", 2], ["game", 1], ["a", 1], ["b", 1], ["c", 1], ["Other", 2], ["No folder", 1]]);
  assert.deepEqual(seen(rows, folders, tabs, tabs[6].id, "").map((r) => r.id), ["rd", "re"]);
  assert.deepEqual(seen(rows, folders, tabs, tabs[7].id, "").map((r) => r.id), ["4"]);
  assert.deepEqual(tabsOf(rows, folders.slice(0, 7)).map((t) => t.label), ["All", "site", "game", "a", "b", "c", "d", "No folder"], "one folder too many is not worth an Other");
  assert.deepEqual(seen(rows, folders, tabs, tabs[1].id, "").map((r) => r.id), ["1", "2"]);
  assert.deepEqual(tabsOf(rows.slice(0, 2), folders), [], "one folder needs no tabs");
});

test("two folders with one name are told apart", () => {
  const folders = [at("/work/site"), at("/old/site"), at("C:\\code\\game")];
  const tabs = tabsOf([row("1", "/work/site"), row("2", "/old/site"), row("3", "C:\\code\\game", {})], folders.map((f) => ({ ...f, name: f.name.split("\\").pop()! })));
  assert.deepEqual(tabs.map((t) => t.label), ["All", "work/site", "old/site", "game"]);
});

test("search looks at names and folders", () => {
  const folders = [at("/w/site"), at("/w/game")], rows = [row("Fix the door", "/w/game"), row("Pricing page", "/w/site"), row("Door colours", "/w/site")], tabs = tabsOf(rows, folders);
  assert.deepEqual(seen(rows, folders, tabs, "all", "door").map((r) => r.id), ["Fix the door", "Door colours"]);
  assert.deepEqual(seen(rows, folders, tabs, "all", " door  SITE").map((r) => r.id), ["Door colours"]);
  assert.deepEqual(seen(rows, folders, tabs, tabs[2].id, "door").map((r) => r.id), ["Fix the door"]);
});

test("the one button says exactly what it will import", () => {
  assert.equal(button(0, 58), "Import all 58");
  assert.equal(button(0, 1200), "Import all 1,200");
  assert.equal(button(0, 1), "Import 1 chat");
  assert.equal(button(3, 58), "Import 3 chats");
  assert.equal(button(1, 58), "Import 1 chat");
  assert.equal(button(0, 0), "Import");
});

test("where the chats go is said before they go there", () => {
  const folders = [at("/w/site"), at("/w/game", { project: "/w/game" }), at("/w/gone", { there: false }), at("")];
  const [site, game, gone, loose] = [row("1", "/w/site"), row("2", "/w/game"), row("3", "/w/gone"), row("4", "")];
  assert.equal(outcome([game, game], folders, "own"), "Each chat goes to its folder’s project.");
  assert.equal(outcome([site, game], folders, "own"), "Adds 1 project: site.");
  assert.equal(outcome([site, gone, loose], folders, "own"), "Adds 1 project: site. 2 chats without a folder stay outside projects.");
  assert.equal(outcome([loose], folders, "own"), "1 chat without a folder stays outside projects.");
  const many = ["a", "b", "c", "d"].map((x) => at("/w/" + x));
  assert.equal(outcome(many.slice(0, 3).map((f) => row(f.path, f.path)), many, "own"), "Adds 3 projects: a, b and c.");
  assert.equal(outcome(many.map((f) => row(f.path, f.path)), many, "own"), "Adds 4 projects.");
  assert.equal(outcome([site, loose], folders, "none"), "They stay outside projects.");
  assert.equal(outcome([site, loose], folders, "one", "resell"), "They all go to resell.");
  assert.deepEqual([outcome([game], folders, "own"), outcome([site], folders, "one", "resell"), outcome([site], folders, "none")],
    ["It goes to its folder’s project.", "It goes to resell.", "It stays outside projects."], "one chat is not a they");
});

test("what went wrong is a sentence, and the technical half waits behind Details", () => {
  assert.equal(plainly("That file isn't a chat export fridae can read: expected value at line 1 column 1"), "That file isn't a chat export fridae can read.");
  assert.equal(plainly("There are no conversations in that zip. Choose the export you got from ChatGPT or Claude."), "There are no conversations in that zip. Choose the export you got from ChatGPT or Claude.");
  assert.equal(plainly("Couldn't open C:\\x.db: it is locked: busy"), "Couldn't open C:\\x.db.", "a drive letter is not where the sentence ends");
});

test("chats go to a project only when their folder or a person says so", () => {
  assert.equal(placeOf("own", true, true), "own");
  assert.equal(placeOf("own", false, true), "none", "an export file has no folders, and never picks a project by itself");
  assert.equal(placeOf("one", false, true), "one");
  assert.equal(placeOf("one", true, false), "none", "the project it was for is gone");
  assert.equal(placeOf("none", true, true), "none");
});

test("settings search offers the export file only where there is a window to choose one", () => {
  const found = (web: boolean) => searchSettings("export file", web).some((r) => r.target === "set-import-export");
  assert.deepEqual([found(false), found(true)], [true, false]);
});
