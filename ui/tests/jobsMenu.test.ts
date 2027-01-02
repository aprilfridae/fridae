/* The Jobs menu in the message box: the way between the line and the menu, and what can be done with a job. */
import assert from "node:assert/strict";
import test from "node:test";
import { letGo, placeWords, stepJobs, type Spring, type Word } from "../src/manager/jobsMorph";
import { canDismiss, canRetry, canStop, dismiss, dismissed, keep, keyOfJob } from "../src/manager/jobActions";
import { managers, onManagerEvent, type Job, type Manager } from "../src/manager/model";

const BAR = 36;
/* "1 working · 4 failed": one job under the first word, four under the second */
const words: Word[] = [{ y: 36, head: 30, rows: 46, dx: 40 }, { y: 112, head: 30, rows: 184, dx: 110 }];

test("closed, the words stand on the line; open, each stands at its heading and covers nothing", () => {
  const shut = placeWords(0, BAR, words), open = placeWords(1, BAR, words);
  assert.deepEqual(shut.map((w, i) => [words[i].y + w.y, w.x]), [[3, 40], [3, 110]], "on one line, in the middle of it");
  assert.equal(shut[0].cut, 46, "its job is behind the next word");
  assert.deepEqual(open, [{ y: 0, x: 0, cut: 0 }, { y: 0, x: 0, cut: 0 }]);
});

test("on the way no word crosses another, and a job shows only as far as the next word has left it", () => {
  const WIDTH = [60, 50];
  for (let p = 0; p <= 1.0001; p += 0.01) {
    const at = placeWords(Math.min(1, p), BAR, words), y = at.map((w, i) => words[i].y + w.y);
    const under = y[1] - y[0] >= 16, beside = at[0].x + WIDTH[0] <= at[1].x;
    assert.ok(under || beside, `at ${p.toFixed(2)} the words lie on each other`);
    assert.ok(y[0] + words[0].head + words[0].rows - at[0].cut <= Math.max(y[1], y[0] + words[0].head) + 0.01, `at ${p.toFixed(2)} a job shows through the next heading`);
  }
});

const run = (s: Spring, to: 0 | 1, want: number, ms: number) => { let t = 0; while (t < ms && !(Math.abs(to - s.p) < 0.03)) { stepJobs(s, to, want, 1 / 120); t += 1000 / 120; } return t; };
test("it can be turned round midway without a jump, and closes faster than it opens", () => {
  const s: Spring = { p: 0, v: 0, h: 300, hv: 0 };
  const opening = run(s, 1, 300, 2000);
  s.p = 1; s.v = 0;
  const closing = run(s, 0, 300, 2000);
  assert.ok(opening < 400 && closing < opening, `${opening} then ${closing}`);
  Object.assign(s, { p: 0, v: 0 });
  while (s.p < 0.5) stepJobs(s, 1, 300, 1 / 120);
  const was = s.p; stepJobs(s, 0, 300, 1 / 120);
  assert.ok(Math.abs(s.p - was) < 0.1, "it goes on from where it is");
  run(s, 0, 300, 2000); assert.ok(s.p < 0.04);
});
test("pulled by hand it stays put, and let go the throw decides, else the nearer end", () => {
  const s: Spring = { p: 0.4, v: 3, h: 300, hv: 0 }; stepJobs(s, 1, 300, 0.1, true); assert.equal(s.p, 0.4);
  assert.deepEqual([letGo(0.4, 0), letGo(0.6, 0), letGo(0.2, 2), letGo(0.9, -2)], [0, 1, 1, 0]);
});

const job = (id: string, state: string, more: Partial<Job> = {}) => ({ id, title: id, chat: "c-" + id, state, note: "", after: [], at: 1, ...more }) as Job;
const bot = (jobs: Job[], acts = true) => ({ key: "/p/a", project: "/p/a", jobs, asks: [], ...(acts ? { acts } : null) }) as unknown as Manager;
test("only what the server can do is offered", () => {
  const all = [job("w", "working"), job("f", "failed"), job("s", "stopped"), job("d", "done"), job("n", "needs"), job("q", "waiting", { after: ["f"] })], m = bot(all);
  const can = (f: (m: Manager, j: Job) => boolean, of = m) => of.jobs.filter((j) => f(of, j)).map((j) => j.id).join("");
  assert.deepEqual([can(canStop), can(canRetry), can(canDismiss)], ["w", "fs", "sd"], "a failed one that another waits for stays");
  assert.deepEqual([can(canStop, bot(all, false)), can(canRetry, bot(all, false))], ["", ""], "an older app has neither");
  for (const more of [{ own: "mail" as const }, { far: { name: "Laptop", asleep: true } }, { chat: "" }]) {
    const x = bot([job("w", "working", more), job("f", "failed", more)]);
    assert.deepEqual([can(canStop, x), can(canRetry, x), can(canDismiss, x)], ["", "", "f"], JSON.stringify(more));
  }
  assert.equal(canStop(m, job("x", "working", { far: { name: "Laptop", asleep: false } })), true);
});

test("a dismissed job can be had back until the server is told, and it is told once", async () => {
  const sent: any[] = [], m = bot([job("f", "failed")]), j = m.jobs[0], k = keyOfJob(m, j);
  globalThis.fetch = (async (_: any, how: any) => { sent.push(JSON.parse(how.body)); return Response.json({ ok: true }); }) as any;
  dismiss(m, j, 20); assert.ok(dismissed.get()[k]);
  keep(m, j); assert.deepEqual(dismissed.get(), {});
  await new Promise((r) => setTimeout(r, 50));
  assert.deepEqual(sent, [], "undone: nothing was sent");
  dismiss(m, j, 10); dismiss(m, j, 20);
  await new Promise((r) => setTimeout(r, 80));
  assert.deepEqual(sent, [{ action: "job", id: "f", state: "drop", project: "/p/a" }]);
  assert.deepEqual(dismissed.get(), {});
});

test("the page knows from the server whether jobs can be retried and stopped there", () => {
  const manager = (acts?: boolean) => ({ project: "/p/a", id: "", on: true, by: "fridae", chat: "c1", name: "A Bot", bot: { name: "A Bot", state: "ready" }, ready: true, jobs: [], asks: [], ...(acts === undefined ? null : { acts }) });
  for (const [said, is] of [[true, true], [undefined, false]] as const) { managers.set({}); onManagerEvent({ project: "/p/a", manager: manager(said) }); assert.equal(managers.get()["/p/a"].acts, is); }
});
