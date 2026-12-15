import { test } from "node:test";
import assert from "node:assert/strict";
import * as mm from "../src/chat/multiModel.ts";

const opus = { key: "claude:opus", ai: "claude", model: "opus", effort: "high", label: "Opus" };
const sonnet = { key: "claude:sonnet", ai: "claude", model: "sonnet", effort: "high", label: "Sonnet" };
const deepseek = { key: "opencode:opencode-go/deepseek-v4.1-flash", ai: "opencode", model: "opencode-go/deepseek-v4.1-flash", label: "DeepSeek 4.1 Flash" };
const gemini = { key: "gemini:pro", ai: "gemini", model: "pro", label: "Gemini Pro" };
const codex = { key: "chatgpt:gpt-5", ai: "chatgpt", model: "gpt-5", label: "GPT-5" };
const cursor = { key: "cursor:auto", ai: "cursor", model: "auto", label: "Auto" };
const claude7 = { key: "claude:haiku", ai: "claude", model: "haiku", label: "Haiku" };

function reset() {
  mm.clearMultiTargets();
  mm.setCompareMode(false);
  mm.syncMultiDraft("", true);
  mm.setMultiHost({});
  mm.registerTreeProbe(() => false);
}

test("first Shift-click seeds the current model and the clicked model; removing down to one leaves multi-mode", () => {
  reset();
  mm.toggleTarget(deepseek, opus);
  assert.deepEqual(mm.multiTargets().map((t) => t.model), ["opus", "opencode-go/deepseek-v4.1-flash"]);
  assert.equal(mm.isMultiMode(), true);
  assert.equal(mm.hasTarget("claude", "opus"), true);
  assert.equal(mm.hasTarget("opencode", "opencode-go/deepseek-v4.1-flash"), true);

  // Clicking an already-selected target removes it; two become one -> normal single-model mode.
  mm.toggleTarget(deepseek, opus);
  assert.deepEqual(mm.multiTargets(), []);

  // Same with more than two: removing from three down to one clears the list.
  mm.toggleTarget(deepseek, opus);
  mm.toggleTarget(gemini, opus);
  mm.removeTarget(opus.key);
  assert.equal(mm.isMultiMode(), true);
  assert.deepEqual(mm.multiTargets().map((t) => t.ai), ["opencode", "gemini"]);
  mm.removeTarget(deepseek.key);
  assert.deepEqual(mm.multiTargets(), []);
  assert.equal(mm.isMultiMode(), false);
});

test("models from different providers collect together and toggle cleanly", () => {
  reset();
  mm.toggleTarget(opus);
  mm.toggleTarget(deepseek);
  mm.toggleTarget(gemini);
  assert.deepEqual(mm.multiTargets().map((t) => t.ai), ["claude", "opencode", "gemini"]);
  assert.equal(mm.hasTarget("claude", "opus"), true);
  assert.equal(mm.hasTarget("gemini", "pro"), true);
  assert.equal(mm.hasTarget("claude", "sonnet"), false);

  // Selecting the same model again removes it, leaving the others untouched.
  mm.toggleTarget(gemini);
  assert.deepEqual(mm.multiTargets().map((t) => t.ai), ["claude", "opencode"]);
  assert.equal(mm.hasTarget("gemini", "pro"), false);
});

test("compare mode stays on with one target and caps at six models with a friendly message", () => {
  reset();
  const said = [];
  mm.setMultiHost({ say: (text) => said.push(text) });
  mm.setCompareMode(true);
  assert.equal(mm.compareMode(), true);
  assert.equal(mm.isMultiMode(), true);
  mm.toggleTarget(opus);
  assert.equal(mm.multiTargets().length, 1);
  assert.equal(mm.isMultiMode(), true);
  // Removing the only target while comparing leaves compare mode ready for another pick.
  mm.removeTarget(opus.key);
  assert.equal(mm.multiTargets().length, 0);
  assert.equal(mm.compareMode(), true);

  for (const t of [opus, sonnet, deepseek, gemini, codex, cursor]) mm.toggleTarget(t);
  assert.equal(mm.multiTargets().length, mm.MAX_MULTI_MODELS);
  mm.toggleTarget(claude7);
  assert.equal(mm.multiTargets().length, mm.MAX_MULTI_MODELS);
  assert.deepEqual(said, ["Compare up to 6 models at once."]);

  // Turning compare mode off keeps a real comparison, but drops a single leftover pick.
  mm.clearMultiTargets();
  for (const t of [opus, sonnet, deepseek]) mm.toggleTarget(t);
  assert.equal(mm.multiTargets().length, 3);
  mm.setCompareMode(false);
  assert.equal(mm.multiTargets().length, 3);
  assert.equal(mm.isMultiMode(), true);
  mm.removeTarget(opus.key);
  mm.removeTarget(sonnet.key);
  assert.deepEqual(mm.multiTargets(), []);
  assert.equal(mm.isMultiMode(), false);

  mm.setCompareMode(true);
  mm.toggleTarget(opus);
  mm.setCompareMode(false);
  assert.deepEqual(mm.multiTargets(), []);
  assert.equal(mm.isMultiMode(), false);
});

test("multi-model is offered only for a fresh draft in a worktree-capable project", () => {
  reset();
  const host = { curProj: "/repo", isHome: () => false };
  mm.setMultiHost(host);
  mm.registerTreeProbe((proj) => proj === "/repo");
  assert.equal(mm.canMultiModel(undefined), true);
  assert.equal(mm.canMultiModel({ started: false }), true);
  assert.equal(mm.canMultiModel({ started: true }), false);
  assert.equal(mm.canMultiModel(undefined, { chatId: "a-1" }), false);
  host.curProj = "/home-machine~";
  host.isHome = (key) => key.endsWith("~");
  assert.equal(mm.canMultiModel(undefined), false);
  host.curProj = "/no-tree";
  host.isHome = () => false;
  mm.registerTreeProbe((proj) => proj === "/repo");
  assert.equal(mm.canMultiModel(undefined), false);
  // No project / no host means no compare mode.
  mm.setMultiHost({});
  assert.equal(mm.canMultiModel(undefined), false);
});

test("multi targets clear on a project change or when opening a started chat", () => {
  reset();
  mm.syncMultiDraft("/repo-a", false);
  mm.toggleTarget(opus, deepseek);
  assert.equal(mm.multiTargets().length, 2);
  mm.syncMultiDraft("/repo-a", false);
  assert.equal(mm.multiTargets().length, 2, "same draft keeps its picks");
  mm.syncMultiDraft("/repo-b", false);
  assert.deepEqual(mm.multiTargets(), []);
  assert.equal(mm.compareMode(), false);

  mm.syncMultiDraft("/repo-b", false);
  mm.setCompareMode(true);
  mm.toggleTarget(opus);
  mm.syncMultiDraft("/repo-b", true);
  assert.deepEqual(mm.multiTargets(), []);
  assert.equal(mm.compareMode(), false);
});
