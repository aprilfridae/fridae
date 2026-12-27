import assert from "node:assert/strict";
import test from "node:test";
import { store, type Chat } from "../src/store";
import { countJobs, countShort, countWords, dueLine, dueOf, inOrder, jobNow, managerByChat, managers, moodOf, onManagerEvent, type Due, type Job, type Manager, until, wayTo } from "../src/manager/model";
import { standsOut } from "../src/ui/mainColor";
import { connectorMessage, homeOf, KINDS, kindOf, serviceSays, type Bots, type Service } from "../src/settings/bots";
import { rowsOf, type ThreadCardRow } from "../src/sidebar/model";

const chat = (id: string, more: Partial<Chat> = {}): Chat => ({
  id, name: id, project: "/p/a", own: true, want: false, parent: "", helper: false, started: true, busy: false, now: "", last: "", ai: "claude",
  runsOn: "", expert: "", replay: false, when: 0, xps: [], ...more,
});
const job = (id: string, state: Job["state"], more: Partial<Job> = {}): Job => ({ id, title: "Job " + id, chat: "c-" + id, state, note: "", after: [], at: Number(id.slice(1)) || 0, ...more });
const manager = (jobs: Job[], more: Partial<Manager> = {}): Manager => ({
  key: "/p/a", id: "", role: "", name: "", project: "/p/a", on: true, chat: "c-lead", by: "fridae", at_once: 3, jobs, ready: false, there: false, ...more,
});

test("a job says what its chat is doing now, in the chat's own plain words", () => {
  const j = job("j1", "working");
  assert.deepEqual(jobNow(j, [j], chat("c-j1", { busy: true, doing: "Running the tests", since: 5 })), { state: "working", words: "Running the tests", since: 5 });
  assert.equal(jobNow(j, [j], chat("c-j1", { asking: true, busy: true })).state, "needs", "a question in the chat comes first");
  assert.equal(jobNow(job("j2", "needs", { note: "Stripe or Paddle?" }), []).words, "Stripe or Paddle?");
});

test("a waiting job names what it waits for, and only what is still open", () => {
  const a = job("j1", "working", { title: "Login" }), b = job("j2", "done", { title: "Dark mode" }), c = job("j3", "waiting", { after: ["j1", "j2", "gone"] });
  assert.equal(jobNow(c, [a, b, c]).words, "Starts after Login");
  assert.equal(jobNow({ ...c, after: ["j2"] }, [b, c]).words, "Starts when a chat is free");
});

test("counts: what needs you first, and the short form leaves the rest out", () => {
  const m = manager([job("j1", "working"), job("j2", "working"), job("j3", "needs"), job("j4", "waiting"), job("j5", "done")]);
  const n = countJobs(m, []);
  assert.equal(countWords(n), "1 needs you · 2 working · 1 waiting");
  assert.equal(countShort(n), "1 needs you · 2 working");
  assert.equal(countShort({ needs: 0, working: 0, waiting: 2, done: 1, stopped: 0 }), "2 waiting");
  assert.equal(countWords({ needs: 2, working: 0, waiting: 0, done: 9, stopped: 0 }), "2 need you");
  assert.equal(countWords({ needs: 0, working: 0, waiting: 0, done: 9, stopped: 0 }), "");
});

test("rows go by what matters, and the newest finished one first", () => {
  const m = manager([job("j1", "done"), job("j2", "waiting"), job("j3", "working"), job("j4", "needs"), job("j5", "done")]);
  assert.deepEqual(inOrder(m.jobs, []).map((r) => r.job.id), ["j4", "j3", "j2", "j5", "j1"]);
});

