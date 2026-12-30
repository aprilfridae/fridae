import { test } from "node:test";
import assert from "node:assert/strict";
import { fmtBytes } from "../src/settings/Cleanup";
import { searchSettings } from "../src/settings/search";
import { NAV, PAGES } from "../src/settings/nav";

test("fmtBytes formats byte sizes cleanly", () => {
  assert.equal(fmtBytes(0), "0 B");
  assert.equal(fmtBytes(-5), "0 B");
  assert.equal(fmtBytes(512), "512 B");
  assert.equal(fmtBytes(1024), "1.00 KB");
  assert.equal(fmtBytes(15 * 1024 * 1024), "15.0 MB");
  assert.equal(fmtBytes(250 * 1024 * 1024), "250 MB");
  assert.equal(fmtBytes(5 * 1024 * 1024 * 1024), "5.00 GB");
});

test("Cleanup page is registered under Settings > System and searchable", () => {
  const sys = NAV.find((g) => g.title === "System");
  assert.ok(sys, "System nav group exists");
  assert.ok(sys.pages.some((p) => p.id === "cleanup" && p.name === "Cleanup"), "Cleanup sits under System");
  assert.ok(PAGES.some((p) => p.id === "cleanup"), "Cleanup is in PAGES");

  const hits = searchSettings("cleanup");
  assert.ok(hits.some((h) => h.page === "cleanup"), "searching 'cleanup' finds the Cleanup page");

  const wtHits = searchSettings("worktrees");
  assert.ok(wtHits.some((h) => h.page === "cleanup" && h.target === "set-cleanup-optin"));

  const dockerHits = searchSettings("docker");
  assert.ok(dockerHits.some((h) => h.page === "cleanup"));
});
