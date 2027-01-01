// Regression tests for autopilot STATUS: stripping during streaming and prose deduplication.
// Run:
//   esbuild ui/tests/chatStore.test.ts --bundle --platform=node --format=esm --outfile=/tmp/chatStore.test.mjs \
//     --alias:preact=$PWD/ui/vendor/preact --alias:preact/hooks=$PWD/ui/vendor/preact/hooks \
//     --alias:preact/jsx-runtime=$PWD/ui/vendor/preact/jsx-runtime \
//     --banner:js='globalThis.location={search:"",hash:"",pathname:"/"};globalThis.window=globalThis;globalThis.addEventListener=()=>{};globalThis.removeEventListener=()=>{};globalThis.matchMedia=()=>({matches:false,addEventListener:()=>{}});globalThis.localStorage={getItem:()=>null,setItem:()=>{},removeItem:()=>{}};globalThis.sessionStorage=globalThis.localStorage;globalThis.document={body:{classList:{contains:()=>false}},documentElement:{classList:{toggle:()=>{},add:()=>{},remove:()=>{}},dataset:{},style:{setProperty:()=>{}}},hidden:false,querySelector:()=>null,getElementById:()=>null,addEventListener:()=>{}};'
//   node --test /tmp/chatStore.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { cleanStreamingText, event, loadOlder, parseStatusText, tlOf } from "../src/chat/chatStore.ts";
import { H, setChatHost } from "../src/chat/host.ts";
import { counted } from "../src/chat/appTools.ts";
import { doingOf } from "../src/chat/doing.ts";
import { C, effortChoice, effortOf, modelOf, pickEffort, pickRow, rowOf, sendOpts } from "../src/chat/compose.ts";
import { store } from "../src/store.ts";

function setupPane(id = "c-test") {
  const agents = new Map<string, any>();
  setChatHost({
    agents,
    rvAll: {},
    SW: {},
    STAGE_NAMES: {},
    current: id,
    curProj: "",
    view: "chat",
    status: {},
    projects: { projects: [] },
    saved: [],
    AIS: [],
    bootMark: 0,
    draftOn: false,
    isHelper: () => false,
    isGameProj: () => false,
    aiName: (k: string) => k || "AI",
    chatAi: (p: any) => p.ai || "gemini",
    allowed: () => [],
    tied: () => {},
    startStep: () => "ready",
    loadReview: () => {},
    projectChats: () => [],
    openChatById: () => {},
    showProject: () => {},
    splitExpert: () => ["", ""],
    chatKnown: () => false,
    xpState: () => ["", ""],
    say: () => {},
    helloNeeds: () => [],
  });
  const p: any = { id, ai: "gemini", xps: {}, busy: true };
  agents.set(id, p);
  return p;
}

test("a manager launch keeps its effort in the composer, replay and next send until changed", () => {
  const ai = "chatgpt", model = "gpt-6.3-astra";
  const prev = C.chosenEffort[ai];
  try {
    for (const replay of [false, true]) {
      const p = setupPane("managed-" + replay);
      Object.assign(p, { ai, replay });
      H.caps = () => ({ effort: true });
      H.status.ai = {};
      C.chosenEffort[ai] = "low";
      const shown = () => effortChoice(ai, modelOf(p), effortOf(p))?.on;
      event(p, { agent: p.id, kind: "user", text: "Investigate", from: "chat:manager", model, effort: "ultra" });
      assert.equal(modelOf(p), model);
      assert.equal(shown(), "ultra", "catalog still loading");
      H.status.ai.models = { [ai]: [["other", "Other"], [model, "GPT-6.3-Astra"]] };
      H.status.ai.model_efforts = { [ai]: { [model]: ["low", "high", "ultra"], other: ["low", "high"] } };
      event(p, { agent: p.id, kind: "user", text: "One more detail", steered: true });
      assert.equal(shown(), "ultra");
      assert.equal(C.chosenEffort[ai], "low", "opening a job must not change defaults");
      assert.equal(sendOpts(p).effort, "ultra");
      pickRow(ai, rowOf(ai, "other")!, effortOf(p), model);
      assert.equal(shown(), "high", "new model clamps the chat's effort");
      pickEffort(ai, "low");
      assert.equal(shown(), "low");
      assert.equal(sendOpts(p).effort, "low");
    }
  } finally {
    if (prev === undefined) delete C.chosenEffort[ai]; else C.chosenEffort[ai] = prev;
  }
});

