/* Where a new Bot is made: on a linked Linux server and nowhere else, or where its project is when there is none. */
import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import { makeBot, placeFor, servers } from "../src/manager/place";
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

test("a Mac, a PC and a computer that hasn't said what it is are no servers", () => {
  world([machine("pc", false), machine("new", null), machine("gone", true, true, false)], [project("site")]);
  assert.deepEqual(servers(), []);
  assert.deepEqual(placeFor("/p/site"), { key: "/p/site", on: null });
});

test("with a server linked a project here gets its Bot there", async () => {
  world([machine("pc", false), machine("box", true)], [project("site"), project("Site", "box")]);
  assert.equal(placeFor("/p/site").key, "box~/p/Site");
  assert.equal(placeFor("box~/p/Site").key, "box~/p/Site");
  answers = () => ({ ok: true, manager: { project: "/p/Site", chat: "c7", on: true } });
  const r = await makeBot("/p/site", { action: "on" });
  assert.deepEqual([r.ok, r.chat, r.key], [true, "box~c7", "box~/p/Site"]);
  assert.deepEqual(calls.map((c) => c.url), ["/m/box/api/manager"], "and this computer is not asked");
  assert.equal(calls[0].body.project, "/p/Site");
});

test("a server that is off is waited for: nothing is made here instead", async () => {
  world([machine("box", true, false)], [project("site"), project("site", "box")]);
  assert.equal(placeFor("/p/site").on?.m, "box");
  const r = await makeBot("/p/site", { action: "add", name: "Scout" });
  assert.equal(r.ok, false);
  assert.match(r.error!, /The box can't be reached right now/);
  assert.equal(calls.length, 0);
});

test("of two servers the one that is on and has the project is taken", () => {
  world([machine("a", true, false), machine("b", true), machine("c", true)], [project("site"), project("site", "a"), project("site", "c")]);
  assert.equal(placeFor("/p/site").key, "c~/p/site");
  world([machine("a", true, false), machine("b", true)], [project("site"), project("site", "a")]);
  assert.match(placeFor("/p/site").error!, /The a can't be reached/, "its copy is on the one that is off");
});

test("a project the server doesn't have is copied there first, and stays without a Bot when that fails", async () => {
  world([machine("box", true)], [project("site")]);
  assert.equal(placeFor("/p/site").copy, true);
  answers = (url) => (url.includes("project-copy") ? { ok: true, path: "/srv/site" } : { ok: true, manager: { project: "/srv/site", chat: "c1", on: true } });
  const said: string[] = [], r = await makeBot("/p/site", { action: "on" }, (s) => said.push(s));
  assert.equal(r.chat, "box~c1");
  assert.deepEqual([calls[0].body.to, calls[0].body.path], ["box", "/p/site"]);
  assert.equal(said[0], "Copying site to The box…");
  calls = [];
  answers = (url) => (url.includes("project-copy") ? { ok: false, error: "No room there." } : { ok: true });
  assert.equal((await makeBot("/p/site", { action: "on" })).error, "No room there.");
  assert.ok(!calls.some((c) => c.url.includes("/api/manager")));
});

test("on the server's own page a project of a linked Mac gets its Bot on the server", () => {
  world([machine("mac", false)], [project("site"), project("site", "mac"), project("only-there", "mac")], true);
  assert.equal(placeFor("mac~/p/site").key, "/p/site");
  assert.deepEqual([placeFor("mac~/p/only-there").copy, placeFor("mac~/p/only-there").on?.m], [true, ""]);
  assert.equal(placeFor("/p/site").key, "/p/site");
});

test("an older app that doesn't say which computer is a server is no reason to make a Bot here", async () => {
  const kept: Record<string, string> = {}, was = globalThis.localStorage;
  (globalThis as any).localStorage = { getItem: (k: string) => kept[k] ?? null, setItem: (k: string, v: string) => { kept[k] = v; }, removeItem: () => {} };
  const { server: _a, ...old } = machine("box", null), { server: _b, ...pc } = machine("pc", null);
  let list: any[] = [old, pc];
  world([], [project("site"), project("site", "box")]);
  answers = (url) => (url.includes("/api/remote/machines") ? { this: { id: "me", name: "Mac" }, machines: list } : { ai: {}, always_on_capable: url.includes("/m/box/") });
  await loadMachines();
  assert.equal(placeFor("/p/site").key, "box~/p/site");
  assert.deepEqual(servers().map((s) => s.m), ["box"], "the PC is none");
  // and it is remembered while that server is off
  store.set({ machines: [] });
  list = [{ ...old, online: false }, pc];
  await loadMachines();
  assert.match(placeFor("/p/site").error!, /can't be reached/);
  (globalThis as any).localStorage = was;
});
