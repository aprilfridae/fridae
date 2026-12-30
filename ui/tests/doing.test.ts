import { test } from "node:test";
import assert from "node:assert/strict";
import { commandOf, doingOf, stepWords, sumOf } from "../src/chat/doing.ts";
import { startLabel, startWords } from "../src/chat/chatStore.ts";
import { managers } from "../src/manager/model.ts";

const step = (t: string, d = "", more = {}) => ({ t, d, call: t + d, out: "", ...more });
const chat = (list: any[], more = {}) => ({ busy: true, now: "x", turn: { k: "turn", parts: [{ k: "steps", live: true, list }] }, ...more });

test("a step is said in the AI's own words, else by its kind and what it is about", () => {
  assert.equal(stepWords(step("Running a command", "cd x && cargo test", { say: "Run the server's tests" })), "Run the server's tests");
  assert.equal(stepWords(step("Reading a file", "/home/me/app/Rows.tsx")), "Reading Rows.tsx");
  assert.equal(stepWords(step("Editing a file", "C:\\app\\chat.css")), "Editing chat.css");
  assert.equal(stepWords(step("Searching files", "NowLine")), "Searching the files for “NowLine”");
  assert.equal(stepWords(step("Reading a web page", "https://www.example.com/a/b?c")), "Reading example.com");
  assert.equal(stepWords(step("Checking setup")), "Checking setup");
});

test("a bare command is named by its program, not by where it runs", () => {
  assert.equal(commandOf("cd /a/b && FOO=1 cargo test --all 2>&1 | tail -3"), "cargo test");
  assert.equal(commandOf("/usr/bin/python3 /tmp/x.py"), "python3");
  assert.equal(commandOf("git status"), "git status");
  assert.equal(commandOf("ls -la"), "ls");
  assert.equal(commandOf("cd /only"), "cd");
});

test("it says what still runs, and then that the result is being looked at", () => {
  const a = step("Reading a file", "a.ts", { over: true }), b = step("Reading a file", "b.ts"), c = step("Reading a file", "c.ts");
  assert.equal(doingOf(chat([a, b, c])).now, "Reading c.ts, and 1 more");
  const silent = step("Running a command", "mkdir x"), told = { ...b, over: true };
  assert.equal(doingOf(chat([silent, told])).now, "Going over the result", "an older app does not say that the first is over");
  assert.equal(doingOf(chat([silent, told], { saysEnd: true })).now, "Running mkdir x");
  assert.equal(doingOf({ busy: true, now: "Running a command", turn: { parts: [{ k: "prose", text: "Done." }] } }).now, "Thinking", "a label from before the last words");
  const done = doingOf(chat([a, { ...b, over: true, out: "one\n150 passed\n" }]));
  assert.deepEqual([done.now, done.last], ["Going over the result", "150 passed"]);
  assert.equal(doingOf(chat([{ ...b, over: true, bad: true }])).now, "Looking into an error");
  assert.equal(doingOf(chat([step("a"), step("b"), step("c")])).now, "c", "an AI that never says a step is over");
  assert.equal(doingOf({ busy: true, now: "Starting Claude", startLabel: "Starting Claude", turn: null }).now, "Starting Claude");
  assert.equal(doingOf(chat([b], { asking: true })).now, "Waiting for your answer");
  assert.equal(doingOf({ busy: true, now: "Working", turn: { parts: [] } }).now, "Thinking");
});

test("the turn so far is a few words: each file once, and no edit that failed", () => {
  const rows: any = [{ k: "turn", parts: [{ k: "steps", list: [
    step("Reading a file", "a"), step("Reading a file", "a"), step("Reading a file", "b"),
    step("Editing a file", "a"), step("Writing a file", "c", { bad: true }), step("Running a command", "ls"), step("Searching files", "x"),
  ] }] }];
  assert.equal(sumOf(rows), "changed 1 file · read 2 · ran 1 command · 1 search");
  assert.equal(sumOf([]), "");
});

test("a Bot never says which AI starts for it", () => {
  const bot = { key: "/p/a", id: "", role: "", name: "", project: "/p/a", on: true, chat: "c-bot", by: "s1", at_once: 3, jobs: [], ready: true, there: false, bot: { name: "A Bot", state: "ready" as const } };
  managers.set({ "/p/a": bot });
  assert.deepEqual(["start", "mcp", "resume", "retrying"].map((x) => startWords({ id: "c-bot" }, x)), ["Thinking", "Thinking", "Thinking", "Trying again"]);
  managers.set({});
  assert.equal(startLabel("start", "Claude"), "Starting Claude", "any other chat says it as before");
});