test("an event replaces one project's manager, and one that is off is gone", () => {
  managers.set({});
  store.set({ machines: [{ id: "mac", name: "Mac", addr: "", port: 0, fp: "", online: true }] });
  onManagerEvent({ project: "/p/a", manager: { on: true, by: "s1", ready: true, chat: "c1", jobs: [{ id: "j1", title: "x", state: "working" }] } });
  onManagerEvent({ project: "/p/none", manager: { on: true, chat: "c9", by: "fridae", jobs: [] } });
  onManagerEvent({ project: "/p/gone", manager: { on: true, chat: "c8", by: "s1", ready: false, jobs: [] } });
  assert.deepEqual(Object.keys(managers.get()), ["/p/a"], "without a connected Grok Bot there is no Bot on the page");
  onManagerEvent({ project: "mac~/p/b", manager: { on: true, by: "s1", ready: true, chat: "c2", jobs: [] } });
  assert.equal(managers.get()["/p/a"].jobs[0].note, "");
  assert.equal(managers.get()["mac~/p/b"].chat, "mac~c2", "another computer's chat keeps its computer");
  assert.equal(managerByChat(managers.get(), "c1")?.project, "/p/a");
  assert.equal(managerByChat(managers.get(), ""), null);
  onManagerEvent({ project: "/p/a", manager: { on: false } });
  assert.deepEqual(Object.keys(managers.get()), ["mac~/p/b"]);
  managers.set({});
  store.set({ machines: [] });
});

test("the manager's card is over the chats, and among none of them", () => {
  const s = store.get(), chats = [chat("c-lead", { started: false }), chat("c-j1", { busy: true, doing: "Reading files", since: 1 }), chat("c-other")];
  const rows = (managed: Record<string, Manager>) => rowsOf({ ...s, projects: [{ path: "/p/a", name: "A" }], chats, defaultAi: "claude", scope: "a", managers: managed });
  const with_ = rows({ "/p/a": manager([job("j1", "working")]) }), box = with_[1] as any, first = box.rows[0] as ThreadCardRow;
  assert.deepEqual([with_[0].t, (with_[0] as any).id, box.rows.length], ["sec", "bots", 1]);
  assert.deepEqual([first.t, first.id, first.jobs, first.act], ["card", "c-lead", "1 working", false]);
  const inBoxes = with_.slice(2).flatMap((r) => (r.t === "box" ? r.rows : [])).filter((r) => r.t === "card").map((r) => (r as ThreadCardRow).id);
  assert.ok(inBoxes.includes("c-j1") && inBoxes.includes("c-other") && !inBoxes.includes("c-lead"));
  // a Bot at work on a message itself, with no job open, does not say it has nothing to do
  const bot = manager([], { by: "grok", bot: { name: "A Bot", state: "ready" } } as Partial<Manager>);
  const row = (busy: boolean) => { const r = (rowsOf({ ...s, projects: [{ path: "/p/a", name: "A" }], chats: [chat("c-lead", { busy })], defaultAi: "claude", scope: "a", managers: { "/p/a": bot } })[1] as any).rows[0]; return [r.jobs, r.bot]; };
  assert.deepEqual([row(true), row(false)], [["Working", "busy"], ["Nothing to do", "calm"]]);
  assert.ok(!rows({}).some((r) => (r as any).id === "bots"), "without one nothing stands above the sections");
});

