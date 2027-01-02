// The Jobs menu in a Bot's message box, in the real built page (ui/) against a small server of made-up jobs that keeps
// their state, pushes changes and can refuse: the morph, the keyboard, a draft, every action, on a desktop and a phone.
//
//   PLAYWRIGHT=/path/to/playwright-core [CHROME=/path/to/chrome] [ENGINE=webkit] [ONLY=desktop,phone,small,still] [SHOT_DIR=/tmp/shots] node ui/tests/jobs.browser.mjs
import { createRequire } from "node:module";
import assert from "node:assert/strict";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url), UI = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const pw = require(process.env.PLAYWRIGHT || "playwright-core"), SHOTS = process.env.SHOT_DIR || "", ENGINE = process.env.ENGINE || "chromium";
if (SHOTS) fs.mkdirSync(SHOTS, { recursive: true });

/* ---- the server ---- */
const BOT = "c1000", P = "/srv/Tidewater", now = () => Date.now() / 1000;
const JOBS = [
  ["tides", "working", "Import the new tide tables", "", "claude"],
  ["wrap", "failed", "Fix timetable wrapping on phones", "The screenshot check failed at 390 px: the harbour names still wrap onto a second line and push the times out of their column.", "chatgpt"],
  ["mail", "failed", "Send ferry alerts by email", "The mail sign-in has expired.", "claude"],
  ["map", "failed", "Update the harbour map", "Merge conflict in layers.ts.", "gemini"],
  ["welsh", "failed", "Translate opening hours into Welsh", "No reply for 20 minutes.", "opencode"],
];
export async function serve() {
  const jobs = JOBS.map(([id, state, title, note], i) => ({ id, state, title, note, chat: "c200" + i, after: [], at: now() - 720 + i, checked: false }));
  const s = { jobs, sent: [], refuse: "", streams: new Set(), events: [], asks: [], others: [], acts: true };
  const put = (e) => { const ev = { id: s.events.length + 1, ...e }; s.events.push(ev); for (const r of s.streams) r.write(`data: ${JSON.stringify({ boot: "b", events: [ev] })}\n\n`); };
  const project = { kind: "project", exists: true, git: true, name: "Tidewater", path: P, projectId: "p1", box: "program", added: now() - 9e4 };
  const chat = (agent, ai, name, rows, busy) => {
    s.events.push(...[{ agent, kind: "agent_new", ai, name, persistent: false, restored: true }, { agent, ...project }, ...rows.flatMap(([you, bot]) => [{ agent, kind: "user", text: you, att: [], files: [], images: [], voice: [], from: "you", until: 0 }, ...(bot ? [{ agent, kind: "text", text: bot }, { agent, kind: "done" }] : [])])].map((e, i) => ({ id: s.events.length + 1 + i, ...e })));
  };
  chat(BOT, "claude", "Tidewater Bot", [["Which pages still show the winter times?", "Three: the harbour timetable, the ferry page and the opening hours. All of them read the old tide file."], ["Get the harbour site ready for the spring timetable. Split it up however you like.", "I split it into five jobs. The tide import is nearly through its tests.\n\nFour others stopped. Two can simply run again: the map hit a merge conflict, and the Welsh pages timed out. The email alerts need a fresh sign-in first, and the phone timetable still wraps long harbour names."]]);
  JOBS.forEach(([, state, title, , ai], i) => chat("c200" + i, ai, title, [[title + ".", state === "working" ? "" : "I stopped here."]]));
  const manager = () => ({ project: P, id: "", on: true, by: "openmausbot", chat: BOT, name: "Tidewater Bot", ready: true, used: true, made: true, there: false, acts: s.acts, bot: { name: "Tidewater Bot", state: "ready" }, status: "", limits: {}, jobs: s.jobs, asks: s.asks });
  s.push = () => put({ kind: "manager", project: P, manager: manager() });
  const GET = {
    status: () => ({ version: "3.0.41", web_mode: false, agent: true, first_run: false, polls: 1, prompt_suggestions: false, plugin: {}, ai: { default: "claude", installed: { claude: true, gemini: true, chatgpt: true, opencode: true, cursor: false }, offered: ["claude", "gemini", "chatgpt", "opencode"], install: { can: [], done: {}, waiting: [] }, sign_in: {}, opencode: { known: true, checked: true, signed_in: ["a"], login: {} }, accounts: {}, models: {} }, update: { status: "current" }, ui_sync: {}, limits: {}, remote_asks: [], official_plugins: { ok: true, installs: {}, options: {}, preferences: {}, sdk: 1, revision: 1 } }),
    projects: () => ({ projects: [{ name: "Tidewater", path: P, kind: "plain" }, { name: "Upkeep", path: "/srv/Upkeep", kind: "plain" }], default_parent: "/srv", git: true }),
    manager: () => ({ ok: true, due: [], managers: [manager(), ...s.others] }), events: () => ({ boot: "b", events: s.events }),
    "remote/machines": () => ({ machines: [], this: { id: "h", name: "home-server" } }), "remote/host": () => ({ on: true, devices: [] }), history: () => ({ chats: [], deleted: [] }), reviews: () => ({ reviews: [] }), bots: () => ({ ok: true, services: [] }),
  };
  const TYPE = { html: "text/html", js: "text/javascript", css: "text/css", png: "image/png", woff2: "font/woff2", ico: "image/x-icon" };
  const server = http.createServer(async (q, r) => {
    const u = new URL(q.url, "http://x"), json = (v) => { r.writeHead(200, { "content-type": "application/json" }); r.end(JSON.stringify(v)); };
    if (u.pathname === "/api/events/stream") { r.writeHead(200, { "content-type": "text/event-stream" }); r.write(": hi\n\n"); s.streams.add(r); q.on("close", () => s.streams.delete(r)); for (const e of s.events.filter((e) => e.id > +u.searchParams.get("after"))) r.write(`data: ${JSON.stringify({ boot: "b", events: [e] })}\n\n`); return; }
    if (u.pathname.startsWith("/api/")) {
      const name = u.pathname.slice(5);
      if (q.method !== "POST") return json(GET[name]?.() ?? { ok: true });
      let text = ""; for await (const c of q) text += c;
      const b = text ? JSON.parse(text) : {};
      if (name !== "manager") return json(GET[name]?.() ?? { ok: true });
      s.sent.push(b);
      if (b.action !== "job") return json({ ok: true, manager: manager() });
      const j = s.jobs.find((x) => x.id === b.id);
      if (s.refuse || !j) return json({ ok: false, error: s.refuse || "That job is not there." });
      if (b.state === "drop") s.jobs = s.jobs.filter((x) => x !== j);
      else Object.assign(j, b.state === "stop" ? { state: "stopped", note: "You stopped it." } : { state: "working", note: "", at: now() });
      return json({ ok: true, manager: manager() });
    }
    const f = path.join(UI, u.pathname === "/" || u.pathname === "/chat" ? "index.html" : u.pathname);
    if (!f.startsWith(UI) || !fs.existsSync(f) || !fs.statSync(f).isFile()) { r.writeHead(404); return r.end(); }
    r.writeHead(200, { "content-type": TYPE[f.split(".").pop()] || "application/octet-stream" }); fs.createReadStream(f).pipe(r);
  });
  await new Promise((ok) => server.listen(0, "127.0.0.1", ok));
  return Object.assign(s, { url: `http://127.0.0.1:${server.address().port}`, close: () => { server.closeAllConnections(); server.close(); } });
}

