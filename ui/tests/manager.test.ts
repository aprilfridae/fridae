import assert from "node:assert/strict";
import test from "node:test";
import { store, type Chat } from "../src/store";
import { asksDue, frontAsk, leadOf, lineOf, takersOf, countJobs, countShort, countWords, dueLine, dueOf, inOrder, jobNow, managerByChat, managers, moodOf, onManagerEvent, type Ask, type Due, type Job, type Manager, until, wayTo } from "../src/manager/model";
import { standsOut } from "../src/ui/mainColor";
import { connectorMessage, homeOf, serviceSays, type Bots, type Service } from "../src/settings/bots";
import { rowsOf, type ThreadCardRow } from "../src/sidebar/model";

const chat = (id: string, more: Partial<Chat> = {}): Chat => ({
  id, name: id, project: "/p/a", own: true, want: false, parent: "", helper: false, started: true, busy: false, now: "", last: "", ai: "claude",
  runsOn: "", expert: "", replay: false, when: 0, xps: [], ...more,
});
const job = (id: string, state: Job["state"], more: Partial<Job> = {}): Job => ({ id, title: "Job " + id, chat: "c-" + id, state, note: "", after: [], at: Number(id.slice(1)) || 0, ...more });
const manager = (jobs: Job[], more: Partial<Manager> = {}): Manager => ({
  key: "/p/a", id: "", role: "", name: "", project: "/p/a", on: true, chat: "c-lead", by: "fridae", at_once: 3, jobs, ready: false, there: false, bot: { name: "A Bot", state: "ready" }, asks: [], status: "", moves: true, share: "a", used: true, made: false, twin: "", ...more,
});
const ask = (card: string, more: Partial<Ask> = {}): Ask => ({ job: "j1", chat: "c-j1", kind: "question", card, title: "Job j1", due: 0, question: "Stripe or Paddle?", why: "", options: [], other: true, name: "", text: "", allow: "", ...more });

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
  assert.equal(countShort({ needs: 0, working: 0, waiting: 2, done: 1, stopped: 0, failed: 0 }), "2 waiting");
  assert.equal(countWords({ needs: 2, working: 0, waiting: 0, done: 9, stopped: 0, failed: 0 }), "2 need you");
  assert.equal(countWords({ needs: 0, working: 0, waiting: 0, done: 9, stopped: 0, failed: 0 }), "");
});

test("rows go by what matters, and the newest finished one first", () => {
  const m = manager([job("j1", "done"), job("j2", "waiting"), job("j3", "working"), job("j4", "needs"), job("j5", "done")]);
  assert.deepEqual(inOrder(m.jobs, []).map((r) => r.job.id), ["j4", "j3", "j2", "j5", "j1"]);
});

test("an event replaces one project's manager, and one that is off is gone", () => {
  managers.set({});
  store.set({ machines: [{ id: "mac", name: "Mac", addr: "", port: 0, fp: "", online: true }] });
  onManagerEvent({ project: "/p/a", manager: { on: true, by: "fridae", ready: true, bot: { name: "A Bot", state: "ready" }, chat: "c1", jobs: [{ id: "j1", title: "x", state: "working" }] } });
  onManagerEvent({ project: "/p/none", manager: { on: true, chat: "c9", by: "fridae", jobs: [] } });
  onManagerEvent({ project: "/p/gone", manager: { on: true, chat: "c8", by: "s1", ready: false, jobs: [] } });
  assert.deepEqual(Object.keys(managers.get()), ["/p/a"], "an older app's plain manager is no Bot, and one that nobody answers for does not show");
  onManagerEvent({ project: "mac~/p/b", manager: { on: true, by: "s1", ready: true, bot: { name: "B Bot", state: "ready" }, chat: "c2", jobs: [] } });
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
  assert.deepEqual([with_[0].t, (with_[0] as any).id, box.rows.length], ["sec", "leads", 1]);
  assert.deepEqual([first.t, first.id, first.jobs, first.act], ["card", "c-lead", "1 working", false]);
  const inBoxes = with_.slice(2).flatMap((r) => (r.t === "box" ? r.rows : [])).filter((r) => r.t === "card").map((r) => (r as ThreadCardRow).id);
  assert.ok(inBoxes.includes("c-j1") && inBoxes.includes("c-other") && !inBoxes.includes("c-lead"));
  // a Bot at work on a message itself, with no job open, does not say it has nothing to do
  const bot = manager([], { by: "grok", bot: { name: "A Bot", state: "ready" } } as Partial<Manager>);
  const row = (busy: boolean) => { const r = (rowsOf({ ...s, projects: [{ path: "/p/a", name: "A" }], chats: [chat("c-lead", { busy })], defaultAi: "claude", scope: "a", managers: { "/p/a": bot } })[1] as any).rows[0]; return [r.jobs, r.bot]; };
  assert.deepEqual([row(true), row(false)], [["Working", "busy"], ["Nothing to do", "calm"]]);
  assert.ok(!rows({}).some((r) => ["bots", "leads"].includes((r as any).id)), "without one nothing stands above the sections");
});

