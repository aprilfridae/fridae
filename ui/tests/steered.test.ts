// What stays in view when a message is steered into a turn.
import { test } from "node:test";
import assert from "node:assert/strict";
import { event, tlOf } from "../src/chat/chatStore.ts";
import { setChatHost } from "../src/chat/host.ts";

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

const turnsOf = (p: any) => tlOf(p).rows.filter((r: any) => r.k === "turn");

test("a message steered in while a command runs keeps the live line under it", () => {
  const p = setupPane("c-steered");
  event(p, { id: 1, kind: "user", text: "Build it" });
  event(p, { id: 2, kind: "busy", value: true });
  event(p, { id: 3, kind: "thinking_delta", text: "Checking" });
  event(p, { id: 4, kind: "tool", label: "Running a command", detail: "cargo build", call: "c1" });
  event(p, { id: 5, kind: "user", text: "Use blue", steered: true });
  const rows = tlOf(p).rows, last = rows[rows.length - 1];
  assert.equal(last.k, "turn", "a row for what it does now follows the message");
  assert.equal(p.turn, last);
  assert.equal(p.now, "Running a command");
  // the command's output still belongs to its own step, above the message
  event(p, { id: 6, kind: "tool_out", call: "c1", tail: "Finished" });
  const step = turnsOf(p)[0].parts.flatMap((x: any) => x.list || [])[0];
  assert.equal(step.out, "Finished");
  event(p, { id: 7, kind: "thinking_delta", text: "Blue, then" });
  assert.equal(p.turn, last, "and what it thinks next goes there");
  assert.deepEqual(turnsOf(p).map((t: any) => t.parts.filter((x: any) => x.k === "thinking").map((x: any) => [x.text, !!x.streaming])), [[["Checking", false]], [["Blue, then", true]]]);
});

test("a message steered in at the very end leaves no empty row", () => {
  const p = setupPane("c-steered-late");
  event(p, { id: 1, kind: "user", text: "Build it" });
  event(p, { id: 2, kind: "busy", value: true });
  event(p, { id: 3, kind: "text", text: "Built." });
  event(p, { id: 4, kind: "user", text: "Use blue", steered: true });
  event(p, { id: 5, kind: "done" });
  assert.equal(turnsOf(p).length, 1);
});

test("the files of a message steered in stand with it", () => {
  const p = setupPane("c-steered-files");
  event(p, { id: 1, kind: "user", text: "Build it" });
  event(p, { id: 2, kind: "busy", value: true });
  event(p, { id: 3, kind: "user", text: "Like this", steered: true, images: ["/att/a.png"], files: ["notes.txt"], voice: [], att: ["a.png", "n.txt"] });
  const you = tlOf(p).rows.filter((r: any) => r.k === "you").pop() as any;
  assert.deepEqual([you.text, you.images, you.files, you.downloads], ["Like this", ["/att/a.png"], ["notes.txt"], ["/att/n.txt"]]);
});
