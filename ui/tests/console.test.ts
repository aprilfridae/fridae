import { test } from "node:test";
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { accounts } from "../src/console/accounts";
import { book, find } from "../src/console/book";
import type { Routine, Work } from "../src/console/data";
import { askedAt, toChat } from "../src/console/leave";
import { makeLink, sha256 } from "../src/console/loginLink";
import { logText } from "../src/console/Logs";
import { updateWords } from "../src/console/Updates";
import { failed, routineWords, runsFor, stopWords, workWords } from "../src/console/words";
import { ALL_AIS } from "../src/providerSetup";
import { catalog } from "../src/settings/catalog";
import { searchSettings } from "../src/settings/search";
import { openBook, resolvePage, showPage, thePages } from "../src/settings/state";
import { store } from "../src/store";

const pages = book.nav.flatMap((g) => g.pages);

test("the server's page lists what manages it, plugins and the Marketplace among them, and every page is drawn", async () => {
  (globalThis as any).MutationObserver ||= class { observe() {} };
  Object.assign(document.body.classList, { add() {}, remove() {}, toggle() {} });
  const [{ views }, { VIEWS }] = await Promise.all([import("../src/console/views"), import("../src/settings/Settings")]);
  assert.deepEqual(pages.map((p) => p.id), ["server", "updates", "logs", "cleanup", "ais", "bots", "apps", "github", "plugins", ...catalog.map((p) => p.id), "computers", "access", "appearance"]);
  for (const p of pages) { assert.ok(views[p.id], p.id); assert.ok(p.icon && p.name, p.id); }
  // the same component as in Settings, not a copy
  for (const id of ["cleanup", "ais", "apps", "plugins", "appearance", ...catalog.map((p) => p.id)]) assert.equal(views[id], VIEWS[id], id);
});

test("its search finds what is on it, where it is, and nothing that is not", () => {
  const at = (q: string) => find(q).map((h) => h.page + "#" + h.target);
  assert.ok(at("restart").includes("server#cn-running"));
  assert.ok(at("journal").includes("logs#cn-log"));
  assert.ok(at("cron").includes("bots#cn-routines"));
  assert.ok(at("marketplace").includes("plugins#plugin-catalog"));
  assert.ok(at("docker").some((x) => x.startsWith("cleanup#")));
  assert.ok(at("github").includes("github#set-github"), String(at("github")));
  assert.ok(at("bots").every((x) => !x.startsWith("computers#")), String(at("bots")));
  const here = new Set(pages.map((p) => p.id));
  for (const q of ["a", "e", "s", "chat", "memory", "skills", "import", "workspace"]) for (const h of find(q)) assert.ok(here.has(h.page), `${q}: ${h.page}`);
  assert.equal(find("jujutsu").length, 0);
  // the app's own search still knows neither the server's pages nor their names
  assert.ok(!searchSettings("restart").some((h) => h.page === "server"));
});

test("what Settings' parts call a page leads to it here, and the app's own pages open in the app", () => {
  const left: string[] = [];
  const was = globalThis.location;
  (globalThis as any).location = { ...was, assign: (to: string) => left.push(to) };
  const kept: Record<string, string> = {};
  const session = globalThis.sessionStorage;
  (globalThis as any).sessionStorage = { getItem: (k: string) => kept[k] ?? null, setItem: (k: string, v: string) => { kept[k] = v; }, removeItem: (k: string) => { delete kept[k]; } };
  try {
    openBook(book);
    assert.equal(thePages().length, pages.length);
    assert.deepEqual(["remote", "github", "bots", "images", "tools"].map(resolvePage), ["computers", "github", "bots", "ais", "roblox"]);
    showPage("remote");
    assert.equal(store.get().settings.page, "computers");
    showPage("workspaces");
    assert.equal(store.get().settings.page, "computers", "it stays where it was");
    assert.deepEqual(left, ["/chat"]);
    assert.deepEqual(askedAt(), { settings: "workspaces" });
    assert.equal(askedAt(), null, "asked for once");
    toChat({ chat: "c1" }); toChat();
    assert.equal(askedAt(), null, "the last press counts");
  } finally { (globalThis as any).location = was; (globalThis as any).sessionStorage = session; }
});

test("what a restart stops is said by name, and how long it runs in words", () => {
  const work: Work[] = [{ kind: "chat", name: "Fix the chart" }, { kind: "chat", name: "" }, { kind: "script", name: "dev" }];
  assert.equal(workWords(work), "2 chats and 1 script");
  assert.equal(workWords(work.slice(2)), "1 script");
  assert.equal(workWords([]), "");
  assert.equal(stopWords(work), "“Fix the chart”, “Untitled” and “dev”");
  assert.equal(stopWords(work, 1), "“Fix the chart” and 2 more");
  assert.deepEqual([20, 61, 7300, 90000, 6.4 * 86400].map(runsFor), ["less than a minute", "1 minute", "2 hours", "1 day", "6 days"]);
});

