import { test } from "node:test";
import assert from "node:assert/strict";
import { headlineWindows, mergeLimitAccounts, overallLeft } from "../src/usage/limits.ts";
import { mergeUsageRecords, usageAis, usageId } from "../src/usage/usage.ts";

test("Antigravity (Gemini) headline limit and overall percentage ignore Claude and GPT secondary buckets", () => {
  const status = {
    ai: { installed: { gemini: true }, sign_in: {} },
    limits: {
      accounts: [
        {
          ai: "gemini",
          account: "own",
          label: "Gemini · primary@example.com",
          checked: 1000,
          windows: [
            { id: "seven_day", label: "Weekly", used: 0.37, resets: 200000, length: 604800 },
            { id: "five_hour", label: "Session", used: 0.04, resets: 10000, length: 18000 },
            { id: "seven_day_claude_and_gpt", label: "Weekly · Claude and GPT", used: 1.0, resets: 200100, length: 604800 },
            { id: "five_hour_claude_and_gpt", label: "Session · Claude and GPT", used: 0.0, resets: 0, length: 18000 },
          ],
        },
        {
          ai: "gemini",
          account: "gemini-2-second",
          label: "Gemini · second@example.com",
          checked: 1000,
          windows: [
            { id: "seven_day", label: "Weekly", used: 0.0, resets: 200000, length: 604800 },
          ],
        },
      ],
    },
  };

  const merged = mergeLimitAccounts([{ machineId: "", machineName: "dockert1", status }]);
  assert.equal(merged.length, 2);

  const primary = merged.find((a) => a.account === "own")!;
  assert.equal(primary.tightest?.id, "seven_day");
  assert.equal(primary.tightest?.label, "Weekly");
  assert.equal(primary.remaining, 63);
  // Expanded detail still retains all reported windows.
  assert.equal(primary.windows.length, 4);

  // Overall Gemini percentage averages 63% and 100% -> 82% (not 0% and 100% -> 50%).
  assert.equal(overallLeft(merged, "gemini", usageId), 82);
});

test("Grok Bot's weekly pool appears beside the other AIs with its plan name and reset", () => {
  const status = {
    ai: { installed: {}, sign_in: {} },
    limits: {
      accounts: [{
        ai: "grokbot", account: "own", label: "Grok Bot · Premium", checked: 5000, error: "",
        windows: [{ id: "weekly", label: "Weekly", used: 0.005417, resets: 1798972831, length: 604800 }],
      }],
    },
  };
  const merged = mergeLimitAccounts([{ machineId: "", machineName: "here", status }]);
  assert.equal(merged.length, 1);
  assert.equal(merged[0].aiId, "grokbot");
  assert.equal(merged[0].who, "Premium");
  assert.equal(merged[0].tightest?.label, "Weekly");
  assert.equal(merged[0].remaining, 99);
  assert.equal(overallLeft(merged, "grokbot", usageId), 99);
});

test("Antigravity account with only Claude and GPT windows never promotes them to headline or breaks overallLeft", () => {
  const status = {
    ai: { installed: { gemini: true }, sign_in: {} },
    limits: {
      accounts: [
        {
          ai: "gemini",
          account: "own",
          label: "Gemini · onlycg@example.com",
          checked: 1000,
          windows: [
            { id: "seven_day_claude_and_gpt", label: "Weekly · Claude and GPT", used: 1.0, resets: 200100, length: 604800 },
          ],
        },
      ],
    },
  };

  const merged = mergeLimitAccounts([{ machineId: "", machineName: "dockert1", status }]);
  assert.equal(merged[0].tightest, null);
  assert.equal(merged[0].remaining, null);
  assert.equal(overallLeft(merged, "gemini", usageId), null);
  assert.deepEqual(headlineWindows("gemini", merged[0].windows), []);
});

test("OpenCode is left out of Stats: the list, the accounts and the totals", () => {
  assert.deepEqual(usageAis(["claude", "opencode"], ["grokbot", "opencode"], ["opencode"]), ["claude", "grokbot"]);
  const status = { ai: {}, limits: { accounts: [{ ai: "opencode", account: "own", label: "OpenCode", checked: 1, windows: [{ id: "weekly", label: "Weekly", used: 0.5, resets: 9, length: 604800 }] }] } };
  assert.equal(mergeLimitAccounts([{ machineId: "", machineName: "here", status }]).length, 0);
  const t = Date.now() / 1000;
  const merged = mergeUsageRecords([{ machineId: "", usage: { records: [{ t, ai: "opencode", total: 500 }, { t, ai: "claude", total: 70 }] } }]);
  assert.equal(merged.all.total, 70);
  assert.deepEqual(merged.days.flatMap((d) => Object.keys(d.by)), ["claude"]);
});
