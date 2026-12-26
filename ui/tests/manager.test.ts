import assert from "node:assert/strict";
import test from "node:test";
import { store, type Chat } from "../src/store";
import { countJobs, countShort, countWords, inOrder, jobNow, managerByChat, managers, newestGrok, onManagerEvent, type Job, type Manager } from "../src/manager/model";
import { rowsOf, type ThreadCardRow } from "../src/sidebar/model";

const chat = (id: string, more: Partial<Chat> = {}): Chat => ({
  id, name: id, project: "/p/a", own: true, want: false, parent: "", helper: false, started: true, busy: false, now: "", last: "", ai: "claude",
  runsOn: "", expert: "", replay: false, when: 0, xps: [], ...more,
});
const job = (id: string, state: Job["state"], more: Partial<Job> = {}): Job => ({ id, title: "Job " + id, chat: "c-" + id, state, note: "", after: [], at: Number(id.slice(1)) || 0, ...more });
const manager = (jobs: Job[], more: Partial<Manager> = {}): Manager => ({
  project: "/p/a", on: true, chat: "c-lead", by: "fridae", at_once: 3, jobs, grok: { hook: "", hook_key: "", address: "", door: "", key: false, heard: 0, sent: 0, error: "" }, ...more,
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

test("Grok is the newest one, thinking hard and not the fast kind", () => {
  const list = ["auto", "composer-2.5", "cursor-grok-4.5-high", "grok-4.7-low", "grok-4.7-high-fast", "grok-4.7-high", "grok-4.7-xhigh", "cursor-grok-4.6-high"].map((id) => [id, id]);
  assert.equal(newestGrok(list), "grok-4.7-high");
  assert.equal(newestGrok([["grok-4.10-medium", ""], ["grok-4.9-high", ""]]), "grok-4.10-medium");
  assert.equal(newestGrok([["grok-5", ""], ["grok-4.7-high", ""]]), "grok-5");
  assert.equal(newestGrok([["auto", ""], ["grok-4.7-high-fast", ""]]), "");
  assert.equal(newestGrok(undefined), "");
});
