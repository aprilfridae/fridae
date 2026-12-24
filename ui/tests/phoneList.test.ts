import { test } from "node:test";
import assert from "node:assert/strict";
import { app } from "../src/app/state.ts";
import { tlOf } from "../src/chat/chatStore.ts";
import { fullName, saidOf } from "../src/phone/said.ts";
import { workFirst } from "../src/sidebar/List.tsx";
import { phone } from "../src/phone/mode.ts";
import { searchSettings } from "../src/settings/search.ts";

const chat = (id: string, rows: any[], now = "") => { const p: any = { id, now }; app.agents.set(id, p); tlOf(p).rows.push(...rows); return p; };
const card = (id: string, more: object) => ({ id, asking: false, live: false, unread: false, ...more }) as any;
const said = (text: string) => ({ k: "turn", parts: [{ k: "steps" }, { k: "prose", text }] });

test("on a phone what works comes before what doesn't, and the first heading stays the first", () => {
  const rows = [
    { t: "sec", id: "pinned", first: true }, { t: "box", id: "pinned" }, { t: "sec", id: "active", first: false }, { t: "box", id: "active" },
    { t: "sec", id: "working", first: false }, { t: "box", id: "working" }, { t: "sec", id: "settled", first: false },
  ] as any[];
  assert.deepEqual(workFirst(rows).map((r: any) => r.id), ["pinned", "pinned", "working", "working", "active", "active", "settled"]);
  const two = workFirst(rows.slice(2)) as any[];
  assert.deepEqual(two.filter((r) => r.t === "sec").map((r) => [r.id, r.first]), [["working", true], ["active", false], ["settled", false]]);
  const none = rows.slice(0, 4);
  assert.equal(workFirst(none), none, "with nothing at work the list is left as it is");
});

test("a card says what its chat asks, does or answered, and nothing when there is nothing new", () => {
  chat("q", [{ k: "turn", parts: [{ k: "question", question: "Which colour?" }] }]);
  chat("w", [], "Reading a file");
  chat("u", [{ k: "you", text: "Go" }, said("## Done\n\nThe **menu** opens. See `a.ts` and [the notes](x).\n\n```ts\ncode\n```")]);
  assert.equal(saidOf(card("q", { asking: true })), "Which colour?");
  assert.equal(saidOf(card("w", { live: true })), "Reading a file");
  assert.equal(saidOf(card("u", { unread: true })), "Done The menu opens. See a.ts and the notes.");
  assert.equal(saidOf(card("u", {})), "");
  assert.equal(saidOf(card("elsewhere", { asking: true })), "Waiting for your answer");
});

test("a name the app cut short is shown whole while its first message is at hand", () => {
  const whole = "Give every chest a proper loot table with fair odds", cut = whole.slice(0, 34);
  chat("n", [{ k: "you", text: whole }]);
  assert.equal(fullName("n", cut), whole);
  assert.equal(fullName("n", "Chest odds"), "Chest odds");
  assert.equal(fullName("gone", cut), cut);
});

test("Settings' search leaves out what a phone has no use for", () => {
  const found = () => searchSettings("sidebar width").map((r) => r.target);
  phone.set(false); assert.deepEqual(found(), ["set-side-width"]);
  phone.set(true); assert.deepEqual(found(), []);
});