const service: Service = { id: "s1", kind: "grok", name: "Grok Bot", hook: "", hook_key: "", key: true, ready: false, wakes: "hook", sent: 0, heard: 0, looked: 0, error: "", chat: "c9", manages: true, main: "" };
test("how a service stands is said in a line", () => {
  const says = (more: Partial<Service>) => serviceSays({ ...service, ...more }, 100);
  assert.match(says({}).text, /Sign in/);
  assert.equal(says({ ready: true, direct: true }).dot, "ok");
  assert.match(says({ ready: true }).text, /old way/);
  assert.equal(says({ ready: true, direct: true, error: "No." }).bad, true);
  assert.equal(says({ ready: true, via: "m1", on: "dockert1" }).text, "Connected on dockert1, and used from here.");
  assert.ok(connectorMessage("https://an.example-domain.com/").includes("https://an.example-domain.com/bot/mcp "));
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
  const rows = (scope: string, managers: Record<string, Manager> = all) => rowsOf({ ...s, projects: [{ path: "/p/a", name: "A" }, { path: "/p/b", name: "B" }], chats, defaultAi: "claude", scope, managers, homes: new Set(["c-home"]), bots: "lead" }) as any[];
  const ids = (r: any[]) => [r[0].id, r[0].n, r[0].plus, r[1].rows.map((x: any) => x.id)];
  assert.deepEqual(ids(rows("a")), ["leads", 2, "lead", ["c-a", "c-a2"]]);
  assert.deepEqual([rows("a")[1].rows[0].bot, rows("a")[1].rows[1].bot], ["calm", "needs"]);
  const every = ids(rows("__all__")); assert.deepEqual([every[1], every[3].slice(0, 2).sort()], [4, ["c-a2", "c-b"]]);
  assert.deepEqual([rows("b", {})[0].id, rows("b", {})[0].n], ["leads", 0], "the + is there also before there is one");
});
test("the server's Bots and the leads of local projects are two sections, each folded by itself", () => {
  const was = store.get();
  store.set({ machines: [{ id: "box", name: "Box", addr: "", port: 1, fp: "", online: true, server: true }, { id: "pc", name: "PC", addr: "", port: 1, fp: "", online: true, server: false }] } as any);
  const all = { "/p/a": manager([], { chat: "c-a" }), "box~/p/b": manager([], { key: "box~/p/b", project: "box~/p/b", chat: "box~c-b" }), "pc~/p/c": manager([], { key: "pc~/p/c", project: "pc~/p/c", chat: "pc~c-c" }) };
  const chats = [chat("c-a"), chat("box~c-b", { project: "box~/p/b" }), chat("pc~c-c", { project: "pc~/p/c" })];
  const rows = (bots: "Bot" | "lead" | "") => rowsOf({ ...store.get(), projects: [{ path: "/p/a", name: "A" }, { path: "box~/p/b", name: "B" }, { path: "pc~/p/c", name: "C" }], chats, defaultAi: "claude", scope: "__all__", managers: all, bots }) as any[];
  const heads = (r: any[]) => r.filter((x) => ["bots", "leads"].includes(x.id)).map((x) => (x.t === "sec" ? [x.label, x.n, x.plus, x.first] : x.rows.map((y: any) => y.id).sort()));
  assert.deepEqual(heads(rows("Bot")), [["Bot", 1, "Bot", true], ["box~c-b"], ["Leads", 2, "", false], ["c-a", "pc~c-c"]]);
  assert.deepEqual(heads(rows("")).filter((x) => x.length === 4).map((x) => x[2]), ["", ""], "and no + where none can be made");
  store.set(was);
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
  assert.deepEqual(line({ last: at(9, 0, 13), waits: true }), ["next", "webhook"], "one that a webhook starts has no time and is not paused");
  assert.deepEqual(line({ last: at(9), waits: true }), ["ran", "9:00"]);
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
  const rows = (agent: string, more = {}) => (rowsOf({ ...s, nav: { ...s.nav, view: "chat", chat: agent }, projects: [{ path: "/p/a", name: "A" }], chats: [chat("c-a"), chat("c-b")], defaultAi: "claude", scope: "a", managers: a, homes: new Set(["x"]), bots: "lead", due, ...more } as any)[1] as any).rows;
  const [card, ...lines] = rows("c-a");
  assert.deepEqual([card.jobs, card.nextUp, Math.round(card.nextAt - now), lines.length, lines[0].first, lines.at(-1).name], ["", "Job 1", 7200, 9, true, "3 more"]);
  assert.equal(rows("c-b").length, 1, "nothing under a Bot that is not open");
  const busy = rows("c-a", { managers: { "/p/a": manager([job("j1", "needs")], { chat: "c-a", by: "s1" }) } })[0];
  assert.equal(busy.jobs, "1 needs you", "an open job is said first");
  assert.deepEqual(rows("c-a", { due: {} }).map((r: any) => [r.t, r.jobs]), [["card", "Nothing to do"]]);
});