test("legacy events retain defaults and a sent effort never crosses providers", () => {
  const p = setupPane("legacy");
  p.ai = "chatgpt";
  event(p, { agent: p.id, kind: "user", text: "Legacy", model: "gpt-6.3-astra" });
  assert.equal(effortOf(p), "high");
  event(p, { agent: p.id, kind: "user", text: "Next", effort: "ultra" });
  assert.equal(effortOf(p), "ultra");
  event(p, { agent: p.id, kind: "ai", ai: "claude" });
  assert.equal(effortOf(p), "high");
  // A reopened chat starts on its current provider even when replay begins with a different one.
  event(p, { agent: p.id, kind: "user", text: "Earlier", ai: "chatgpt", effort: "ultra" });
  assert.equal(effortOf(p), "high");
});

const proseTexts = (p: any): string[] => {
  const out: string[] = [];
  for (const r of tlOf(p).rows) {
    if (r.k !== "turn") continue;
    for (const pt of r.parts) if (pt.k === "prose") out.push(pt.text);
  }
  return out;
};

test("parseStatusText strips internal autopilot directives and preserves normal prose", () => {
  assert.deepEqual(parseStatusText("Working on step 1.\n\nSTATUS: CONTINUE"), {
    text: "Working on step 1.",
    plain: "",
    last: "Carrying on",
  });
  assert.deepEqual(parseStatusText("Done.\n**STATUS: CONTINUE**"), {
    text: "Done.",
    plain: "",
    last: "Carrying on",
  });
  assert.deepEqual(parseStatusText("Done.\n`STATUS: DONE`."), {
    text: "Done.",
    plain: "",
    last: "Finished",
  });
  assert.deepEqual(parseStatusText("STATUS: CONTINUE"), {
    text: "",
    plain: "",
    last: "Carrying on",
  });
  assert.deepEqual(parseStatusText("Blocked.\nSTATUS: NEEDS YOU: API key"), {
    text: "Blocked.",
    plain: "Needs you: API key",
    last: "Needs you",
  });
  assert.deepEqual(parseStatusText("We check STATUS: CONTINUE inside chatStore.ts."), {
    text: "We check STATUS: CONTINUE inside chatStore.ts.",
    plain: "",
    last: "",
  });
});

test("cleanStreamingText hides partial and complete STATUS: lines without breaking prose", () => {
  assert.equal(cleanStreamingText("Hello "), "Hello ");
  assert.equal(cleanStreamingText("Hello\nS"), "Hello");
  assert.equal(cleanStreamingText("Hello\nStep 2"), "Hello\nStep 2");
  assert.equal(cleanStreamingText("Hello\nSTATUS: CON"), "Hello");
  assert.equal(cleanStreamingText("Hello\nSTATUS: CONTINUE"), "Hello");
  assert.equal(cleanStreamingText("Hello\nSTATUS: CONTINUE\n"), "Hello");
  assert.equal(cleanStreamingText("STATUS: CONTINUE"), "");
  assert.equal(cleanStreamingText("Hello\n<!-- GOAL_COM"), "Hello");
  assert.equal(cleanStreamingText("Hello\n<!-- GOAL_COMPLETE -->\n"), "Hello\n");
});

