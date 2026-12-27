import assert from "node:assert/strict";
import test from "node:test";
import { store, type Chat } from "../src/store";
import { rowsOf, type ThreadCardRow } from "../src/sidebar/model";
import { settleChats, settling, undoSettle } from "../src/sidebar/org";

const M = "a1b2c3d4";
const chat = (id: string, project: string, more: Partial<Chat> = {}): Chat => ({
  id, name: id, project, own: true, want: false, parent: "", helper: false, started: true, busy: false, now: "", last: "", ai: "claude",
  runsOn: "", expert: "", replay: false, when: 0, xps: [], ...more,
});

const desk = { id: M, name: "Desk", addr: "", port: 1, fp: "", online: true } as any;
store.set({ machines: [desk] });

test("every open chat can be settled, whichever computer it is on", () => {
  const s = store.get(), chats = [chat("c1", "/p/a"), chat(`${M}~c2`, `${M}~/p/a`), chat(`${M}~c3`, `${M}~/p/b`, { busy: true })];
  const rows = rowsOf({ ...s, projects: [{ path: "/p/a", name: "A" }, { path: `${M}~/p/a`, name: "A" }, { path: `${M}~/p/b`, name: "B" }], chats, defaultAi: "claude", scope: "__all__" } as any);
  const cards = rows.flatMap((r: any) => (r.t === "box" ? r.rows : [r])).filter((r: any) => r.t === "card") as ThreadCardRow[];
  assert.deepEqual(cards.map((c) => [c.id, c.act]).sort(), [[`${M}~c2`, true], [`${M}~c3`, true], ["c1", true]]);
});

test("the close goes to the computer the chat is on, by its name there", async () => {
  const g = globalThis as any, was = [g.fetch, g.setTimeout], sent: [string, string][] = [];
  let run: any = null;
  g.fetch = async (url: string, o: any) => { sent.push([url, JSON.parse(o.body).agent]); return { json: async () => ({ ok: true }) }; };
  g.window.setTimeout = (f: any, ms: number) => { if (ms === 5000) run = f; return 1; };
  store.set({ chats: [chat("c1", "/p/a"), chat(`${M}~c2`, `${M}~/p/a`)] });
  settleChats([`${M}~c2`]); undoSettle();
  assert.equal(sent.length, 0, "Undo is exact: nothing was sent yet");
  settleChats(["c1", `${M}~c2`]); run(); await new Promise((r) => was[1](r, 5));
  assert.deepEqual(sent, [["/api/remove", "c1"], [`/m/${M}/api/remove`, "c2"]]);
  g.fetch = was[0]; store.set({ chats: [] }); settling.set({ ids: [], names: [], n: 99, done: false });
});