test("a job's question counts as needing you once the Bot had its moment, an Allow card at once", () => {
  const j = job("j1", "needs", { note: "Stripe or Paddle?" }), soon = Date.now() + 20_000;
  const m = (a: Ask[]) => manager([j, job("j2", "working")], { asks: a });
  assert.equal(countWords(countJobs(m([ask("q1", { due: soon })]), [])), "2 working", "the Bot looks at it first");
  assert.equal(jobNow(j, [j], undefined, ask("q1", { due: soon })).words, "Looking for an answer first");
  assert.equal(countWords(countJobs(m([ask("q1")]), [])), "1 needs you · 1 working");
  // the job works on while its card waits, and its row says for what
  const held = ask("a1", { job: "j2", chat: "c-j2", kind: "allow", name: "Remove project" });
  assert.deepEqual(jobNow(job("j2", "working"), [], chat("c-j2", { busy: true, asking: true }), held), { state: "needs", words: "Waits for your yes: Remove project", since: 0 });
  assert.equal(inOrder(m([held]).jobs, [], [held])[0].job.id, "j1");
  assert.equal(moodOf(m([held]), countJobs(m([held]), [])), "needs");
});

test("one card at a time: what holds a job up first, and never away from the one in front", () => {
  const q1 = ask("q1"), q2 = ask("q2", { due: Date.now() + 20_000 }), a1 = ask("a1", { kind: "allow", job: "j2", chat: "c-j2" });
  const m = manager([job("j1", "needs"), job("j2", "working")], { asks: [q1, q2, a1] });
  assert.deepEqual(asksDue(m).map((a) => a.card), ["a1", "q1"]);
  assert.equal(frontAsk(asksDue(m), "")?.card, "a1");
  assert.equal(frontAsk(asksDue(m), "q1")?.card, "q1", "the user may be typing in it");
  assert.equal(frontAsk(asksDue(m), "gone")?.card, "a1");
  assert.equal(frontAsk([], "q1"), null);
  assert.deepEqual(asksDue(manager([], { asks: [q1] })), [], "a job that was dropped asks nothing");
});