test("interleaved thinking_meta / thinking_delta / images / tool never duplicates prose or leaks STATUS: CONTINUE", () => {
  // 1. OpenCode session.step.ended -> thinking_meta arrives between text_delta and text
  {
    const p = setupPane("c-opencode");
    event(p, { id: 1, agent: p.id, kind: "thinking_delta", text: "Planning..." });
    event(p, { id: 2, agent: p.id, kind: "thinking", text: "Planning..." });
    event(p, { id: 3, agent: p.id, kind: "text_delta", text: "Finished step 1.\n\nSTATUS: " });
    event(p, { id: 4, agent: p.id, kind: "text_delta", text: "CONTINUE" });
    assert.deepEqual(proseTexts(p), ["Finished step 1."]);
    event(p, { id: 5, agent: p.id, kind: "thinking_meta", tokens: 42 });
    event(p, { id: 6, agent: p.id, kind: "text", text: "Finished step 1.\n\nSTATUS: CONTINUE" });
    event(p, { id: 7, agent: p.id, kind: "done" });
    assert.deepEqual(proseTexts(p), ["Finished step 1."]);
  }

  // 2. Interleaved thinking_delta closes streaming prose before text arrives
  {
    const p = setupPane("c-agy");
    event(p, { id: 1, agent: p.id, kind: "text_delta", text: "Checking build.\n\nSTATUS: CONTINUE" });
    event(p, { id: 2, agent: p.id, kind: "thinking_delta", text: "Double-checking..." });
    assert.deepEqual(proseTexts(p), ["Checking build."]);
    event(p, { id: 3, agent: p.id, kind: "text", text: "Checking build.\n\nSTATUS: CONTINUE" });
    event(p, { id: 4, agent: p.id, kind: "done" });
    assert.deepEqual(proseTexts(p), ["Checking build."]);
  }

  // 3. Interleaved images or apptool closes streaming prose before text arrives
  {
    const p = setupPane("c-img");
    event(p, { id: 1, agent: p.id, kind: "text_delta", text: "Here is the shot.\nSTATUS: CONTINUE" });
    event(p, { id: 2, agent: p.id, kind: "images", urls: ["/api/img/1.png"] });
    event(p, { id: 3, agent: p.id, kind: "text", text: "Here is the shot.\nSTATUS: CONTINUE" });
    event(p, { id: 4, agent: p.id, kind: "done" });
    assert.deepEqual(proseTexts(p), ["Here is the shot."]);
  }

  // 4. Standalone STATUS: CONTINUE prints nothing at all
  {
    const p = setupPane("c-only-status");
    event(p, { id: 1, agent: p.id, kind: "text_delta", text: "STATUS: CONTINUE" });
    assert.deepEqual(proseTexts(p), [""]);
    event(p, { id: 2, agent: p.id, kind: "text", text: "STATUS: CONTINUE" });
    event(p, { id: 3, agent: p.id, kind: "done" });
    assert.deepEqual(proseTexts(p), []);
    assert.equal(tlOf(p).rows.length, 0);
  }

  // 5. Duplicate back-to-back text events are deduplicated
  {
    const p = setupPane("c-dup");
    event(p, { id: 1, agent: p.id, kind: "text", text: "Same reply.\nSTATUS: CONTINUE" });
    event(p, { id: 2, agent: p.id, kind: "text", text: "Same reply.\nSTATUS: CONTINUE" });
    event(p, { id: 3, agent: p.id, kind: "done" });
    assert.deepEqual(proseTexts(p), ["Same reply."]);
  }
});

