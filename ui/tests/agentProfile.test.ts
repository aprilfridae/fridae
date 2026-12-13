import { test } from "node:test";
import assert from "node:assert/strict";
import {
  agentAppearance, rememberAppearance, clearAppearance,
  agentInstructions, splitInstructions, TONES, agentInitials,
} from "../src/agents/profile.ts";

test("a legacy agent keeps its original instructions until a tone is chosen", () => {
  for (const prompt of ["", "  Keep my layout.  \n", "Friendly.\n\nGreeting"]) {
    const draft = splitInstructions(prompt);
    assert.equal(draft.tone, null);
    assert.equal(agentInstructions(draft), prompt);
  }
});

test("tone reaches the agent, stays separate from custom text, and never accumulates on save", () => {
  const system_prompt = "Check the mix and give me a summary.\n\nKeep the WAVs.";
  for (const tone of TONES) {
    const first = agentInstructions({ tone, system_prompt });
    assert.ok(first.includes(tone));
    assert.deepEqual(splitInstructions(first), { tone, system_prompt });
    assert.equal(agentInstructions(splitInstructions(first)), first);
    assert.deepEqual(splitInstructions(agentInstructions({ tone, system_prompt: "" })), { tone, system_prompt: "" });
  }
});

test("appearance follows the server, with an isolated fallback on older hosts", () => {
  const data = new Map<string, string>();
  const original = globalThis.localStorage;
  globalThis.localStorage = {
    getItem: k => data.get(k) || null,
    setItem: (k, v) => { data.set(k, v); },
    removeItem: k => { data.delete(k); },
  } as Storage;
  try {
    const original = { id: "ag_123" };
    const before = agentAppearance("home", original);
    const chosen = { portrait: "beanie", color: "#27272A" };
    rememberAppearance("home", original, chosen);
    assert.deepEqual(agentAppearance("home", original), chosen);
    assert.deepEqual(agentAppearance("other", original), before);
    assert.deepEqual(agentAppearance("home", { ...original, color: "#D97706", portrait: "bun" }), { portrait: "bun", color: "#D97706" });
    clearAppearance("home", original.id);
    assert.deepEqual(agentAppearance("home", original), before);
    const invalid = { ...original, color: "url(invalid)", portrait: "http://invalid" };
    assert.deepEqual(agentAppearance("home", invalid), before);
    rememberAppearance("home", { ...original, ...chosen }, chosen);
    assert.equal(data.size, 0);
  } finally { globalThis.localStorage = original; }
});

test("agent initials follow the name and preserve Unicode characters", () => {
  assert.equal(agentInitials("  mira "), "M");
  assert.equal(agentInitials("  studio   mix desk "), "SD");
  assert.equal(agentInitials("Éva S"), "ÉS");
  assert.equal(agentInitials("🎶 Audio"), "🎶A");
  assert.equal(agentInitials("  "), "—");
});