test("a private card goes before a question, its row says what is needed, and one without its fields is no card to fill in", () => {
  managers.set({});
  const asks = [{ job: "j1", chat: "c5", kind: "question", card: "q1", title: "Payments", question: "Which?" }, { job: "j2", chat: "c6", kind: "secret", card: "s1", title: "Prices", name: "Stripe secret key", text: "To read them.", allow: "Save", private: { fields: [{ label: "Stripe secret key" }], url: "" } }];
  const jobs = [{ id: "j1", title: "Payments", chat: "c5", state: "needs" }, { id: "j2", title: "Prices", chat: "c6", state: "working" }];
  const say = (x: any[]) => { onManagerEvent({ project: "/p/b", manager: { on: true, by: "fridae", ready: true, bot: { name: "B Bot", state: "ready" }, chat: "c2", jobs, asks: x } }); return managers.get()["/p/b"]; };
  const m = say(asks), due = asksDue(m);
  assert.deepEqual([due.map((a) => a.card), due[0].private!.fields[0].label], [["s1", "q1"], "Stripe secret key"]);
  assert.deepEqual([jobNow(m.jobs[1], m.jobs, undefined, due[0]).words, countWords(countJobs(m, []))], ["Needs from you: Stripe secret key", "2 need you"]);
  assert.equal(say([{ ...asks[1], private: undefined }]).asks[0].kind, "question");
  managers.set({});
});

test("asks come with the Bot's own data, from another computer too, and an older app sends none", () => {
  managers.set({});
  store.set({ machines: [{ id: "mac", name: "Mac", addr: "", port: 0, fp: "", online: true }] });
  const bot = { on: true, by: "fridae", ready: true, bot: { name: "B Bot", state: "ready" }, chat: "c2", jobs: [{ id: "j1", title: "Payments", chat: "c5", state: "needs" }] };
  onManagerEvent({ project: "mac~/p/b", manager: { ...bot, asks: [{ job: "j1", chat: "c5", kind: "question", card: "q1", title: "Payments", in: 0, question: "Which?", options: [{ label: "A" }], other: false }] } });
  const got = managers.get()["mac~/p/b"].asks[0];
  assert.deepEqual([got.chat, got.card, got.other, got.options[0].label], ["mac~c5", "q1", false, "A"], "its answer finds its computer");
  onManagerEvent({ project: "mac~/p/b", manager: { ...bot, asks: [{ job: "j1", chat: "c5", kind: "question", card: "q1", title: "Payments", in: 25, question: "Which?" }] } });
  const wait = managers.get()["mac~/p/b"].asks[0].due - Date.now();
  assert.ok(wait > 24_000 && wait <= 25_000, "by this computer's own clock");
  onManagerEvent({ project: "mac~/p/b", manager: bot });
  assert.deepEqual(managers.get()["mac~/p/b"].asks, []);
  managers.set({});
  store.set({ machines: [] });
});

test("when the Bot's moment is over the page looks again by itself", async () => {
  managers.set({});
  onManagerEvent({ project: "/p/a", manager: { on: true, by: "fridae", ready: true, bot: { name: "A Bot", state: "ready" }, chat: "c1", jobs: [{ id: "j1", title: "x", chat: "c5", state: "needs" }], asks: [{ job: "j1", chat: "c5", kind: "question", card: "q1", in: 0.05, question: "Which?" }] } });
  assert.equal(asksDue(managers.get()["/p/a"]).length, 0);
  const before = managers.get();
  await new Promise((r) => setTimeout(r, 120));
  assert.ok(managers.get() !== before, "whoever shows it is told");
  assert.equal(asksDue(managers.get()["/p/a"]).length, 1);
  managers.set({});
});