test("only speak new completed replies in the active chat when Caramel is enabled", async () => {
  const { tts, stopVoice } = await import("../src/promos/voice");
  const original = globalThis.fetch, calls: any[] = [];
  const settings = { voice: "caramel-2-female", tone: "thinking", best_of: 4, speak_replies: true };
  try {
    globalThis.fetch = async (_, init) => {
      calls.push(JSON.parse(init.body as string));
      return Response.json({ ok: false });
    };
    const send = (id: string, replay: boolean) => {
      const p = setupPane(id);
      p.replay = replay;
      event(p, {id: 1, agent:id, kind:"text", text:"Done with the edit."});
      event(p, {id: 2, agent:id, kind:"done"});
    };
    tts.set({ model: true, running: false, settings: {...settings, speak_replies:false} });
    send("off", false);
    tts.set({ model: true, running: false, settings });
    send("old",true);
    send("live",false);
    assert.equal(calls.length,1);
    assert.deepEqual(calls[0], {text:"Done with the edit.",voice:settings.voice,tone:"thinking",best_of:4});
  } finally {
    globalThis.fetch = original;
    stopVoice();
    tts.set(null);
  }
});

function note(p: any, call: string, status = "done", extra = {}) {
  event(p, { kind: "apptool", agent: p.id, id: 1, tool: "memory_file", call, status,
    label: status === "running" ? "Reading notes" : "Read notes",
    summary: { verb: "Read", one: "file", many: "files" }, ...extra });
}

test("16 paginated note reads form one live group and retain each call through turn completion", () => {
  const p = setupPane();
  const pages = Array.from({ length: 16 }, (_, i) => "page-" + i);
  for (const call of pages.slice(0, 2)) {
    note(p, call, "running");
    note(p, call);
  }
  const group = p.turn.parts[0];
  assert.equal(group.k, "appgroup");
  assert.equal(group.open, false);
  const version = group.v;
  group.open = true;
  for (const call of pages.slice(2)) {
    note(p, call, "running");
    assert.equal(p.turn.parts.at(-1).status, "running");
    note(p, call);
  }
  assert.equal(p.turn.parts.length, 1);
  assert.equal(doingOf(p).now, "Thinking");
  assert.ok(group.v > version);
  assert.equal(counted(group), "Read notes · 16 times");
  assert.deepEqual(group.items.map(x => x.call), pages);
  assert.deepEqual(Object.keys(p.appCalls), []);
  event(p, { kind: "done", agent: p.id, id: 2 });
  assert.equal(p.lastTurn.parts.length, 1);
  assert.equal(p.lastTurn.parts[0], group);
  assert.equal(group.open, true);
});

test("only consecutive successful note reads group, including across invisible steps and settled thinking", () => {
  const p = setupPane();
  note(p, "a");
  event(p, { kind: "tool", agent: p.id, id: 1, label: "Running a command", call: "cmd" });
  event(p, { kind: "thinking", agent: p.id, id: 2, text: "More pages" });
  note(p, "b", "done", { links: [{ kind: "chat", id: "linked" }] });
  event(p, { kind: "tool_out", agent: p.id, id: 3, call: "cmd", tail: "output" });
  note(p, "save", "done", { label: "Saved notes", summary: { verb: "Saved", one: "file", many: "files" } });
  note(p, "c");
  note(p, "failure", "failed", { label: "Failed to read notes" });
  note(p, "d");
  event(p, { kind: "text", agent: p.id, id: 4, text: "Checking another file." });
  note(p, "e");
  event(p, { kind: "done", agent: p.id, id: 5 });
  const parts = p.lastTurn.parts;
  assert.equal(parts.find(pt => pt.k === "steps").list[0].out, "output");
  const visible = parts.filter(pt => pt.k !== "steps" && pt.k !== "thinking");
  assert.deepEqual(visible.map(pt => pt.call || pt.k), ["appgroup", "save", "c", "failure", "d", "prose", "e"]);
  assert.deepEqual(visible[0].items.map(x => x.call), ["a", "b"]);
  assert.equal(visible[0].items[1].links[0].id, "linked");
});

test("note reads finishing out of order stay in call order without hiding pending calls", () => {
  const p = setupPane();
  const calls = ["a", "b", "c", "d", "e"];
  for (const call of calls) note(p, call, "running");
  for (const call of ["e", "b", "d", "a"]) note(p, call);
  assert.deepEqual(p.turn.parts.map(pt => pt.call || pt.k), ["appgroup", "c", "appgroup"]);
  assert.equal(p.appCalls.c, p.turn.parts[1]);
  note(p, "c");
  assert.equal(p.turn.parts.length, 1);
  assert.deepEqual(p.turn.parts[0].items.map(x => x.call), calls);
});

