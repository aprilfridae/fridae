/* A project on the Linux server has a Bot, any other a lead where it is. */
import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import { kindFor, makeBot, placeFor } from "../src/manager/place";
import { unique } from "../src/manager/model";
import { heading, kindOf, servers, yours } from "../src/manager/servers";
import { loadMachines } from "../src/remote/remote";
import { setHost } from "../src/host";
import { store } from "../src/store";

const machine = (id: string, server: boolean | null, online = true, paired = true) => ({ id, name: "The " + id, addr: "", port: 1, fp: "", online, paired, server });
const project = (name: string, on = "") => ({ path: (on ? on + "~" : "") + "/p/" + name, name, ...(on ? { machine: on } : {}) });
const world = (machines: any[], projects: any[], web = false) => store.set({ machines, projects, status: { web_mode: web }, here: "This one" } as any);
let calls: { url: string; body: any }[] = [], answers: (url: string, body: any) => any = () => ({ ok: true });
(globalThis as any).fetch = async (url: string, o: any = {}) => {
  const body = o.body ? JSON.parse(o.body) : null;
  calls.push({ url: String(url).split("?")[0], body });
  const r = answers(String(url), body);
  return { ok: true, status: 200, headers: new Headers({ "content-type": "application/json" }), json: async () => r, text: async () => JSON.stringify(r) };
};
beforeEach(() => { calls = []; setHost({ loadProjects: async () => {}, sayTop() {} } as any); });

test("on the server it is a Bot, and anywhere else a lead, with or without a server", () => {
  world([machine("pc", false), machine("new", null), machine("box", true, false)], [project("site"), project("shop", "box"), project("tool", "pc")]);
  assert.deepEqual(["/p/site", "box~/p/shop", "pc~/p/tool", "new~/p/x", "box~c7"].map(kindOf), ["lead", "Bot", "lead", "lead", "Bot"], "also while the server is off, and for a chat");
  assert.deepEqual([yours(), heading("Bot", 2), heading("lead"), heading("lead", 2)], ["Your Bots", "Bots", "Lead", "Leads"]);
  world([machine("pc", false)], [project("site")]);
  assert.deepEqual([kindOf("/p/site"), yours()], ["lead", "Your leads"]);
  world([machine("mac", false)], [], true);
  assert.deepEqual([kindOf("/p/site"), kindOf("mac~/p/site")], ["Bot", "lead"], "and on the server's own page");
});

test("without a server a project gets its lead right here", async () => {
  world([machine("pc", false), machine("gone", true, true, false)], [project("site")]);
  answers = (_url, body) => ({ ok: true, manager: { project: body.project, chat: "c1", on: true } });
  assert.deepEqual(await makeBot("/p/site", { action: "on" }), { ok: true, chat: "c1" });
  assert.deepEqual(calls.map((c) => [c.url, c.body.project]), [["/api/manager", "/p/site"]]);
  assert.equal(kindFor("/p/site"), "lead");
});

test("a project on this computer gets its lead here, and one on the server its Bot there", async () => {
  world([machine("pc", false), machine("box", true)], [project("site"), project("shop", "box")]);
  answers = (_url, body) => ({ ok: true, manager: { project: body.project, chat: "c7", on: true } });
  assert.deepEqual(await makeBot("/p/site", { action: "on" }), { ok: true, chat: "c7" });
  assert.deepEqual(await makeBot("box~/p/shop", { action: "add", name: "Scout" }), { ok: true, chat: "box~c7" });
  assert.deepEqual(calls.map((c) => [c.url, c.body.project]), [["/api/manager", "/p/site"], ["/m/box/api/manager", "/p/shop"]]);
  assert.deepEqual(["/p/site", "box~/p/shop"].map(kindFor), ["lead", "Bot"]);
});

test("a project that is in both places is the server's", async () => {
  world([machine("a", true, false), machine("b", true)], [project("site"), project("Site", "b"), project("site", "a")]);
  assert.equal(placeFor("/p/site"), "b~/p/Site", "and of two servers the one that is on");
  world([machine("a", true, false)], [project("site"), project("site", "a"), project("mine")]);
  assert.match((await makeBot("/p/site", { action: "on" })).error!, /The a can't be reached right now/);
  assert.equal(calls.length, 0);
  assert.equal(placeFor("/p/mine"), "/p/mine", "a local one doesn't wait for the server");
});

test("of a Bot and a lead for the same project the one that is used is shown, else the server's", () => {
  world([machine("box", true)], [project("site"), project("site", "box")]);
  const one = (key: string, used: boolean) => ({ key, project: key, id: "", share: "site", chat: "c1700000000000-1", used, made: true, jobs: [], asks: [] }) as any;
  const twin = (a: boolean, b: boolean) => { const u = unique({ "/p/site": one("/p/site", a), "box~/p/site": one("box~/p/site", b) }); return [u["/p/site"].twin, u["box~/p/site"].twin]; };
  assert.deepEqual([twin(false, false), twin(true, false), twin(true, true)], [["box~/p/site", ""], ["", "/p/site"], ["box~/p/site", ""]]);
});

test("on the server's own page it is the same", () => {
  world([machine("mac", false)], [project("site"), project("site", "mac"), project("only-there", "mac")], true);
  assert.deepEqual([placeFor("mac~/p/site"), placeFor("mac~/p/only-there")], ["/p/site", "mac~/p/only-there"]);
});

test("an older app doesn't say which computer is a server, so the page finds out", async () => {
  const kept: Record<string, string> = {}, was = globalThis.localStorage;
  (globalThis as any).localStorage = { getItem: (k: string) => kept[k] ?? null, setItem: (k: string, v: string) => { kept[k] = v; }, removeItem: () => {} };
  const { server: _a, ...old } = machine("box", null), { server: _b, ...pc } = machine("pc", null);
  let list: any[] = [old, pc];
  world([], [project("site"), project("site", "box")]);
  answers = (url) => (url.includes("/api/remote/machines") ? { this: { id: "me", name: "Mac" }, machines: list } : { ai: {}, always_on_capable: url.includes("/m/box/") });
  await loadMachines();
  assert.equal(placeFor("/p/site"), "box~/p/site");
  assert.deepEqual(servers().map((s) => s.m), ["box"], "the PC is none");
  // and it is remembered while that server is off
  store.set({ machines: [] });
  list = [{ ...old, online: false }, pc];
  await loadMachines();
  assert.equal(kindOf("box~/p/site"), "Bot");
  (globalThis as any).localStorage = was;
});
