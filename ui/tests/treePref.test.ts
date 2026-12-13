import { test } from "node:test";
import assert from "node:assert/strict";
import * as choice from "../src/chat/treePref.ts";

test("new project chats default to a worktree, including on another computer", () => {
  assert.equal(choice.wantsTree("/studio"), true);
  assert.equal(choice.wantsTree("mac~/studio"), true);
  assert.equal(choice.wantsTree(""), false);
});

test("Project folder only changes this draft, even for two chats in the same project", () => {
  choice.setTreePref("/studio", false);
  assert.equal(choice.wantsTree("/studio"), false);
  assert.equal(choice.wantsTree("mac~/studio"), true);
  choice.startTreeDraft();
  assert.equal(choice.wantsTree("/studio"), true);
  choice.setTreePref("/studio", false);
  choice.setTreePref("/studio", true);
  assert.equal(choice.wantsTree("/studio"), true);
});