test("note reads separated by streaming thought group once that thought disappears", () => {
  const p = setupPane();
  note(p, "one", "done", { summary: null });
  event(p, { kind: "thinking_delta", agent: p.id, id: 1, text: "Checking the next page" });
  note(p, "two");
  note(p, "three");
  assert.deepEqual(p.turn.parts.map(pt => pt.k), ["apptool", "thinking", "appgroup"]);
  event(p, { kind: "done", agent: p.id, id: 2 });
  assert.deepEqual(p.lastTurn.parts.map(pt => pt.k), ["thinking", "appgroup"]);
  assert.deepEqual(p.lastTurn.parts[1].items.map(x => x.call), ["one", "two", "three"]);
});

test("a burst of identical app failures takes one part, even before done", () => {
  const p = setupPane();
  const send = (call: string, status: string, label = "Failed to run worktree swarm", links: any[] = []) =>
    event(p, { kind: "apptool", tool: "worktree_swarm", agent: p.id, id: 0, call, status, label, links, summary: {verb:"ran", one:"swarm", many:"swarms"} });
  for (let i = 0; i < 7005; i++) {
    send(String(i), "running"); send(String(i), "failed");
  }
  assert.equal(p.turn.parts.length, 1);
  assert.equal(p.turn.parts[0].repeat, 7005);
  assert.ok(Object.keys(p.appCalls).length <= 1);
  send("different", "failed", "different");
  send("linked", "failed", "different", [{kind:"chat", id:"chat-1"}]);
  assert.equal(p.turn.parts.length, 3);
});

test("a history cursor preserves absolute user and rewind indices", () => {
  const p = setupPane();
  event(p, {kind:"history_before", agent:p.id, id:0, before:9000, users:120});
  event(p, {kind:"user", agent:p.id, id:0, text:"later"});
  assert.equal(p.lastYou.n,120);
  assert.equal(tlOf(p).rows[0].k, "earlier");
});

test("older history preserves an in-flight reply, its absolute index and its call handles", async () => {
  const p = setupPane("server~chat");
  const machines = store.get().machines;
  store.set({ machines: [{ id: "server", online: true, name: "Test server" } as any] });
  const original = globalThis.fetch;
  try {
    event(p, {kind:"history_before", id:0, agent:p.id, before:3, users:1});
    event(p, {kind:"user", id:0, agent:p.id, text:"current"});
    event(p, {kind:"apptool", id:1, agent:p.id, call:"working", status:"running", label:"Running"});
    const t = p.turn, marker = tlOf(p).rows[0];
    let finish!: () => void;
    globalThis.fetch = async (path) => {
      assert.equal(path, "/m/server/api/chat-page?chat=chat&before=3&users=1");
      await new Promise<void>((resolve) => { finish = resolve; });
      return Response.json({ok:true, events:[{kind:"user",text:"first"},{kind:"text",text:"old reply"},{kind:"done"}]});
    };
    const pending = loadOlder(marker);
    event(p, {kind:"text_delta", id:2, agent:p.id, text:"Still streaming"});
    finish();
    await pending;
    assert.deepEqual(tlOf(p).rows.filter(r => r.k === "you").map(r => [r.text,r.n]), [["first",0],["current",1]]);
    assert.equal(p.turn,t);
    assert.equal(p.userN,2);
    assert.equal(p.appCalls.working.row,t);
    assert.deepEqual(proseTexts(p),["old reply","Still streaming"]);
  } finally {
    store.set({ machines });
    globalThis.fetch = original;
  }
});