const service: Service = { id: "s1", kind: "grok", name: "Grok Bot", hook: "", hook_key: "", key: true, ready: false, wakes: "hook", sent: 0, heard: 0, looked: 0, error: "", chat: "c9", manages: true, main: "" };
test("how a service stands is said in a line", () => {
  const says = (more: Partial<Service>, now: number) => serviceSays({ ...service, ...more }, now);
  assert.match(says({}, 100).text, /^Waiting to hear/);
  assert.match(says({ ready: true }, 100).text, /not tried yet/);
  assert.equal(says({ ready: true, sent: 90 }, 100).dot, "live");
  assert.match(says({ ready: true, sent: 90 }, 1000).text, /never answered/);
  assert.equal(says({ ready: true, sent: 90, heard: 95 }, 1000).text, "Connected.");
  assert.match(says({ ready: true, wakes: "looks", sent: 90, heard: 5 }, 1000).text, /^Connected\. It looks in by itself/);
  assert.equal(says({ ready: true, heard: 1, error: "No." }, 1).bad, true);
  assert.equal(says({ ready: true, via: "m1", on: "dockert1" }, 1).text, "Connected on dockert1, and used from here.");
});
test("Grok Bot is told all it needs, in a message that fits its link and holds no key", () => {
  const text = kindOf("grok").message(""), more = connectorMessage("https://a-rather-long-name-for-it.example-domain.com/");
  assert.ok(text.length <= 1000 && more.length <= 1000, String(text.length));
  assert.ok(text.includes("webhook") && !text.includes("http"), "it takes no address of the user's");
  assert.ok(more.includes("https://a-rather-long-name-for-it.example-domain.com/bot/mcp ") && more.includes("bearer token"));
  assert.ok(kindOf("grok").steps[0].open!("a b").startsWith("grokbot://app/v1/prompt?text=a%20b"));
  assert.deepEqual(KINDS.map((k) => k.id), ["grok"]);
});
test("a service answers in its own chat while it is connected", () => {
  const all = (more: Partial<Service>): Bots => ({ address: "", door: "", each: true, lead: "s1", services: [{ ...service, ...more }] });
  assert.equal(homeOf(all({ ready: true }), "c9")?.id, "s1");
  for (const [b, c] of [[all({}), "c9"], [all({ ready: true }), "c1"], [all({ ready: true, chat: "" }), ""], [null, "c9"], [false, "c9"]] as const) assert.equal(homeOf(b, c), null);
});
test("a job that waits for its Bot says so", () => {
  const j: Job = { id: "j1", title: "Prices", chat: "c1", state: "working", note: "Waiting for the Bot", after: [], at: 1 };
  assert.equal(jobNow(j, [j]).words, "Waiting for the Bot");
});
test("Bots stand over the chats: the project's first one leads, and among all projects those that need the user", () => {
  const all = { "/p/a": manager([], { chat: "c-a", by: "s1" }), "/p/a+": manager([job("j2", "needs")], { key: "/p/a+", id: "b1", chat: "c-a2", by: "s1" }), "/p/b": manager([job("j1", "needs")], { project: "/p/b", chat: "c-b", by: "s1" }) };
  const s = store.get(), chats = [chat("c-a"), chat("c-a2"), chat("c-b", { project: "/p/b" }), chat("c-other"), chat("c-home", { project: "" })];
  const rows = (scope: string, managers: Record<string, Manager> = all) => rowsOf({ ...s, projects: [{ path: "/p/a", name: "A" }, { path: "/p/b", name: "B" }], chats, defaultAi: "claude", scope, managers, homes: new Set(["c-home"]), bots: true }) as any[];
  const ids = (r: any[]) => [r[0].id, r[0].n, r[0].plus, r[1].rows.map((x: any) => x.id)];
  assert.deepEqual(ids(rows("a")), ["bots", 2, true, ["c-a", "c-a2"]]);
  assert.deepEqual([rows("a")[1].rows[0].bot, rows("a")[1].rows[1].bot], ["calm", "needs"]);
  const every = ids(rows("__all__")); assert.deepEqual([every[1], every[3].slice(0, 2).sort()], [4, ["c-a2", "c-b"]]);
  assert.deepEqual([rows("b", {})[0].id, rows("b", {})[0].n], ["bots", 0], "the + is there also before there is one");
});
test("what the Bot does itself says so in its own words", () => {
  const j = job("j1", "working", { own: "browser", note: "Reading the price page", at: 5 });
  assert.deepEqual(jobNow(j, [j]), { state: "working", words: "Reading the price page", since: 5000 });
});
test("a Bot's face says how it is", () => {
  const face = (jobs: Job[], more: Partial<Manager> = {}) => { const m = manager(jobs, { by: "grok", ...more }); return moodOf(m, countJobs(m, [])); };
  assert.deepEqual([face([]), face([job("j1", "working")]), face([job("j1", "working"), job("j2", "needs")]), face([], { bot: { name: "A Bot", state: "making" } })], ["calm", "busy", "needs", "asleep"]);
});
test("the main colour of a picture is the one that stands out, dark enough for white eyes", () => {
  const px = (n: number, ...c: number[]) => Array.from({ length: n }, () => [...c, 255]).flat();
  assert.equal(standsOut([...px(60, 250, 250, 250), ...px(20, 20, 20, 20), ...px(12, 220, 40, 40)]), "#dc2828", "not the white around it");
  const pale = standsOut(px(50, 255, 240, 120)), light = [1, 3, 5].map((i) => parseInt(pale.slice(i, i + 2), 16));
  assert.ok((0.299 * light[0] + 0.587 * light[1] + 0.114 * light[2]) / 255 < 0.61, pale);
  assert.equal(standsOut([1, 2, 3, 0]), "");
});

