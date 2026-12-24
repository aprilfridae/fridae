import { test } from "node:test";
import assert from "node:assert/strict";
import { rowsOf, type Row, type ThreadCardRow } from "../src/sidebar/model.ts";

const chat = (id: string, more = {}) => ({
  id, name: id, project: "", own: false, want: false, parent: "", helper: false, started: true, busy: false, now: "", last: "Done",
  ai: "claude", runsOn: "", expert: "", replay: false, asking: false, when: 0, xps: [], since: 0, ...more,
});
const cards = (chats: any[]): Record<string, ThreadCardRow> => {
  const out: Record<string, ThreadCardRow> = {};
  const walk = (rows: Row[]) => { for (const r of rows) { if (r.t === "card") out[r.id] = r; else if (r.t === "box") walk(r.rows); } };
  walk(rowsOf({
    nav: { view: "chat", proj: "", chat: "front", home: "" }, chats, projects: [], review: {}, reviewDone: {}, saved: { chats: [] },
    teams: {}, ais: [], machines: [], directorChatIds: [], agentChatIds: [], here: "", defaultAi: "claude",
  } as any));
  return out;
};

test("every working chat's row says since when it works, not only the open chat's", () => {
  const now = Date.now(), c = cards([
    chat("front", { busy: true, since: now - 5000 }), chat("behind", { busy: true, since: now - 72e6 }), chat("idle"),
  ]);
  assert.deepEqual([c.front.since, c.behind.since, c.idle.since], [now - 5000, now - 72e6, 0]);
});

test("a chat that waits for the user says that instead of a time", () => {
  const c = cards([chat("front"), chat("asks", { busy: true, asking: true, since: Date.now() - 5000 })]);
  assert.equal(c.asks.asking, true);
  assert.equal(c.asks.since, 0);
});
