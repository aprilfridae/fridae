import { test } from "node:test";
import assert from "node:assert/strict";
import { ALL_PROJECTS } from "../src/sidebar/scope.ts";
import { newChatBehavior, resolveActiveScope, type ProjectGroup } from "../src/sidebar/ProjectBar.tsx";

const group = (key: string, path: string): ProjectGroup => ({
  key,
  name: key,
  primary: { path, name: key },
  paths: [path],
  badge: { kind: "letter", text: key[0]?.toUpperCase() || "P", bg: "#000", fg: "#fff" },
  where: "",
});

test("newChatBehavior skips project picker when inside a project", () => {
  const g = group("fridae", "/projects/fridae");
  assert.equal(newChatBehavior(2, g, false), "direct");
  assert.equal(newChatBehavior(2, g, true), "direct");
});

test("newChatBehavior shows project picker only in All projects view", () => {
  const groups = [group("fridae", "/projects/fridae"), group("music", "/projects/music")];
  const allScope = resolveActiveScope(ALL_PROJECTS, groups, "/projects/fridae");
  assert.equal(allScope, ALL_PROJECTS);
  assert.equal(newChatBehavior(groups.length, null, false), "picker");
  assert.equal(newChatBehavior(groups.length, null, true), "direct");
});

test("newChatBehavior starts new project flow when no projects exist", () => {
  assert.equal(newChatBehavior(0, null, false), "new-project");
  assert.equal(newChatBehavior(0, null, true), "new-project");
});