const at = (h: number, m = 0, day = 14) => new Date(2026, 11, day, h, m).getTime() / 1000;
const clockJob = (id: string, more: Partial<Due> = {}): Due => ({ id, name: "Job " + id, project: "/p/a", chat: "c-a", next: null, last: null, made: at(1, 0, 1), ok: true, running: false, when: "Every day", ...more });

test("what runs by the clock says when, and a tick only once it went well today", () => {
  const now = at(14), line = (d: Partial<Due>) => { const l = dueLine(clockJob("x", d), now); return [l.state, l.time]; };
  assert.deepEqual(line({ last: at(9), next: at(9, 0, 15) }), ["ran", "9:00"]);
  assert.deepEqual(line({ last: at(9), next: at(9, 0, 15), ok: false }), ["failed", "9:00"]);
  assert.deepEqual(line({ last: at(13), next: at(16, 40) }), ["next", "16:40"], "several times a day: the next one counts");
  assert.deepEqual(line({ last: at(9, 0, 13), next: at(9, 0, 17) }), ["next", "Thu"]);
  assert.deepEqual(line({ last: at(9, 0, 13) }), ["off", "paused"]);
  assert.deepEqual(line({ running: true, next: at(18) }), ["running", "now"]);
  assert.deepEqual([until(now + 160 * 60, now), until(now + 7200, now), until(now + 20, now), until(now + 86400, now), until(now + 3 * 86400, now)], ["2 h 40 min", "2 h", "1 min", "1 day", "3 days"]);
  assert.deepEqual([wayTo(now - 50, now + 50, now), wayTo(now, now, now), wayTo(now - 9, now - 1, now)], [0.5, 0, 1]);
});

test("a further Bot has what is told in its own chat, the project's first one all the rest", () => {
  const all = { "": [clockJob("1", { next: 9 }), clockJob("2", { chat: "c-a2", next: 5 }), clockJob("3", { chat: "", next: 2 }), clockJob("4", { project: "/p/b" })] }, extra = manager([], { key: "/p/a+", id: "b1", chat: "c-a2" });
  assert.deepEqual([dueOf(manager([]), all, ["c-a2"]), dueOf(extra, all, ["c-a2"])].map((x) => x.map((d) => d.id)), [["3", "1"], ["2"]]);
});

test("a Bot's card says what comes next, and the open one lists the rest under it", () => {
  const now = Date.now() / 1000, s = store.get(), a = { "/p/a": manager([], { chat: "c-a", by: "s1" }) };
  const due = { "": [clockJob("1", { next: now + 7200, last: now - 3 * 86400 }), clockJob("2", { next: null, name: "Old" }), ...Array.from({ length: 9 }, (_, i) => clockJob("m" + i, { next: now + 90000 + i }))] };
  const rows = (agent: string, more = {}) => (rowsOf({ ...s, nav: { ...s.nav, view: "chat", chat: agent }, projects: [{ path: "/p/a", name: "A" }], chats: [chat("c-a"), chat("c-b")], defaultAi: "claude", scope: "a", managers: a, homes: new Set(["x"]), bots: true, due, ...more } as any)[1] as any).rows;
  const [card, ...lines] = rows("c-a");
  assert.deepEqual([card.jobs, card.nextUp, Math.round(card.nextAt - now), lines.length, lines[0].first, lines.at(-1).name], ["", "Job 1", 7200, 9, true, "3 more"]);
  assert.equal(rows("c-b").length, 1, "nothing under a Bot that is not open");
  const busy = rows("c-a", { managers: { "/p/a": manager([job("j1", "needs")], { chat: "c-a", by: "s1" }) } })[0];
  assert.equal(busy.jobs, "1 needs you", "an open job is said first");
  assert.deepEqual(rows("c-a", { due: {} }).map((r: any) => [r.t, r.jobs]), [["card", "Nothing to do"]]);
});
