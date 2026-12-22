import { test } from "node:test";
import assert from "node:assert/strict";
import { compactionOf, elsewhere, saveCompaction } from "../src/settings/compaction";
import { store } from "../src/store";

const srv = { id: "srv", name: "dockert1", online: true }, pc = { id: "pc", name: "riverpc", online: false };
const machines = [srv, pc] as any[];

/* `answers`: what each address says; anything not listed cannot be reached */
async function asked(answers: Record<string, any>, run: () => Promise<any>) {
  const before = globalThis.fetch, calls: any[] = [];
  store.set({ machines });
  globalThis.fetch = (async (url: any, init: any) => {
    calls.push([url, init?.body ? JSON.parse(String(init.body)) : undefined]);
    if (!(url in answers)) throw new Error("unreachable");
    return new Response(JSON.stringify(answers[url]));
  }) as any;
  try { return { calls, got: await run() }; } finally { globalThis.fetch = before; store.set({ machines: [] }); }
}

test("a change is saved here and on every paired computer that is online", async () => {
  const { calls, got } = await asked(
    { "/api/compact-settings": { ok: true }, "/m/srv/api/compact-settings": { ok: true, compact_after: 1_000_000, compact_idle: "off" } },
    () => saveCompaction({ after: 1_000_000 }, machines),
  );
  assert.deepEqual(calls, [
    ["/api/compact-settings", { after: 1_000_000 }],
    ["/m/srv/api/compact-settings", { after: 1_000_000 }],
  ]);
  assert.deepEqual(got, { error: "", saved: { srv: { after: 1_000_000, idle: "off" } }, missed: ["pc"] }, "what a computer answered it uses now, not what was sent");
});

test("a value refused here is not sent to the others", async () => {
  const { calls, got } = await asked({ "/api/compact-settings": { ok: false, error: "Out of range." } }, () => saveCompaction({ after: 5 }, machines));
  assert.equal(calls.length, 1);
  assert.deepEqual(got, { error: "Out of range.", saved: {}, missed: [] });
});

test("a paired computer that cannot be reached is named as missed and does not undo the save here", async () => {
  const { got } = await asked({ "/api/compact-settings": { ok: true } }, () => saveCompaction({ idle: "off" }, machines));
  assert.deepEqual(got, { error: "", saved: {}, missed: ["srv", "pc"] });
});

test("elsewhere tells the computers that follow this setting from those with their own", () => {
  const mine = compactionOf({ compact_after: 1_000_000, compact_idle: "on_return" })!;
  const seen = {
    same: compactionOf({ compact_after: 1_000_000, compact_idle: "on_return" }),
    after: compactionOf({ compact_after: 400_000, compact_idle: "on_return" }),
    blank: compactionOf({ compact_after: null, compact_idle: "on_return" }),
    idle: compactionOf({ compact_after: 1_000_000, compact_idle: "off" }),
    old: compactionOf({ version: "2.0" }),
  };
  assert.equal(seen.old, null, "a version without the setting says nothing about it");
  const list = Object.keys(seen).map((id) => ({ id, name: id, online: true })).concat({ id: "gone", name: "gone", online: false });
  const { same, other } = elsewhere(mine, seen, list as any);
  assert.deepEqual(same.map((m) => m.id), ["same"]);
  assert.deepEqual(other.map((m) => m.id), ["after", "blank", "idle"]);
});