test("a Bot's card says what needs the user, then its own words, then how its jobs stand", () => {
  const line = (jobs: Job[], status = "Fixing the login") => { const m = manager(jobs, { status }); return lineOf(m, countJobs(m, [])); };
  assert.equal(line([job("j1", "needs"), job("j2", "working")]), "1 needs you · 1 working");
  assert.equal(line([job("j2", "working")]), "Fixing the login");
  assert.equal(line([]), "Fixing the login");
  assert.equal(line([job("j2", "working")], ""), "1 working");
  const s = store.get(), card = (more: Partial<Manager>) => (rowsOf({ ...s, projects: [{ path: "/p/a", name: "A" }], chats: [chat("c-lead")], defaultAi: "claude", scope: "a", managers: { "/p/a": manager([], more) } })[1] as any).rows[0] as ThreadCardRow;
  assert.equal(card({ status: "Fixing the login" }).jobs, "Fixing the login");
  assert.ok(card({ status: "Fixing the login" }).tip.includes("Fixing the login"), "whole, where the card cuts it off");
  assert.equal(card({}).jobs, "Nothing to do");
});

test("a job that failed stands apart from one that was stopped", () => {
  const m = manager([job("j1", "stopped"), job("j2", "failed", { note: "The server said no." }), job("j3", "failed"), job("j4", "waiting"), job("j5", "done")]);
  assert.deepEqual(inOrder(m.jobs, []).map((r) => r.job.id), ["j4", "j2", "j3", "j1", "j5"]);
  assert.equal(countWords(countJobs(m, [])), "1 waiting · 2 failed · 1 stopped");
  assert.deepEqual([jobNow(m.jobs[1], []).words, jobNow(m.jobs[2], []).words], ["The server said no.", "Stopped with an error"]);
});

test("a chat can be moved to its project's Bots, and taken back from the one that has it", () => {
  const first = manager([job("j1", "working")]), more = manager([], { key: "/p/a+", id: "b1", chat: "c-a2" }), all = { "/p/a": first, "/p/a+": more, "/p/b": manager([], { key: "/p/b", project: "/p/b", chat: "c-b" }) };
  const ids = (c: Chat, of: Record<string, Manager> = all) => takersOf(of, c).map((m) => m.key);
  assert.deepEqual(ids(chat("c1")), ["/p/a", "/p/a+"], "the project's first one first");
  for (const c of [chat("c-j1"), chat("c-lead"), chat("c1", { project: "" }), chat("c1", { helper: true }), chat("c1", { project: "/p/none" })]) assert.deepEqual(ids(c), [], c.id);
  assert.equal(leadOf(all, "c-j1")?.key, "/p/a");
  assert.deepEqual([leadOf(all, "c1"), leadOf(all, "")], [null, null], "what a Bot does itself has no chat");
  assert.deepEqual(ids(chat("c1"), { "/p/a": manager([], { moves: false }) }), [], "an older app cannot");
  assert.deepEqual(ids(chat("c1"), { "/p/a": manager([], { twin: "mac~/p/a" }) }), [], "the project's Bot is on another computer than the chat");
});

test("an older app's Bot has no line and cannot take a chat, and a state from a newer one is no crash", () => {
  managers.set({});
  const bot = { on: true, by: "fridae", ready: true, bot: { name: "A Bot", state: "ready" }, chat: "c1", jobs: [{ id: "j1", title: "x", chat: "c5", state: "paused" }] };
  onManagerEvent({ project: "/p/a", manager: bot });
  let m = managers.get()["/p/a"];
  assert.deepEqual([m.status, m.moves, m.jobs[0].state], ["", false, "stopped"]);
  onManagerEvent({ project: "/p/a", manager: { ...bot, status: "" } });
  m = managers.get()["/p/a"];
  assert.deepEqual([m.status, m.moves], ["", true]);
  managers.set({});
});

