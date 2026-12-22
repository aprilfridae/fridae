import { test } from "node:test";
import assert from "node:assert/strict";
import { webcrypto } from "node:crypto";
import { setChatHost } from "../src/chat/host";
import { moveChat, movingTo, replyOver } from "../src/remote/move";
import { store } from "../src/store";

test("moving a busy worktree renews the hold and copies the held source before exporting", async () => {
  if (!globalThis.crypto) Object.defineProperty(globalThis, "crypto", { value: webcrypto });
  const before = globalThis.fetch;
  const id = "src~c999-1", pane = { busy: true, project: { path: "src~/empty" } };
  const calls: any[] = [];
  const source = "fridae-workspace:abc:c999-1";
  store.set({ machines: [{ id: "src", name: "server", online: true }] as any });
  setChatHost({ agents: new Map([[id, pane], ["c999-2", {}]]), say: assert.fail });
  globalThis.fetch = async (url, init) => {
    const b = JSON.parse(String(init?.body));
    calls.push({ url, ...b });
    const reply = { check: { room: true, installed: true }, hold: { source },
      copy: { path: "C:/portfolio" }, out: { chat: {} }, in: { agent: "c999-2" } }[b.action];
    return new Response(JSON.stringify({ ok: true, ...reply }));
  };
  try {
    await moveChat(id, "");
    pane.busy = false;
    replyOver(id);
    for (let i = 0; i < 100 && movingTo(id) !== null; i++) await new Promise(r => setTimeout(r, 15));
    assert.deepEqual(calls.map(c => c.action), ["check", "hold", "hold", "copy", "out", "in", "away"]);
    assert.equal(calls[1].workspace, true);
    assert.equal(calls[2].move, calls[1].move);
    assert.equal(calls[3].url, "/api/project-copy");
    assert.equal(calls[3].path, source);
    assert.equal(calls[3].from, "src");
    assert.equal(calls[5].project, "C:/portfolio");
  } finally { globalThis.fetch = before; }
});
