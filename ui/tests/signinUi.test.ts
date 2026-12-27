import { test } from "node:test";
import assert from "node:assert/strict";
import { store } from "../src/store.ts";
import { noticeOf, linkLine, pressSignIn, sendCode, signInView, waitLine } from "../src/ai.ts";
import { providerAction, readyProviders } from "../src/providerSetup.ts";
import { needsYou } from "../src/settings/Connections.tsx";
import { mergeLimitAccounts, overallLeft } from "../src/usage/limits.ts";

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

test("mergeLimitAccounts and overallLeft exclude Antigravity Claude and GPT bucket from Gemini headline quota", () => {
  const status = {
    ai: {
      installed: { gemini: true },
      sign_in: { gemini: { state: "in", who: "river@example.com" } },
    },
    limits: {
      accounts: [
        {
          ai: "gemini",
          account: "own",
          label: "Gemini · river@example.com",
          checked: 200,
          error: "",
          windows: [
            { id: "seven_day_claude_and_gpt", label: "Weekly · Claude and GPT", used: 0.9, resets: 5000, length: 604800 },
            { id: "five_hour_claude_and_gpt", label: "Session · Claude and GPT", used: 1.0, resets: 4000, length: 18000 },
            { id: "seven_day", label: "Weekly", used: 0.12, resets: 6000, length: 604800 },
            { id: "five_hour", label: "Session", used: 0.08, resets: 3000, length: 18000 },
          ],
        },
      ],
    },
  };
  const merged = mergeLimitAccounts([{ machineId: "", machineName: "Mac", status }]);
  assert.equal(merged.length, 1);
  assert.equal(merged[0].tightest?.id, "seven_day", "headline window uses Gemini's own Weekly window, not Claude and GPT");
  assert.equal(merged[0].tightest?.label, "Weekly");
  assert.equal(merged[0].remaining, 88);
  assert.equal(merged[0].windows[0].id, "seven_day", "primary Gemini windows stay ordered ahead of secondary pool");
  assert.equal(overallLeft(merged, "gemini"), 88, "sidebar overallLeft excludes Claude and GPT secondary bucket");
});

const withAi = async (ai: any, fn: () => unknown) => {
  const prev = store.get().status;
  store.set({ ...store.get(), status: { ai } });
  try { await fn(); } finally { store.set({ ...store.get(), status: prev }); }
};
const one = (s: any, installed = true) => ({ installed: { claude: installed }, sign_in: { claude: { offered: true, login: { state: "", message: "" }, ...s } } });

test("a sign-in that ran out is asked for again everywhere, though its tool still says signed in", async () => {
  const ai = one({ state: "in", who: "me@example.com", expired: true, checked: true });
  await withAi(ai, () => {
    const v = signInView("", "claude");
    assert.match(v.text, /has run out/);
    assert.deepEqual(v.buttons, [["Sign in", "login"]]);
    assert.equal(v.ok, false);
  });
  assert.equal(providerAction(ai, "claude"), "login");
  assert.deepEqual(readyProviders(ai), []);
  assert.equal(needsYou(ai), true);
  assert.equal(needsYou(one({ state: "in" })), false);
});

test("a failed try over a sign-in that still works says both, and one that failed says why", () =>
  withAi(one({ state: "in", who: "me@example.com", login: { state: "failed", message: "the sign-in was denied" } }), async () => {
    assert.equal(signInView("", "claude").text, "The sign-in did not finish: the sign-in was denied. me@example.com is still signed in.");
    await withAi(one({ state: "out", login: { state: "failed", message: "nobody finished it within 10 minutes" } }), () => {
      const v = signInView("", "claude");
      assert.equal(v.text, "The sign-in did not finish: nobody finished it within 10 minutes. Try again.");
      assert.deepEqual(v.buttons, [["Sign in", "login"]]);
    });
  }));

test("a waiting sign-in names one next step, and never a box that is not there", () => {
  const url = "https://claude.ai/oauth/authorize?x=1";
  assert.match(waitLine({}), /cancel and try again/);
  assert.match(waitLine({ url }), /open it here/);
  assert.match(waitLine({ url, paste: true }), /If it shows a code, paste it here/);
  assert.equal(waitLine({ url, paste: true, pasted: true }), "Checking the code...");
  assert.match(linkLine("claude", { url, paste: true, message: "Invalid code" }), /^Invalid code\. Sign in on the sign-in page/);
  assert.equal(linkLine("claude", {}), "Starting the sign-in...");
});

test("another computer's sign-in never shows this computer's state", () =>
  withAi(one({ state: "out" }), () => {
    const v = signInView("srv", "claude", one({ state: "in", who: "x" }));
    assert.equal(v.ok, true);
    assert.equal(v.text, "");
    assert.equal(signInView("srv", "claude", undefined).ok, false, "not heard from yet");
  }));

test("a press that got no answer says so, and a pasted code's refusal is told", async () => {
  const real = globalThis.fetch;
  try {
    globalThis.fetch = (async () => { throw new Error("down"); }) as any;
    await withAi(one({ state: "out" }), async () => {
      await pressSignIn("claude", "login");
      assert.equal(signInView("", "claude").text, "Could not reach the app. Try again.");
      assert.equal(await sendCode("", "claude", "abc"), "Could not reach the app. Try again.");
    });
    globalThis.fetch = (async () => new Response(JSON.stringify({ ok: false, error: "This sign-in is not waiting for a code any more. Start it again." }))) as any;
    assert.equal(await sendCode("", "claude", "abc"), "This sign-in is not waiting for a code any more. Start it again.");
  } finally { globalThis.fetch = real; }
});