/* ---- the page ---- */
const browser = await pw[ENGINE].launch({ ...(process.env.CHROME ? { executablePath: process.env.CHROME } : {}), args: ENGINE === "chromium" ? ["--no-sandbox"] : [] });
const DRAFT = "Also check the harbour names on a small screen before you";
async function open(size, more = {}) {
  const s = await serve(), c = await browser.newContext({ viewport: size, deviceScaleFactor: 2, colorScheme: "dark", ...more }), g = await c.newPage(), errors = [];
  g.setDefaultTimeout(8000); g.on("pageerror", (e) => errors.push(e.message));
  await g.addInitScript((chat) => { sessionStorage.setItem("fridae_open_at", JSON.stringify({ chat })); localStorage.setItem("manager-jobs", "open"); }, BOT);
  await g.goto(s.url + "/chat", { waitUntil: "domcontentloaded" });
  await g.waitForSelector(".composer .mg-jobs"); await g.waitForTimeout(ENGINE === "webkit" ? 2500 : 900);
  return { s, g, errors, end: async () => { await c.close(); s.close(); } };
}
/** Where the line is between shut (0) and open (1), and that nothing moves any more. */
const at = (g) => g.evaluate(() => +(document.querySelector(".composer").style.getPropertyValue("--jobs") || 0));
const rest = (g, p) => g.waitForFunction((p) => { const j = document.querySelector(".mg-jobs"), now = [j.offsetHeight, document.querySelector(".composer").style.getPropertyValue("--jobs") || 0].join(), same = window.__was === now ? (window.__same = (window.__same || 0) + 1) : (window.__same = 0); window.__was = now; return same > 6 && (p === undefined || +now.split(",")[1] === p); }, p, { polling: 30 });
const sum = (g) => g.locator(".mg-sum").textContent();
const row = (id) => `[data-job$=":${id}"]`;
const held = (g) => g.evaluate(() => { const r = (q) => { const b = document.querySelector(q).getBoundingClientRect(); return [b.x, b.y, b.width, b.height].map((n) => Math.round(n * 4) / 4).join(); }, sc = document.getElementById("scroll"); return [r("#box"), r(".c-bar"), r(".c-actions"), sc.scrollTop, getComputedStyle(sc).paddingBottom].join(" | "); });

