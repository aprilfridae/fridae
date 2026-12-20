// End-to-end browser test for Fridae's unified Stats panel, dedicated Shorts panel,
// project-only sidebar, Shorts project type, composer Voice/Style morph menus, and
// multi-account Settings -> Connections against a real running Fridae server.
//
// Usage:
//   SHORTS_URL="http://127.0.0.1:<port>/?t=<token>" [SHOT_DIR=/tmp/shots] node ui/tests/shorts.browser.mjs
import { createRequire } from "node:module";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";

const require = createRequire(import.meta.url);
function loadPlaywright() {
  for (const mod of [
    process.env.PLAYWRIGHT,
    "playwright-core",
    "@playwright/test",
  ].filter(Boolean)) {
    try { return require(mod); } catch {}
  }
  throw Error("playwright-core or @playwright/test is required to run shorts.browser.mjs");
}

const { chromium } = loadPlaywright();
const url = process.env.SHORTS_URL || process.env.SHORTS_PREVIEW;
if (!url) throw Error("Set SHORTS_URL to the running Fridae server origin (including ?t=<token>).");
const shotDir = process.env.SHOT_DIR || "";
if (shotDir) fs.mkdirSync(shotDir, { recursive: true });

const exe = process.env.CHROME;

const browser = process.env.CDP_URL
  ? await chromium.connectOverCDP(process.env.CDP_URL)
  : await chromium.launch({
      ...(exe ? { executablePath: exe } : {}),
      args: ["--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage", "--autoplay-policy=no-user-gesture-required"],
    });

const context = await browser.newContext({ viewport: { width: 1376, height: 1020 }, deviceScaleFactor: shotDir ? 2 : 1 });
const page = await context.newPage();
page.setDefaultTimeout(8000);

const errors = [];
const posts = [];
page.on("pageerror", (err) => errors.push(`pageerror: ${err.message}`));
page.on("console", (msg) => {
  if (msg.type() === "error") errors.push(`console.error: ${msg.text()}`);
});
page.on("request", (req) => {
  if (req.method() === "POST" && req.headers()["content-type"]?.includes("application/json")) {
    try { posts.push([new URL(req.url()).pathname, req.postDataJSON()]); } catch {}
  }
});

const wait = (ms) => page.waitForTimeout(ms);
const click = async (sel, ms = 350) => { await page.locator(sel).first().click(); await wait(ms); };
const text = async (sel) => (await page.locator(sel).first().innerText()).replace(/\s+/g, " ").trim();
const count = (sel) => page.locator(sel).count();
const attr = (sel, name) => page.locator(sel).first().getAttribute(name);
const last = (p) => posts.findLast(([x]) => x === p)?.[1];
const shot = async (name) => {
  if (!shotDir) return;
  await page.screenshot({ path: path.join(shotDir, `${name}.png`) });
};

