import assert from "node:assert/strict";
import { test } from "node:test";
import { chiefLine, engines, home, teams, type Engine } from "../src/bots/page";
import { mayBot } from "../src/settings/bots";
import { store } from "../src/store";
import type { Manager } from "../src/manager/model";

const engine = (m: string, more: Partial<Engine> = {}): Engine => ({ m, on: true, doing: "", error: "", chief: "", ...more });
const bot = (project: string, id: string, name: string, more = {}) => ({ key: project + id, project, id, name, chat: "c-" + name, ...more }) as unknown as Manager;

test("a project's first Bot stands before its others, and a linked server's Bots under its name", () => {
  store.set({ machines: [{ id: "m1", online: true }] as any });
  const all = { a: bot("/p/zoo", "x", "Ada"), b: bot("/p/zoo", "", "Zoo Bot"), c: bot("/p/ant", "", "Ant Bot"), d: bot("m1~/p/far", "", "Far Bot"), e: bot("/p/new", "", "New Bot", { chat: "" }), f: bot("/p/zoo", "t", "Twin", { twin: true }) };
  const got = teams(all, "", (p) => p.split("/").pop()!).flatMap((p) => p.teams.map((t) => t.bots.map((b) => b.name)));
  assert.deepEqual(got, [["Ant Bot"], ["Zoo Bot", "Ada"], ["Far Bot"]]);
});
test("the page shows this computer's Chief, else one of a server that can be reached", () => {
  store.set({ machines: [{ id: "m1", online: false }, { id: "m2", online: true }] as any });
  assert.equal(home({}), null, "a computer without a server has none");
  assert.equal(home({ m1: engine("m1"), m2: engine("m2") })!.m, "m2");
  assert.equal(home({ m1: engine("m1"), m2: engine("m2"), "": engine("") })!.m, "");
  assert.equal(home({ m1: engine("m1") })!.m, "m1");
});
test("any project on a server can get a Bot, and one on a computer without it cannot", () => {
  engines.set({});
  assert.equal(mayBot("/p/zoo", null), false);
  engines.set({ "": engine("") });
  assert.equal(mayBot("/p/zoo", null), true, "also before the Bots' settings were read");
});
test("the Chief's line says what it waits for", () => {
  const words = (e: Engine, chat?: any) => chiefLine(e, chat).words;
  assert.deepEqual([words(engine("")), words(engine("", { on: false })), words(engine("", { on: false, doing: "Getting the Bots ready" })), words(engine("", { on: false, error: "no" }))], ["Ask me about any project", "Starting", "Getting the Bots ready", "Not running right now"]);
  assert.deepEqual(chiefLine(engine(""), { asking: true, busy: true } as any), { words: "Has a question for you", needs: true });
});
