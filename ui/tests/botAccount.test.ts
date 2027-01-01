// A Bot's Google account in the composer: what is shown is what was picked for that Bot, and one that can't be used is flagged.
import { test } from "node:test";
import assert from "node:assert/strict";
import { accountChoice } from "../src/chat/AccountChip.tsx";
import { event } from "../src/chat/chatStore.ts";
import { setChatHost } from "../src/chat/host.ts";
import { managers } from "../src/manager/model.ts";

const acct = (name: string, n: number, ready = true) => ({ id: "gemini:" + name, name, n, ready });
function bots(accounts: any[], own = "in") {
  const chat = (id: string, more = {}) => ({ id, name: id, ai: "gemini", started: true, xps: {}, ...more });
  const all = new Map<string, any>([["one", chat("one")], ["two", chat("two")], ["plain", chat("plain")]]);
  setChatHost({ agents: all, rvAll: {}, SW: {}, STAGE_NAMES: {}, current: "one", curProj: "", view: "chat", projects: { projects: [] }, saved: [], AIS: [["gemini", "Gemini"]], aiName: () => "Gemini", isHelper: () => false, chatAi: (p: any) => p?.ai || "gemini", caps: () => ({}),
    status: { ai: { accounts: { gemini: { accounts } }, sign_in: { gemini: { state: own } } } } } as any);
  managers.set(Object.fromEntries(["one", "two"].map((c) => [c, { chat: c, by: "openmausbot", there: true, jobs: [] }])) as any);
  return { one: all.get("one"), two: all.get("two"), plain: all.get("plain"), pick: (p: any, account: number, name: string) => event(p, { kind: "account_pick", account, name }) };
}
const both = [acct("gemini-2-aaaa", 2), acct("gemini-2-bbbb", 3)];

test("a Bot with no pick shows none, and a pick is shown for that Bot only", () => {
  const { one, two, plain, pick } = bots(both);
  assert.equal(accountChoice(one, "gemini")!.n, 0, "not the user's own: nobody picked it");
  assert.equal(accountChoice(plain, "gemini")!.n, 1, "another chat is as it was");
  pick(one, 3, "gemini-2-bbbb");
  assert.deepEqual([accountChoice(one, "gemini")!.n, accountChoice(two, "gemini")!.n, accountChoice(plain, "gemini")!.n], [3, 0, 1]);
  assert.equal(accountChoice(one, "gemini")!.lost, false);
});

test("the pick stays what it was when the chat is opened again, and when the accounts get other numbers", () => {
  const { one, pick } = bots(both);
  event(one, { kind: "account", account: 3 });
  pick(one, 3, "gemini-2-bbbb");
  assert.equal(accountChoice(one, "gemini")!.n, 3);
  bots([acct("gemini-2-bbbb", 2)]);
  assert.equal(accountChoice(one, "gemini")!.n, 2, "the one before it was removed");
});

test("a pick that can't be used is flagged, and no other account looks picked", () => {
  for (const left of [[both[0]], [both[0], acct("gemini-2-bbbb", 3, false)]]) {
    const { one, pick } = bots(left);
    pick(one, left.length > 1 ? 3 : 0, "gemini-2-bbbb");
    const got = accountChoice(one, "gemini")!;
    assert.deepEqual([got.lost, got.n], [true, 0]);
  }
  const { one, pick } = bots(both, "out");
  pick(one, 1, "");
  assert.equal(accountChoice(one, "gemini")!.lost, true, "the user's own, signed out");
});

test("a Bot's other AIs have no account to pick, and another AI takes the pick back", () => {
  const { one, pick } = bots(both);
  assert.equal(accountChoice(one, "claude"), null);
  pick(one, 2, "gemini-2-aaaa");
  event(one, { kind: "ai", ai: "claude", from: "gemini" });
  event(one, { kind: "ai", ai: "gemini", from: "claude" });
  assert.deepEqual([accountChoice(one, "gemini")!.n, accountChoice(one, "gemini")!.lost], [0, false]);
});
