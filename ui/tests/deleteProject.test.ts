import { test } from "node:test";
import assert from "node:assert/strict";
import { copiesOf, deleteCopies, goes } from "../src/project/remove.ts";
import { projectsGone, withHistory, withProjects } from "../src/remote/remote.ts";
import { store } from "../src/store.ts";

const M = "aa11", N = "bb22";
store.set({ machines: [{ id: M, name: "Desk", online: true }, { id: N, name: "Server", online: true }] as any });
const p = (path: string, name: string) => ({ path, name }) as any;

/** The app and the other computers, answering `says(url, body)`; gives every POST back. */
function app(says: (url: string, body: any) => [number, any]) {
  const asked: [string, any][] = [];
  (globalThis as any).fetch = async (url: string, o: any) => {
    const body = o.body ? JSON.parse(o.body) : undefined;
    if (o.method === "POST") asked.push([url, body]);
    const [status, said] = says(url, body);
    return { status, ok: status === 200, json: async () => said };
  };
  return asked;
}

test("a project's row stands for its copies on every computer", () => {
  const all = [p("/w/tide", "Tide"), p("/x/tide", "tide"), p(`${M}~C:\\w\\tide`, "tide "), p(`${N}~/srv/tide`, "Tide"), p(`${N}~/srv/isles`, "isles")];
  assert.deepEqual(copiesOf("/w/tide", all), ["/w/tide", `${M}~C:\\w\\tide`, `${N}~/srv/tide`], "never another folder of that name on the same computer");
  assert.deepEqual(copiesOf(`${N}~/srv/isles/`, all), [`${N}~/srv/isles`]);
  assert.deepEqual(copiesOf("/gone", all), ["/gone"], "one that is on no list any more");
  assert.equal(goes([]), "This deletes its folder with every file in it, its chats and its Bot or lead.");
  assert.equal(goes(["This PC", "Desk", "Server"]), "This deletes its folder with every file in it, its chats and its Bot or lead, on This PC, Desk and Server.");
});

test("this computer's app is asked once, for all of them", async () => {
  const asked = app(() => [200, { ok: true, said: "tide is deleted. It will be deleted on Desk when that computer is back." }]);
  assert.deepEqual(await deleteCopies("tide", ["/w/tide", `${M}~/m/tide`]), { ok: true, said: "tide is deleted. It will be deleted on Desk when that computer is back." });
  assert.deepEqual(asked, [["/api/project-delete", { name: "tide", copies: [{ machine: "", path: "/w/tide" }, { machine: M, path: "/m/tide" }] }]]);
});

test("an app that is older than the page deletes one copy at a time", async () => {
  const asked = app((url, b) => url === "/api/project-delete" ? [404, { error: "not found" }] : b.trash && b.path === "/w/tide" ? [200, { ok: false, error: "That folder is no longer there. Remove it from Fridae instead." }] : [200, { ok: true }]);
  assert.deepEqual(await deleteCopies("tide", ["/w/tide", `${M}~/m/tide`]), { ok: true, said: "tide is deleted." });
  assert.deepEqual(asked.slice(1).map(([url, b]) => [url, b.path, b.trash]), [["/api/project", "/w/tide", true], ["/api/project", "/w/tide", false], [`/m/${M}/api/project`, "/m/tide", true]]);
});

test("what is deleted does not come back while its computer is away or slow", async () => {
  const list = { [M]: [p("/m/tide", "tide"), p("/m/isles", "isles")], [N]: [p("/srv/tide", "tide")] } as any;
  let down = false;
  app((url) => {
    const m = url.split("/")[2];
    if (down) return [502, { error: "offline" }];
    return url.endsWith("/api/projects") ? [200, { projects: list[m] }] : [200, { chats: [{ id: "c1", project: "/m/tide" }, { id: "c2", project: "/m/isles" }], deleted: [] }];
  });
  const paths = async (leaving: any[]) => (await withProjects({ projects: [p("/w/x", "x")], leaving })).projects.map((x: any) => x.path);
  assert.deepEqual(await paths([]), ["/w/x", `${M}~/m/tide`, `${M}~/m/isles`, `${N}~/srv/tide`]);
  // waits for Desk: hidden, with its chats, though Desk still has it
  assert.deepEqual(await paths([{ machine: M, path: "/m/tide" }]), ["/w/x", `${M}~/m/isles`, `${N}~/srv/tide`]);
  assert.deepEqual((await withHistory({ chats: [] })).chats.filter((c: any) => c.id.startsWith(M)).map((c: any) => c.id), [`${M}~c2`]);
  // deleted there; the next answer does not come, and what was remembered of that computer stands in
  projectsGone([`${N}~/srv/tide`]);
  down = true;
  assert.deepEqual(await paths([]), ["/w/x", `${M}~/m/tide`, `${M}~/m/isles`]);
});
