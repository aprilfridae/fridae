import assert from "node:assert/strict";
import test from "node:test";
import { createLogin } from "../src/remote/webLogin";
import { createHash, webcrypto } from "node:crypto";

test("the paired server receives only a digest and the desktop assembles a fresh fragment", async () => {
  const seen = new Set<string>();
  for (let i = 0; i < 2; i++) {
    let sent = "";
    const link = await createLogin(webcrypto as Crypto, async digest => {
      sent = digest;
      return { ok: true, origin: "https://server.example" };
    });
    const url = new URL(link);
    assert.ok(url.pathname === "/web-login" && !url.search && url.hash.length === 65);
    assert.ok(createHash("sha256").update(url.hash.slice(1)).digest("hex") === sent);
    seen.add(sent);
  }
  assert.equal(seen.size, 2);
});

test("reject untrusted origins before delivery", async () => {
  for (const origin of ["javascript:alert(1)", "https://host/path", "https://u@host", "http://localhost:47528", "http://public.example"]) {
    await assert.rejects(createLogin(webcrypto as Crypto, async () => ({ ok: true, origin })));
  }
});