test("a job on another computer: its chat is this page's own, one it reaches, or one it only shows", () => {
  managers.set({});
  store.set({ hereId: "phone", machines: [{ id: "mac", name: "Mac", addr: "", port: 0, fp: "", online: true }, { id: "server", name: "Server", addr: "", port: 0, fp: "", online: true }] });
  const far = (id: string, machine: string, more = {}) => ({ id, title: id, state: "working", chat: machine + "~c-" + id, far: { machine, name: machine, asleep: false }, ...more });
  onManagerEvent({ project: "server~/p/a", manager: { on: true, by: "fridae", ready: true, bot: { name: "A Bot", state: "ready" }, chat: "c1", jobs: [
    far("j1", "phone"), far("j2", "mac"), far("j3", "pc", { state: "waiting", note: "Goes on when pc is back", far: { machine: "pc", name: "pc", asleep: true } }), { id: "j4", title: "x", state: "working", chat: "c4" },
    { id: "j5", title: "y", state: "waiting", chat: "", far: { machine: "pc", name: "pc", asleep: true } },
  ], asks: [{ job: "j2", chat: "mac~c-j2", kind: "allow", card: "k1", in: 0 }, { job: "j4", chat: "c4", kind: "question", card: "q1", in: 0 }] } });
  const m = managers.get()["server~/p/a"];
  assert.deepEqual(m.jobs.map((j) => j.chat), ["c-j1", "mac~c-j2", "", "server~c4", ""]);
  assert.deepEqual(m.jobs.map((j) => jobNow(j, m.jobs).words), ["Handing over its work", "Handing over its work", "Goes on when pc is back", "Handing over its work", "Starts when pc is back"]);
  assert.deepEqual(m.asks.map((a) => [a.chat, !!a.far]), [["mac~c-j2", true], ["server~c4", false]], "its answer goes by way of the Bot's computer");
  assert.equal(countJobs(m, []).waiting, 2, "a computer that sleeps leaves its job waiting, not done and not at work");
  assert.equal(leadOf(managers.get(), ""), null);
  managers.set({});
  store.set({ hereId: "", machines: [] });
});

import { attentionRows, explain } from "../src/manager/supervision";

test("Jobs separates CI and lead review from ordinary queueing",()=>{
  const check=job("j1","working",{title:"Run tests",verification:{state:"ci",number:42}});
  const next=job("j2","waiting",{after:["j1"],chat:""});
  const why=(parent:Job)=>explain(inOrder([next,parent],[]).find(r=>r.job===next)!,[next,parent]);
  assert.match(why(check).words,/CI.*#42/);
  assert.equal(why(check).target,"c-j1");
  assert.match(why({...check,state:"done",checked:false,verification:{state:"passed"}}).words,/review/i);
  assert.match(why({...check,state:"done",checked:true,verification:{state:"passed"}}).words,/free/);
  assert.match(why({...check,state:"failed"}).words,/failed/i);
  assert.match(why({...check,id:"missing"}).words,/missing/i);
});

test("attention shows actionable work across Bots, hides successes and never copies private answers",()=>{
  const one=manager([job("j1","needs"),job("j2","done")],{asks:[ask("secret-card",{kind:"secret",name:"hidden",question:"hidden"})]});
  const two=manager([job("j3","waiting",{far:{name:"Laptop",asleep:true}}),job("j4","working"),job("j5","failed")],{key:"/other",project:"/other",chat:"other"});
  const rows=attentionRows([one,two],[]);
  assert.deepEqual(rows.map(x=>x.job.id).sort(),["j1","j3","j5"]);
  assert.ok(!rows[0].info.words.includes("hidden"));
  assert.match(rows.find(x=>x.job.id==="j3")!.info.words,/Laptop.*reconnect/);
});