const SIZES = { desktop: [{ width: 1280, height: 800 }], phone: [{ width: 390, height: 844 }, { hasTouch: true, isMobile: true }], small: [{ width: 360, height: 640 }, { hasTouch: true, isMobile: true }], still: [{ width: 1280, height: 800 }, { reducedMotion: "reduce" }] };
async function check(name, [size, more = {}]) {
  const { s, g, errors, end } = await open(size, more), press = (q) => (more.hasTouch ? g.locator(q).first().tap() : g.locator(q).first().click());
  const shot = (n) => SHOTS && g.screenshot({ path: path.join(SHOTS, `${ENGINE}-${name}-${n}.png`) });
  const ok = (c, what, x = "") => assert.ok(c, `${ENGINE} ${name}: ${what} ${x}`);
  /* the line */
  assert.equal(await sum(g), "1 working · 4 failed");
  ok(await g.evaluate(() => document.querySelectorAll(".composer .mg-jobs").length === 1 && !document.querySelector(".dock > .mg-jobs")), "it is in the message box, and only there");
  ok(await at(g) === 0, "it starts as a line");
  ok(await g.evaluate(() => { const [a, b, c] = [".mg-head b", ".is-working .mg-word", ".is-failed .mg-word"].map((q) => document.querySelector(q).getBoundingClientRect()); return Math.abs(b.left - a.right - 10) < 1.5 && c.left > b.right && Math.abs(b.top + b.height / 2 - a.top - a.height / 2) < 1.5 && Math.abs(b.top - c.top) < 0.6; }), "its words stand on the line");
  await g.fill("#box", DRAFT); for (let same = 0, last = ""; same < 6; ) { await g.waitForTimeout(80); const h = await held(g); same = h === last ? same + 1 : 0; last = h; } // (the conversation makes room for a second line)
  await shot("closed");
  const was = await held(g);
  /* open: nothing else moves, on the way either */
  await g.evaluate(() => { window.__moved = new Set(); const box = document.getElementById("box"), y = box.getBoundingClientRect().y, f = () => { const d = Math.abs(box.getBoundingClientRect().y - y); if (d > 0.6) window.__moved.add(d); window.__watch = requestAnimationFrame(f); }; f(); });
  await press(".mg-head"); await rest(g, 1); await shot("open");
  assert.deepEqual(await g.evaluate(() => [...window.__moved]), [], "the draft stands still while it opens");
  assert.equal(await held(g), was); assert.equal(await g.inputValue("#box"), DRAFT);
  assert.deepEqual(await g.locator(".mg-word").allTextContents(), ["1 working", "4 failed"]);
  ok(await g.evaluate(() => { const c = document.querySelector(".composer").getBoundingClientRect(), h = document.querySelector(".chathead").getBoundingClientRect(), sc = document.querySelector(".mg-scroll"); return c.top >= h.bottom && sc.scrollWidth <= sc.clientWidth && document.documentElement.scrollWidth <= innerWidth; }), "it fits under the chat's bar and sticks out nowhere");
  if (more.hasTouch) ok(await g.evaluate(() => [...document.querySelectorAll(".mg-head, .mg-job, .mg-quick")].every((b) => b.offsetHeight >= 44 && b.offsetWidth >= 44)), "every button is big enough for a finger");
  /* a job: what happened, in full, and what can be done */
  await press(row("wrap") + " .mg-job"); await g.waitForTimeout(350); await rest(g, 1); await shot("details");
  ok((await g.locator(row("wrap") + " .mg-in").innerText()).includes("push the times out of their column") === true, "the whole reason is there");
  assert.deepEqual((await g.locator(row("wrap") + " .mg-acts > :not(.icon)").allTextContents()), ["Retry", "Open chat", "Dismiss"]);
  ok(await g.evaluate((q) => { const r = document.querySelector(q).getBoundingClientRect(), j = document.querySelector(".mg-jobs").getBoundingClientRect(); return r.bottom <= j.bottom + 1 && r.top >= j.top; }, row("wrap")), "the opened job is in sight");
  await press(row("wrap") + " .mg-acts .first"); await g.waitForFunction(() => document.querySelector(".mg-sum").textContent === "2 working · 3 failed"); await rest(g, 1); await shot("retried");
  assert.deepEqual(s.sent.at(-1), { action: "job", id: "wrap", state: "retry", project: P });
  ok((await g.locator(".mg-note").innerText()).includes("Retrying “Fix timetable"), "it says so");
  await press(".mg-note button"); await g.waitForFunction(() => /1 stopped/.test(document.querySelector(".mg-sum").textContent)); await rest(g, 1);
  assert.equal(s.sent.at(-1).state, "stop"); assert.equal(await sum(g), "1 working · 3 failed · 1 stopped");
  await press(row("wrap") + " .mg-quick"); await g.waitForFunction(() => document.querySelector(".mg-sum").textContent === "2 working · 3 failed"); await rest(g, 1);
  /* dismissed: had back, then not */
  await press(row("map") + " .mg-job"); await g.waitForTimeout(350); await press(row("map") + " .mg-acts .quiet"); await rest(g, 1);
  assert.equal(await sum(g), "2 working · 2 failed"); await press(".mg-note button"); await rest(g, 1); assert.equal(await sum(g), "2 working · 3 failed");
  ok(!s.sent.some((b) => b.state === "drop"), "the server was not told of what was undone");
  await press(row("map") + " .mg-job"); await g.waitForTimeout(350); await press(row("map") + " .mg-acts .quiet"); await rest(g, 1);
  /* what the server says counts: a change, a refusal, all at once */
  Object.assign(s.jobs.find((j) => j.id === "tides"), { state: "needs", note: "Which harbour comes first?" }); s.push();
  await g.waitForFunction(() => document.querySelector(".mg-sum").textContent.startsWith("1 needs you · 1 working")); await rest(g, 1);
  assert.equal(await g.locator(".mg-word").first().textContent(), "1 needs you");
  s.refuse = "Request worker attempt limit reached."; const before = await sum(g);
  await press(row("mail") + " .mg-quick"); await g.waitForFunction(() => document.body.innerText.includes("attempt limit reached")); assert.equal(await sum(g), before, "a refused one stays as it is"); s.refuse = "";
  if (await at(g) !== 1) { await press(".mg-head"); } await rest(g, 1);
  await press(".mg-all"); await g.waitForFunction(() => !/failed/.test(document.querySelector(".mg-sum").textContent)); await rest(g, 1);
  assert.deepEqual(s.sent.slice(-2).map((b) => [b.id, b.state]), [["mail", "retry"], ["welsh", "retry"]]);
  await g.waitForTimeout(Math.max(0, 200)); for (let i = 0; i < 80 && !s.sent.some((b) => b.state === "drop"); i++) await g.waitForTimeout(100);
  assert.deepEqual(s.sent.filter((b) => b.state === "drop").map((b) => b.id), ["map"]);
  /* shut, and the line has its words back */
  await rest(g); await press(".mg-head"); await rest(g, 0); assert.equal(await sum(g), "1 needs you · 3 working"); assert.equal(await held(g), was); assert.equal(await g.inputValue("#box"), DRAFT);
  if (name !== "still") {
    /* turned round midway, and pulled by hand */
    const turned = await g.evaluate(() => new Promise((done) => { const bar = document.querySelector(".mg-head"), box = document.querySelector(".composer"); bar.click(); const f = () => { const p = +(box.style.getPropertyValue("--jobs") || 0); if (p > 0.4) { bar.click(); done(p); } else requestAnimationFrame(f); }; f(); }));
    ok(turned < 1, "turned round midway", turned); await rest(g, 0);
    const b = await g.locator(".mg-head").boundingBox(), x = b.x + 120, y = b.y + 18;
    await g.mouse.move(x, y); await g.mouse.down(); await g.mouse.move(x, y - 8); await g.mouse.move(x, y - 90, { steps: 5 }); await g.waitForTimeout(150);
    const p = await at(g); ok(p > 0.1 && p < 0.7, "it follows the hand", p); await shot("pulled"); assert.equal(await at(g), p, "and stays there");
    await g.mouse.move(x, y - 260, { steps: 4 }); await g.waitForTimeout(150); await g.mouse.up(); await rest(g, 1);
    const top = await g.locator(".mg-head").boundingBox(); await g.mouse.move(x, top.y + 18); await g.mouse.down(); await g.mouse.move(x, top.y + 300, { steps: 8 }); await g.mouse.up(); await rest(g, 0);
  } else ok(await g.evaluate(() => { document.querySelector(".mg-head").click(); return new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(document.querySelector(".composer").style.getPropertyValue("--jobs"))))); }) === "1.000", "without motion it is open at once"), await press(".mg-head"), await rest(g, 0);
  /* the keyboard */
  await g.focus("#box"); await g.keyboard.press("Alt+KeyJ"); await rest(g, 1);
  const on = () => g.evaluate(() => document.activeElement.closest("[data-job]")?.dataset.job.split(":").pop() || document.activeElement.className);
  const seen = []; for (let i = 0; i < 5; i++) { await g.keyboard.press("ArrowDown"); seen.push(await on()); } assert.deepEqual(seen, ["tides", "wrap", "mail", "welsh", "welsh"]);
  await g.keyboard.press("Enter"); await g.waitForTimeout(300); ok(await g.locator(row("welsh") + ".open").count() === 1, "Enter opens a job");
  await g.keyboard.press("Escape"); ok(await g.locator(".mg-row.open").count() === 0 && await on() === "welsh" && await at(g) === 1, "Escape shuts the job first");
  await g.keyboard.press("Escape"); await rest(g, 0); assert.equal(await on(), "mg-head");
  await g.keyboard.press("Tab"); ok(!(await g.evaluate(() => !!document.activeElement.closest(".mg-list, .mg-note"))), "shut, its jobs can't be reached");
  /* writing goes on while it is open; a list of the message box and a press beside it put it away */
  await press(".mg-head"); await rest(g, 1); await g.focus("#box"); await g.keyboard.press("End"); await g.keyboard.type(" publish"); assert.equal(await g.inputValue("#box"), DRAFT + " publish"); ok(await at(g) === 1, "still open");
  await press("#add"); await rest(g, 0); ok(await g.locator("#add-menu").isVisible(), "the other menu has the room"); await g.keyboard.press("Escape"); await g.waitForTimeout(300);
  await press(".mg-head"); await rest(g, 1); await g.mouse.click(size.width - 30, 90); await rest(g, 0);
  /* its chat, and back: the draft is the Bot's still */
  await press(".mg-head"); await rest(g, 1); await press(row("mail") + " .mg-job"); await g.waitForTimeout(350); await press(row("mail") + " .mg-acts button:text('Open chat')"); await g.waitForFunction(() => !document.querySelector(".mg-jobs"));
  await g.waitForTimeout(500); await shot("chat"); await g.waitForFunction(() => document.getElementById("scroll").innerText.includes("I stopped here.")); ok(await g.evaluate(() => !document.querySelector(".composer").style.marginTop), "and its message box is as it was");
  assert.deepEqual(errors, []);
  await end(); console.log(`ok ${ENGINE} ${name}`);
}
/* What only some Bots have: a question, one that waits, one the Bot does itself, one on a sleeping computer, other projects. */
async function rare() {
  const { s, g, errors, end } = await open(...SIZES.desktop), card = { job: "tides", chat: "c2000", kind: "question", card: "q1", question: "Which harbour comes first?", options: [{ label: "Barmouth" }, { label: "Porthmadog" }], other: true, in: 0, title: "Import the new tide tables" };
  s.jobs = [{ ...s.jobs[0], state: "needs" }, { ...s.jobs[1], id: "own", own: "mail", chat: "" }, { ...s.jobs[2], far: { machine: "m2", name: "Laptop", asleep: true } }, { ...s.jobs[3], state: "waiting", after: ["welsh"], note: "", chat: "" }, s.jobs[4], ...[1, 2, 3, 4].map((i) => ({ id: "d" + i, title: "Done " + i, state: "done", note: "", chat: "", after: [], at: i, checked: true }))];
  s.asks = [card]; s.push();
  await g.waitForSelector(".mg-asks"); await g.locator(".mg-head").click(); await rest(g, 1);
  assert.equal(await sum(g), "1 needs you · 1 waiting · 3 failed");
  for (const id of ["own", "mail"]) { await g.locator(row(id) + " .mg-job").click(); await g.waitForTimeout(300); assert.ok(!/Retry|Stop/.test(await g.locator(row(id) + " .mg-acts").innerText()), id); }
  await g.locator(row("welsh") + " .mg-job").click(); await g.waitForTimeout(300); assert.ok(!/Dismiss/.test(await g.locator(row("welsh") + " .mg-acts").innerText()), "another job waits for it");
  await g.locator(".mg-more").click(); await rest(g, 1); assert.equal(await g.locator(".mg-rest .mg-row").count(), 4); if (SHOTS) await g.screenshot({ path: path.join(SHOTS, `${ENGINE}-rare.png`) });
  await g.locator(row("tides") + " .mg-job").click(); await g.waitForTimeout(300); await g.locator(row("tides") + " .mg-acts .first").click(); await rest(g, 0);
  await g.waitForFunction(() => document.activeElement?.closest(".mg-asks"));
  s.others = [{ project: "/srv/Upkeep", id: "", on: true, by: "openmausbot", chat: "c3000", name: "Upkeep Bot", ready: true, used: true, made: true, acts: true, bot: { name: "Upkeep Bot", state: "ready" }, status: "", jobs: [{ id: "x", title: "Renew the certificate", state: "failed", note: "No answer.", chat: "c3001", after: [], at: 1 }], asks: [] }];
  await g.reload({ waitUntil: "domcontentloaded" }); await g.waitForSelector(".mg-filter", { state: "attached" }); await g.waitForTimeout(700); await g.locator(".mg-head").click(); await rest(g, 1);
  await g.locator(".mg-filter button", { hasText: "Needs attention" }).click(); await rest(g, 1); assert.ok((await g.locator(".mg-list").innerText()).includes("Upkeep · Renew the certificate"));
  await g.locator(".mg-head").click(); await rest(g, 0); assert.equal(await sum(g), "1 needs you · 1 waiting · 3 failed", "the line is about this Bot");
  assert.deepEqual(errors, []); await end(); console.log(`ok ${ENGINE} rare`);
}
const only = (process.env.ONLY || "desktop,phone,small,still,rare").split(",");
let bad = 0;
for (const n of only) try { await (n === "rare" ? rare() : check(n, SIZES[n])); } catch (e) { bad++; console.log(`FAIL ${ENGINE} ${n}: ${e.stack.split("\n").slice(0, 14).join("\n")}`); }
await browser.close(); process.exit(bad ? 1 : 0);
