import assert from "node:assert/strict";
import test from "node:test";
import { store, type Chat } from "../src/store";
import { countJobs, countShort, countWords, inOrder, jobNow, managerByChat, managers, moodOf, onManagerEvent, type Job, type Manager } from "../src/manager/model";
import { standsOut } from "../src/ui/mainColor";
import { botChat, botLink, botSays, setupMessage, type Bot } from "../src/settings/botLink";
import { rowsOf, type ThreadCardRow } from "../src/sidebar/model";

const chat = (id: string, more: Partial<Chat> = {}): Chat => ({
  id, name: id, project: "/p/a", own: true, want: false, parent: "", helper: false, started: true, busy: false, now: "", last: "", ai: "claude",
  runsOn: "", expert: "", replay: false, when: 0, xps: [], ...more,
});
const job = (id: string, state: Job["state"], more: Partial<Job> = {}): Job => ({ id, title: "Job " + id, chat: "c-" + id, state, note: "", after: [], at: Number(id.slice(1)) || 0, ...more });
const manager = (jobs: Job[], more: Partial<Manager> = {}): Manager => ({
  project: "/p/a", on: true, chat: "c-lead", by: "fridae", at_once: 3, jobs, grok_ready: false, ...more,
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
  onManagerEvent({ project: "/p/a", manager: { on: true, chat: "c1", jobs: [{ id: "j1", title: "x", state: "working" }] } });
  onManagerEvent({ project: "mac~/p/b", manager: { on: true, chat: "c2", jobs: [] } });
  assert.equal(managers.get()["/p/a"].jobs[0].note, "");
  assert.equal(managers.get()["mac~/p/b"].chat, "mac~c2", "another computer's chat keeps its computer");
  assert.equal(managerByChat(managers.get(), "c1")?.project, "/p/a");
  assert.equal(managerByChat(managers.get(), ""), null);
  onManagerEvent({ project: "/p/a", manager: { on: false } });
  assert.deepEqual(Object.keys(managers.get()), ["mac~/p/b"]);
  managers.set({});
  store.set({ machines: [] });
});

test("the manager's card is first, under no heading, and is in no section", () => {
  const s = store.get(), chats = [chat("c-lead", { started: false }), chat("c-j1", { busy: true, doing: "Reading files", since: 1 }), chat("c-other")];
  const rows = (managed: Record<string, Manager>) => rowsOf({ ...s, projects: [{ path: "/p/a", name: "A" }], chats, defaultAi: "claude", scope: "a", managers: managed });
  const with_ = rows({ "/p/a": manager([job("j1", "working")]) }), first = with_[0] as ThreadCardRow;
  assert.deepEqual([first.t, first.id, first.jobs, first.act], ["card", "c-lead", "1 working", false]);
  const inBoxes = with_.flatMap((r) => (r.t === "box" ? r.rows : [])).filter((r) => r.t === "card").map((r) => (r as ThreadCardRow).id);
  assert.ok(inBoxes.includes("c-j1") && inBoxes.includes("c-other") && !inBoxes.includes("c-lead"));
  assert.ok(!rows({}).some((r) => r.t === "card"), "without a manager nothing stands above the sections");
});

const bot: Bot = { address: "", hook: "", hook_key: "", key: false, ready: false, sent: 0, heard: 0, error: "", door: "http://127.0.0.1:47540", chat: "", manages: true };
test("how Grok Bot stands is said in a line", () => {
  assert.match(botSays(bot, 100).text, /^Not connected/);
  assert.match(botSays({ ...bot, ready: true }, 100).text, /not tried yet/);
  assert.equal(botSays({ ...bot, ready: true, sent: 90 }, 100).live, true);
  assert.match(botSays({ ...bot, ready: true, sent: 90 }, 1000).text, /never answered/);
  assert.match(botSays({ ...bot, ready: true, sent: 90, heard: 95 }, 1000).text, /^Connected\.$/);
  assert.equal(botSays({ ...bot, ready: true, heard: 1, error: "No." }, 1).bad, true);
});
test("the message that sets Grok Bot up fits its link and holds no key", () => {
  const text = setupMessage("https://a-rather-long-name-for-it.example-domain.com/");
  assert.ok(text.length <= 1000, String(text.length));
  assert.ok(text.includes("https://a-rather-long-name-for-it.example-domain.com/bot/mcp ") && text.includes('named "Fridae"') && text.includes("fridae_reply"));
  assert.ok(botLink(text).startsWith("grokbot://app/v1/prompt?text=Connect%20my%20app"));
});
test("Grok Bot answers in its own chat while it is connected", () => {
  assert.equal(botChat({ ...bot, ready: true, chat: "c9" }, "c9"), true);
  for (const [b, c] of [[{ ...bot, chat: "c9" }, "c9"], [{ ...bot, ready: true, chat: "c9" }, "c1"], [{ ...bot, ready: true }, ""], [null, "c9"], [false, "c9"]] as const) assert.equal(botChat(b, c), false);
});
test("a job that waits for Grok Bot says so", () => {
  const j: Job = { id: "j1", title: "Prices", chat: "c1", state: "working", note: "Waiting for Grok Bot", after: [], at: 1 };
  assert.equal(jobNow(j, [j]).words, "Waiting for Grok Bot");
});
test("a project's Bot is first in its project, and in a section of its own among all projects", () => {
  const bots = { "/p/a": manager([], { chat: "c-a", by: "grok" }), "/p/b": manager([job("j1", "needs")], { project: "/p/b", chat: "c-b", by: "grok" }) };
  const s = store.get(), chats = [chat("c-a"), chat("c-b", { project: "/p/b" }), chat("c-other")];
  const rows = (scope: string) => rowsOf({ ...s, projects: [{ path: "/p/a", name: "A" }, { path: "/p/b", name: "B" }], chats, defaultAi: "claude", scope, managers: bots });
  const one = rows("a")[0] as ThreadCardRow;
  assert.deepEqual([one.id, one.bot], ["c-a", "calm"]);
  const [head, box] = rows("__all__") as any[];
  assert.deepEqual([head.id, head.n, box.rows.map((r: any) => r.id)], ["bots", 2, ["c-b", "c-a"]], "the one that needs the user comes first");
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
