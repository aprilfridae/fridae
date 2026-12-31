import assert from "node:assert/strict";
import { test } from "node:test";
import { masterLine, orderOf, readMaster, teams } from "../src/bots/page";
import { store } from "../src/store";
import type { Manager } from "../src/manager/model";

const order = (more: object) => ({ id: "o1", from: "m", chat: "a", name: "Tidewater", title: "New logo", state: "working", note: "", at: 1, over: 0, ...more });
const bot = (project: string, id: string, name: string) => ({ key: project + id, project, id, name, chat: "c-" + name, twin: "" }) as unknown as Manager;

test("a computer without a master says so, and one with none opened yet has an empty chat", () => {
  assert.equal(readMaster("", null).there, false);
  assert.equal(readMaster("", { ok: false, error: "not found" }).there, false);
  const x = readMaster("", { ok: true, chat: "", status: "", orders: [] });
  assert.deepEqual([x.there, x.chat], [true, ""]);
});

test("its line says what it waits for, and whom it needs the user for", () => {
  const x = (orders: object[], status = "") => readMaster("", { ok: true, chat: "m", status, orders });
  assert.equal(masterLine(x([])).words, "Your right hand");
  assert.equal(masterLine(x([order({})])).words, "Waits for Tidewater");
  assert.equal(masterLine(x([order({}), order({ id: "o2", name: "Harbour" })])).words, "Waits for Tidewater and Harbour");
  assert.equal(masterLine(x([order({}), order({ id: "o2", name: "Harbour" }), order({ id: "o3", name: "Ledger" })])).words, "Waits for 3 Bots");
  assert.deepEqual(masterLine(x([order({}), order({ id: "o2", name: "Harbour", state: "needs" })], "Changing the hours")), { words: "Harbour needs you", needs: true });
  assert.equal(masterLine(x([order({})], "Changing the hours")).words, "Changing the hours");
  // what a lead gave its crew is not the master's
  assert.equal(masterLine(x([order({ from: "lead" })])).words, "Your right hand");
});

test("a Bot's newest open order is the one that counts", () => {
  const x = readMaster("", { ok: true, chat: "m", orders: [order({ at: 1, title: "Old" }), order({ id: "o2", at: 5, title: "New" }), order({ id: "o3", at: 9, title: "Over", state: "done" })] });
  assert.equal(orderOf(x, "a")?.title, "New");
  assert.equal(orderOf(x, "b"), undefined);
});

test("each lead stands with its crew, and a project without a lead keeps its Bots", () => {
  const all = Object.fromEntries([bot("/tide", "b2", "Support"), bot("/tide", "", "Tide Bot"), bot("/tide", "b1", "Pictures"), bot("/ledger", "b9", "Helper")].map((m) => [m.key, m]));
  const [part] = teams({ ...all, twin: { ...bot("/x", "", "Twin"), twin: "elsewhere" } }, "", (p) => p);
  assert.deepEqual(part.teams.map((t) => [t.project, t.lead?.name || "", t.crew.map((c) => c.name)]), [["/ledger", "", ["Helper"]], ["/tide", "Tide Bot", ["Pictures", "Support"]]]);
});

test("the server's Bots come before other computers' leads", () => {
  const was = store.get();
  store.set({ machines: [{ id: "a-pc", name: "PC", addr: "", port: 1, fp: "", online: true, server: false }, { id: "box", name: "Box", addr: "", port: 1, fp: "", online: true, server: true }] } as any);
  const all = Object.fromEntries([bot("/tide", "", "tide lead"), bot("a-pc~/art", "", "art lead"), bot("box~/shop", "", "shop Bot")].map((m) => [m.key, m]));
  const parts = (first: string) => teams(all, first, (p) => p).map((p) => [p.m, p.bots]);
  assert.deepEqual(parts("box"), [["box", true], ["", false], ["a-pc", false]]);
  assert.deepEqual(parts(""), [["", false], ["box", true], ["a-pc", false]]);
  store.set(was);
});
