import test from "node:test";
import assert from "node:assert/strict";
import { isPage } from "../src/project/kind";

test("the retired all view cannot displace the active project on restore", () => {
  assert.equal(isPage("all"), false);
  assert.equal(isPage("newproj"), true);
  assert.equal(isPage("chat"), false);
});