try {
  // Retry once on cold tiny_http TaskPool keep-alive burst race (6 parallel modulepreload sockets on 4 idle threads).
  for (let attempt = 1; attempt <= 2; attempt++) {
    try {
      await page.goto(url, { waitUntil: "domcontentloaded", timeout: 10000 });
      break;
    } catch (err) {
      if (attempt === 2) throw err;
      await page.goto("about:blank");
    }
  }
  await page.waitForSelector("#b-use", { timeout: 10000 });
  await wait(900);

  // 1. Sidebar is project-only & dock exposes Stats (#b-use) and Shorts (#b-promos)
  assert.equal(await attr("#b-use", "aria-label"), "Stats");
  assert.deepEqual(await page.$$eval(".foot-seg button", els => els.map(e => e.id)),
    ["b-chat", "b-promos", "b-ov", "b-use", "b-setup"]);
  const sideText = await text("#side");
  assert.ok(!sideText.includes("Studio"), "other projects must not appear in chat sidebar");
  assert.ok(!sideText.includes("Statistics"), "no Statistics nav row in chat sidebar");
  await shot("01-chat-project-sidebar");

  // 2. Composer Voice & Style morph menus in Shorts project
  await page.waitForSelector("#sh-voice");
  await page.waitForSelector("#sh-style");
  await click("#sh-voice", 450);
  const engines = await page.$$eval("#sh-voice-menu .pk-er", (els) => els.map((e) => e.innerText.trim()));
  assert.deepEqual(engines, ["Supertonic 3", "Caramel-2", "ElevenLabs", "No voice"]);
  await shot("02-voice-morph");
  await page.keyboard.press("Escape"); await wait(250);

  await click("#sh-style", 450);
  assert.match(await text("#sh-style-menu .gm-how"), /saved only when you ask/i);
  assert.equal(await count("#sh-style-menu button:has-text('New guide')"), 0, "no manual New guide button");
  await shot("03-style-morph");
  // Rename a seeded guide, delete & restore with Undo against the real Rust backend
  await click('#sh-style-menu .gm-guide >> nth=0 >> .gm-more', 400);
  await click('#sh-style-menu .gm-guide.open .gm-act .pill:has-text("Rename")', 250);
  await page.fill('#sh-style-menu .gm-guide.open input[aria-label="Guide name"]', "Quiet Harbor");
  await click('#sh-style-menu .gm-guide.open .gm-act .pill.main', 500);
  assert.equal(last("/api/shorts/guides")?.action, "update");
  assert.match(await text('#sh-style-menu .gm-guide >> nth=0'), /Quiet Harbor/);
  await click('#sh-style-menu .gm-guide.open .gm-act .pill:has-text("Delete")', 250);
  await click('#sh-style-menu .gm-guide.open .gm-act .pill.danger', 500);
  assert.equal(last("/api/shorts/guides")?.action, "delete");
  await click("#sh-style-menu .gm-gone .linkish", 500);
  assert.equal(last("/api/shorts/guides")?.action, "restore");
  assert.match(await text("#sh-style-menu"), /Quiet Harbor/);
  await page.keyboard.press("Escape"); await wait(250);
  console.log("PASS project-only sidebar and composer Voice/Style menus");

  // 3. New Project › Shorts option (git off by default, no redundant shorts toggle)
  await click("#t3-proj-btn", 450);
  await click("#t3-add-proj", 600);
  const kinds = await page.$$eval("#np-kind .wg-tab", (els) => els.map((e) => e.innerText.trim()));
  assert.deepEqual(kinds, ["Project", "Roblox game", "Shorts"]);
  await click('#np-kind [data-k="shorts"]', 350);
  assert.equal(await attr("#np-git", "aria-checked"), "false");
  assert.equal(await count("#np-shorts"), 0);
  await shot("04-new-project-shorts");
  await page.fill("#np-name", "Harbor Clips");
  await click("#np-create", 900);
  assert.equal(last("/api/project")?.shorts, true);
  assert.equal(last("/api/project")?.git, false);
  await wait(400);
  assert.equal(await count("#sh-voice"), 1);
  assert.equal(await count("#sh-style"), 1);
  console.log("PASS New Project > Shorts creation");

  // 4. Settings > Connections multi-account CRUD (add, remove + undo)
  await click("#b-setup", 600);
  await click('[data-s="connections"]', 600);
  assert.equal(await count("#set-publishing .pub-plat"), 3);
  const youtube = "#set-publishing .pub-plat:first-child";
  if (await count(youtube + " .pub-handle")) {
    await click(youtube + " .pub-handle >> nth=0", 400);
    await click('button[aria-label="Add another YouTube account"]', 400);
  } else {
    assert.deepEqual(await page.locator(youtube + " .pill").allTextContents(), ["Add account"]);
    await click('button[aria-label="Add YouTube account"]', 400);
  }
  const ytForm = "#set-publishing .pub-plat:nth-of-type(1) .pub-creds";
  await page.fill(`${ytForm} input[aria-label="YouTube handle"]`, "second.channel");
  await page.fill(`${ytForm} input[aria-label="YouTube access token"]`, "ya29.test-token-2");
  await click(`${ytForm} .pill.main`, 600);
  assert.equal(last("/api/shorts/connections")?.action, "add");
  assert.match(await text("#set-publishing"), /@second\.channel/);
  await shot("05-settings-connections");
  // One action on a linked row, with confirmation and Undo.
  const second = page.locator('#set-publishing .pub-acct:has-text("@second.channel")');
  assert.deepEqual(await second.locator(".pill").allTextContents(), ["Remove"]);
  await click('button[aria-label="Remove @second.channel"]', 300);
  await click('#set-publishing .pub-acct:has-text("@second.channel") .pill.danger', 500);
  assert.equal(last("/api/shorts/connections")?.action, "remove");
  await click("#set-publishing .pub-gone .linkish", 500);
  assert.equal(last("/api/shorts/connections")?.action, "restore");
  assert.match(await text("#set-publishing"), /@second\.channel/);
  console.log("PASS Settings > Connections multi-account CRUD + Undo");

  // 5. Dedicated Shorts panel: schedule to multiple accounts, undo, Posted stats, delete + restore
  await click("#b-promos", 700);
  assert.ok((await count(".sh-tile")) >= 2, "seeded shorts appear in Shorts panel");
  assert.equal(await count("#sh-tabs"), 0);
  await page.emulateMedia({ reducedMotion: "no-preference" });
  // A returning top-row short must pass under the glass bar, even though
  // showModal() places the player above every ordinary stacking context.
  const glass = await page.evaluate(async () => {
    const grid = document.getElementById("promos"), bar = document.getElementById("top");
    const tile = document.querySelector('.sh-tile[data-state="ready"]');
    const cover = tile.querySelector(".sh-cover");
    const original = grid.scrollTop, edge = bar.getBoundingClientRect().bottom;
    grid.scrollTop += cover.getBoundingClientRect().top - edge + 20;
    const position = grid.scrollTop;
    if (cover.getBoundingClientRect().top >= edge) { grid.scrollTop = original; return null; }
    const leaks = [];
    for (const closing of [false, true]) {
      (closing ? document.querySelector(".sh-close") : tile).click();
      await new Promise(resolve => requestAnimationFrame(resolve));
      const dialog = document.querySelector(".sh-focus"), stage = dialog.querySelector(".sh-stage");
      // The closing dialog normally suppresses clicks. Enable hit testing just for this probe.
      dialog.style.pointerEvents = "auto";
      const motions = dialog.getAnimations({subtree:true}).filter(a => a.effect.getTiming().iterations === 1);
      for (const a of motions) { a.pause(); a.currentTime = a.effect.getTiming().duration * (closing ? .94 : .06); }
      const movie = dialog.querySelector(".sh-movie").getBoundingClientRect();
      leaks.push(stage.contains(document.elementFromPoint(movie.left + movie.width / 2, edge - 4)));
      motions.forEach(a => a.finish());
      await new Promise(resolve => requestAnimationFrame(resolve));
    }
    const stable = grid.scrollTop === position;
    grid.scrollTop = original;
    return { leaks, stable };
  });
  if (glass) assert.deepEqual(glass, { leaks: [false, false], stable: true });
  const entrance = await page.evaluate(async () => {
    const tile = document.querySelector('.sh-tile[data-state="ready"]');
    tile.scrollIntoView({ block: "center", behavior: "instant" });
    tile.click();
    await new Promise(resolve => requestAnimationFrame(resolve));
    const dialog = document.querySelector("dialog.sh-focus[open]");
    return dialog.getAnimations({ subtree: true }).map(a => {
      const { duration, delay, easing } = a.effect.getTiming();
      return [duration, delay, easing, a.startTime];
    });
  });
  assert.ok(entrance.length > 1, "the cover and controls animate together");
  assert.ok(entrance.every(a => a[1] === 0), "all parts appear from the first frame");
  assert.ok(new Set(entrance.map(a => JSON.stringify(a))).size <= 1, "cover and controls share one timeline");
  await wait(450);
  // The title never fades and the two faces exchange places without a blank
  // frame. Reversing in the middle must preserve the on-screen movie.
  const handoff = await page.evaluate(async () => {
    const dialog = document.querySelector(".sh-focus");
    const get = s => dialog.querySelector(s);
    const sample = async (selector, fraction) => {
      get(selector).click();
      await new Promise(resolve => requestAnimationFrame(resolve));
      const animations = dialog.getAnimations({ subtree: true }).filter(a => a.effect.getTiming().iterations === 1);
      for (const a of animations) {
        a.pause();
        a.currentTime = a.effect.getTiming().duration * fraction;
      }
      const movie = get(".sh-movie").getBoundingClientRect();
      return {
        title: Number(getComputedStyle(get(".sh-ins-title")).opacity),
        movie: [movie.left, movie.top, movie.width, movie.height],
        form: get(".sh-info").getBoundingClientRect().width,
        overflow: dialog.scrollWidth - dialog.clientWidth,
      };
    };
    const before = await sample(".sh-action", .4);
    const after = await sample(".sh-return", 0);
    for (const a of dialog.getAnimations({ subtree: true })) if (a.playState === "paused") a.finish();
    return { before, after };
  });
  for (const view of [handoff.before, handoff.after]) {
    assert.equal(view.title, 1);
    assert.ok(view.movie[2] > 0 && view.form > 0);
    assert.equal(view.overflow, 0);
  }
  assert.ok(handoff.before.movie.every((n, i) => Math.abs(n - handoff.after.movie[i]) < 2));
  await click(".sh-action", 450);
  assert.equal(await count('.sh-form input[type="url"]'), 0, "no manual video URL field");
  const igAcct = page.locator('.sh-acct:has-text("Instagram") button[role="checkbox"]:not(:disabled)').first();
  const firstAcct = (await igAcct.count()) ? igAcct : page.locator('.sh-acct button[role="checkbox"]:not(:disabled)').first();
  await firstAcct.click(); await wait(250);
  await click(".sh-go .pill.main", 700);
  assert.equal(last("/api/shorts/schedule")?.action, "schedule");
  await shot("06-shorts-panel-scheduled");
  // Undo schedule
  await click(".sh-toast.on .linkish", 600);
  assert.equal(last("/api/shorts/schedule")?.action, "cancel");
  // Check the Posted section
  await click(".sh-close", 500);
  assert.ok((await count('.sh-tile[data-state="posted"]')) >= 1);
  await click('.sh-tile[data-state="posted"] >> nth=0', 450);
  await click(".sh-action", 450);
  assert.deepEqual(await page.$$eval(".sh-stats dt", (els) => els.map((e) => e.innerText.trim())), ["Views", "Likes", "Comments", "Shares", "Engagement", "Posts"]);
  await shot("07-shorts-panel-posted");
  // Delete & restore a Ready short via ... menu
  await click(".sh-close", 500);
  await click('.sh-tile[data-state="ready"] >> nth=0', 450);
  const delId = await attr(".sh-ins", "data-id");
  const beforeCount = await count(".sh-tile");
  await click("#sh-more", 350);
  // A WebKit pointer press can refocus the enclosing dialog before the button click.
  const toggle = await page.locator("#sh-more").boundingBox();
  await page.mouse.move(toggle.x + toggle.width / 2, toggle.y + toggle.height / 2);
  await page.mouse.down();
  await page.evaluate(() => document.querySelector(".sh-focus").focus());
  await page.mouse.up();
  await page.waitForTimeout(400);
  assert.equal(await attr("#sh-more", "aria-expanded"), "false");
  await click("#sh-more", 350);
  await click("#sh-menu .sh-danger", 350);
  await click("#sh-menu .sh-sure .pill.danger", 600);
  assert.deepEqual([last("/api/promo")?.action, last("/api/promo")?.id], ["delete", delId]);
  assert.equal(await count(".sh-tile"), beforeCount - 1);
  await click(".sh-toast.on .linkish", 600);
  assert.equal(last("/api/promo")?.action, "restore");
  assert.equal(await count(".sh-tile"), beforeCount);
  console.log("PASS Shorts panel scheduling, Posted performance, and delete/restore");

  await click(".sh-close", 500);

  // 6. Unified Stats panel: AI usage + All socials + YouTube/Instagram/TikTok
  await click("#b-use", 700);
  assert.equal(await attr("#ud", "aria-label"), "Stats");
  const groups = await page.$$eval("#us-list .st-group h3", (els) => els.map((e) => e.textContent.trim()));
  assert.deepEqual(groups, ["AI usage", "Socials"]);
  await click('#us-list [data-u="social"]', 700);
  const sections = await page.$$eval("#us-body .st-sec-head h2", (els) => els.map((e) => e.textContent.trim()));
  assert.ok(sections.includes("Accounts") && sections.includes("Activity"));
  await click("#us-refresh", 800);
  assert.equal(last("/api/shorts/stats")?.refresh, true);
  assert.match(await text("#us-checked"), /^Checked /);
  await shot("08-stats-all-socials");
  await click('#us-list [data-u="social:youtube"]', 600);
  await shot("09-stats-youtube");
  await click('#us-list [data-u="all"]', 600);
  await shot("10-stats-ai-usage");
  console.log("PASS unified Stats panel (AI usage + Socials)");

  // Overflow & error check
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  assert.equal(overflow, 0, `sideways overflow: ${overflow}px`);
  assert.deepEqual(errors, [], `browser errors: ${errors.join("; ")}`);
  console.log("ALL REAL-SERVER BROWSER CHECKS PASSED");
} finally {
  await context.close();
  await browser.close();
}