test("do not resurrect older messages after clearing the chat mid-request", async () => {
  const p = setupPane(), original = globalThis.fetch;
  try {
    event(p, {kind:"history_before", id:0, agent:p.id, before:3, users:1});
    globalThis.fetch = async () => Response.json({ok:true,events:[{kind:"user",text:"old"}]});
    const pending = loadOlder(tlOf(p).rows[0]);
    event(p, {kind:"rewound", id:1, agent:p.id});
    await pending;
    assert.equal(tlOf(p).rows.length,0);
  } finally {
    globalThis.fetch = original;
  }
});

test("an interrupted earlier reply stops streaming before insertion", async () => {
  const p = setupPane(), original = globalThis.fetch;
  try {
    event(p, {kind:"history_before", id:0, agent:p.id, before:2, users:1});
    globalThis.fetch = async () => Response.json({ok:true,events:[
      {kind:"user",text:"before"}, {kind:"text_delta",text:"Interrupted"}
    ]});
    await loadOlder(tlOf(p).rows[0]);
    const turn = tlOf(p).rows.find(r => r.k === "turn")!;
    assert.equal(turn.parts[0].streaming, false);
  } finally {
    globalThis.fetch = original;
  }
});

const turnOfPane = (p: any) => tlOf(p).rows.filter((r) => r.k === "turn").at(-1)!;

test("the clock goes on from where the turn is when the page loads inside it, and a resend does not restart it", () => {
  const p = setupPane("c-clock");
  p.busy = false;
  event(p, { id: 1, agent: p.id, kind: "busy", value: true, elapsed: 90 });
  const from = p.since;
  assert.ok(Math.abs(Date.now() - from - 90_000) < 2000);
  event(p, { id: 2, agent: p.id, kind: "busy", value: true });
  assert.equal(p.since, from);
});

test("a chat needs the user while a question or an app card is open", () => {
  const p = setupPane("c-ask");
  const say = (e: any) => event(p, { id: 1, agent: p.id, ...e });
  say({ kind: "question", card: "q", question: "Which?", state: "open" });
  say({ kind: "appcard", card: "k", title: "Allow?" });
  assert.equal(p.asking, true);
  say({ kind: "question", card: "q", question: "Which?", state: "answered" });
  assert.equal(p.asking, true);
  say({ kind: "appcard_done", card: "k", outcome: "allowed" });
  assert.equal(p.asking, false);
});

test("a card in a chat from an earlier run is over, but one from outside waits for its answer", () => {
  const p = setupPane("c-cards"), say = (e: any) => event(p, { id: 1, agent: p.id, ...e });
  p.replay = true;
  say({ kind: "appcard", card: "old", title: "Remove project" });
  assert.equal(p.asking, false);
  say({ kind: "appcard", card: "bot", title: "Remove project", outside: true });
  assert.equal(p.asking, true);
  say({ kind: "appcard_done", card: "bot", outcome: "declined" });
  assert.equal(p.asking, false);
});

test("what came of a run reads as its name and result, also in an older chat's line", () => {
  const p = setupPane("c-result");
  for (const text of ["[Cronjob: Nightly tests (ok)]\nAll 214 pass", "Backup did not work: disk is full"]) event(p, { kind: "job_result", text });
  assert.deepEqual(tlOf(p).rows.filter((x: any) => x.text).map((x: any) => x.text), ["Nightly tests: All 214 pass", "Backup did not work: disk is full"]);
});

test("a Grok question stays inert text data, separate from prose and job cards", () => {
  const p = setupPane();
  const grok = { agent: "demo", steps: [{ prompt: "Pick", options: ["A"], multi: false, custom: false }] };
  event(p, { kind: "text", text: "Pick" });
  event(p, { kind: "text", text: "Pick", grok });
  const parts = tlOf(p).rows.find(row => row.k === "turn")!.parts;
  assert.deepEqual(parts.map(pt => pt.k), ["prose", "grok"]);
  assert.deepEqual(parts[1].card, grok);
});