test("a routine says whose it is, when it runs and how it went", () => {
  const now = new Date(2026, 11, 30, 12, 0).getTime() / 1000;
  const r: Routine = { id: "a", name: "Mail", enabled: true, schedule: "Every day at 08:00", project: "Upkeep", last: now - 3600, next: now + 7200, status: "ok", error: null, gave_up: false, running: false, availability: null };
  assert.match(routineWords(r, now), /^Upkeep · Every day at 08:00 · last ran .+ · next .+$/);
  assert.equal(failed(r), false);
  const bad = { ...r, status: "error", error: "no connection\nstack" };
  assert.ok(failed(bad) && routineWords(bad, now).includes("last run failed: no connection ·"));
  assert.ok(routineWords({ ...bad, gave_up: true, enabled: false }, now).endsWith("stopped after failing: no connection · off"));
  assert.equal(routineWords({ ...bad, running: true, project: null }, now), "Every day at 08:00 · running now");
  for (const status of ["skipped", "stopped", "quota_hold", null]) assert.equal(failed({ ...r, status }), false, String(status));
});

test("the overview counts sign-ins as the AIs page does", () => {
  const signed = { offered: true, state: "in", who: "a@example.com", login: {} };
  const a = { installed: { claude: true, chatgpt: true, gemini: true, opencode: true }, sign_in: { claude: { offered: true, state: "out", login: {} }, chatgpt: signed, gemini: { ...signed, expired: true } }, opencode: { signed_in: [], login: {} } };
  const list = accounts(a, ALL_AIS);
  assert.deepEqual(list.map((x) => [x.id, x.ok, x.needs]), [["claude", false, true], ["gemini", false, true], ["chatgpt", true, false], ["opencode", false, false]]);
  assert.match(list[1].title, /has run out/);
  assert.equal(accounts({ ...a, sign_in: { ...a.sign_in, claude: { offered: true, state: "out", login: { state: "waiting" } } } }, ALL_AIS)[0].waiting, true);
  assert.deepEqual(accounts(undefined, ALL_AIS), []);
});

test("a newer version is told, never offered to install", () => {
  for (const status of ["available", "ready", "unavailable"]) {
    const said = updateWords({ status, latest: "9.1.0", can_install: true }, "3.0.41");
    assert.ok(said.newer && said.short === "9.1.0 is out" && said.long.includes("can't install it by itself"), status);
  }
  assert.equal(updateWords({ status: "current" }, "3.0.41").newer, false);
  assert.equal(updateWords(undefined, "3.0.41").short, "3.0.41");
  assert.match(updateWords({ status: "error", error: "offline" }, "").long, /offline/);
});

test("a sign-in link is made here and only its digest is sent, also over plain http", async () => {
  for (const text of ["", "abc", "x".repeat(55), "x".repeat(56), "x".repeat(64), "ä€😀".repeat(40)]) assert.equal(sha256(text), createHash("sha256").update(text).digest("hex"));
  const sent: any[] = [], was = globalThis.fetch;
  (globalThis as any).fetch = async (url: string, o: any) => { sent.push([url, o.body]); return { status: 200, json: async () => ({ ok: true, minutes: 5 }) }; };
  try {
    const r: any = await makeLink("http://192.0.2.10:47528"), secret = r.link.split("#")[1];
    assert.match(r.link, /^http:\/\/192\.0\.2\.10:47528\/web-login#[0-9a-f]{64}$/);
    assert.equal(r.minutes, 5);
    assert.deepEqual(sent, [["/api/web-grant", JSON.stringify({ digest: createHash("sha256").update(secret).digest("hex") })]]);
    assert.notEqual(((await makeLink("http://192.0.2.10:47528")) as any).link, r.link);
    (globalThis as any).fetch = async () => ({ status: 200, json: async () => ({ ok: false, error: "Too many." }) });
    assert.deepEqual(await makeLink("x"), { error: "Too many." });
  } finally { globalThis.fetch = was; }
});

test("the copied log has each line's time", () => {
  const text = logText([{ at: 1767000000, level: "", text: "started" }, { at: null, level: "error", text: "broke" }]);
  assert.match(text, /^.*\d\d:\d\d:\d\d {2}started\nbroke$/);
});
