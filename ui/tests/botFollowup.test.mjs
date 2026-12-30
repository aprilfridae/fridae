import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
const read = path => readFileSync(new URL(path, import.meta.url), "utf8");

test("branch menu reads status on demand without polling or sending fix requests", () => {
  const menu = read("../src/chat/Tree.tsx").split("function BranchMenu(")[1];
  assert.equal(/setInterval|sendApp\(|askOf\(/.test(menu), false);
  assert.match(menu, /pull_state/);
  assert.match(menu, /Update pull request/);
});

test("standing chat instructions leave follow-up to the project Bot", () => {
  const prompt = read("../../app-rs/src/text/pull_request.txt");
  assert.match(prompt, /action update/);
  assert.match(prompt, /Do not monitor/);
  assert.doesNotMatch(prompt, /settle them on your branch/);
});
