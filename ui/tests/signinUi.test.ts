import { test } from "node:test";
import assert from "node:assert/strict";
import { store } from "../src/store.ts";
import { noticeOf, linkLine } from "../src/ai.ts";
import { mergeLimitAccounts } from "../src/usage/limits.ts";

test("noticeOf returns waiting sign-in steps for added extra accounts (including device code)", () => {
  const prev = store.get().status;
  store.set({
    ...store.get(),
    status: {
      ai: {
        installed: { chatgpt: true },
        sign_in: {
          "chatgpt:chatgpt-2-abcd": {
            offered: true,
            state: "out",
            login: { state: "waiting", link: true, url: "https://auth.openai.com/codex/device", code: "0O1I-ABCD" },
          },
        },
      },
    },
  });
  try {
    const n = noticeOf("chatgpt:chatgpt-2-abcd");
    assert.ok(n, "added account should get sign-in notice when base AI is installed");
    assert.match(n.text, /0O1I-ABCD/);
    assert.ok(n.buttons.some(([, act]) => act === "open"));
    assert.ok(n.buttons.some(([, act]) => act === "cancel"));
    assert.equal(linkLine("chatgpt:chatgpt-2-abcd", { code: "0O1I-ABCD" }, true), "On the sign-in page, enter this code:");
  } finally {
    store.set({ ...store.get(), status: prev });
  }
});

test("mergeLimitAccounts keeps personal and workspace ChatGPT accounts distinct and merges same account_key across machines", () => {
  const statusA = {
    ai: {
      installed: { chatgpt: true },
      sign_in: {
        chatgpt: { state: "in", who: "user@example.com (Plus)", account_key: "key-personal" },
        "chatgpt:chatgpt-2-ws1": { state: "in", who: "user@example.com (Team)", account_key: "key-team-1" },
        "chatgpt:chatgpt-2-ws2": { state: "in", who: "user@example.com (Team)", account_key: "key-team-2" },
      },
    },
    limits: {
      accounts: [
        { ai: "chatgpt", account: "own", label: "ChatGPT · user@example.com (Plus)", checked: 100, error: "", windows: [{ id: "5h", used: 0.2, resets: 2000, length: 18000 }] },
        { ai: "chatgpt", account: "chatgpt-2-ws1", label: "ChatGPT · user@example.com (Team)", checked: 100, error: "", windows: [{ id: "5h", used: 0.1, resets: 3000, length: 18000 }] },
        { ai: "chatgpt", account: "chatgpt-2-ws2", label: "ChatGPT · user@example.com (Team)", checked: 100, error: "", windows: [{ id: "5h", used: 0.5, resets: 3000, length: 18000 }] },
      ],
    },
  };
  const statusB = {
    ai: {
      installed: { chatgpt: true },
      sign_in: {
        chatgpt: { state: "in", who: "user@example.com (Team)", account_key: "key-team-1" },
      },
    },
    limits: {
      accounts: [
        { ai: "chatgpt", account: "own", label: "ChatGPT · user@example.com (Team)", checked: 120, error: "", windows: [{ id: "5h", used: 0.15, resets: 3000, length: 18000 }] },
      ],
    },
  };
  const merged = mergeLimitAccounts([
    { machineId: "", machineName: "Mac", status: statusA },
    { machineId: "srv", machineName: "dockert1", status: statusB },
  ]);
  assert.equal(merged.length, 3, "personal + two distinct Team workspaces should stay 3 separate rows");
  const ws1 = merged.find((a) => a.key === "chatgpt:id:key-team-1");
  assert.ok(ws1, "workspace 1 keyed by account_key");
  assert.deepEqual(ws1.sources.sort(), ["Mac", "dockert1"], "same workspace across two machines merges");
});
