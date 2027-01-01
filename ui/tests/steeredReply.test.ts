// Claude's public updates arrive as complete text. Only the ordinary reply streams.
import { test } from "node:test";
import assert from "node:assert/strict";
import { event, tlOf, type Part } from "../src/chat/chatStore.ts";
import { doingOf, sumOf, turnRows } from "../src/chat/doing.ts";
import { setChatHost } from "../src/chat/host.ts";

function setupPane(id: string, snapshot: any[] = []) {
  const p: any = { id, ai: "claude", xps: {}, busy: false };
  setChatHost({
    agents: new Map([[id, p]]), current: id, view: "chat", status: {}, bootMark: snapshot.length,
    isHelper: () => false, isGameProj: () => false,
    aiName: () => "Claude", chatAi: (pane: any) => pane.ai,
  });
  let seq = 0;
  function send(...events: any[]) {
    for (const e of events) event(p, { ...e, id: ++seq, agent: id });
  }
  send(...snapshot);
  return { p, send };
}

const restored = { kind: "agent_new", ai: "claude", restored: true };
const request = { kind: "user", text: "Build and test the example." };
const busy = { kind: "busy", value: true };
const built = { kind: "text", text: "The build passed." };
const question = { kind: "user", text: "What is left?", steered: true };
const reply = { kind: "text", text: "Only the tests. I’ll run them now." };
const tool = { kind: "tool", label: "Running a command", detail: "cargo test", call: "test-1" };
const output = { kind: "tool_out", call: tool.call, tail: "3 passed", end: true };
const result = { kind: "text", text: "All three tests passed.\nSTATUS: DONE" };
const done = { kind: "done" };

const visible = (turn: any): Part[] => turn.parts.filter((pt: Part) => pt.k !== "thinking" || pt.streaming || pt.text);

function checkTranscript(p: any, ...afterReply: string[]) {
  const rows = tlOf(p).rows;
  assert.deepEqual(rows.map(r => r.k), ["you", "turn", "you", "tag", "turn"]);
  assert.deepEqual(rows.filter(r => r.k === "you").map(r => r.text), [request.text, question.text]);
  const turns = rows.filter(r => r.k === "turn");
  assert.deepEqual(turns.map(t => visible(t).map((pt: Part) => pt.k === "prose" ? pt.text : pt.k)),
    [[built.text], [reply.text, ...afterReply]]);
  assert.ok(!visible(turns[1])[0].streaming, "the public reply is complete");
  return turns[1];
}

function checkRunning(p: any) {
  assert.equal(p.busy, true);
  assert.equal(p.turn, checkTranscript(p, "steps"));
  assert.equal(doingOf(p).now, "Running cargo test");
  assert.equal(sumOf(turnRows(p)), "ran 1 command");
}

function checkOutput(p: any) {
  assert.equal(p.busy, true);
  const turn = checkTranscript(p, "steps");
  assert.equal(p.turn, turn);
  const step = visible(turn)[1].list[0];
  assert.deepEqual([step.call, step.out, step.over], [tool.call, output.tail, true]);
  const status = doingOf(p);
  assert.deepEqual([status.now, status.last], ["Going over the result", output.tail]);
}

function checkFinished(p: any) {
  const turn = checkTranscript(p, "steps", "All three tests passed.");
  assert.ok(!turn.parts.some((pt: Part) => pt.streaming));
  assert.equal(p.busy, false);
  assert.equal(p.turn, null);
  assert.equal(p.last, "Finished");
}

test("Claude answers a steered question before the next tool and keeps working", () => {
  const { p, send } = setupPane("c-steered-reply");
  send(request, busy, built);
  assert.equal(p.busy, true);
  send(question);
  const turn = p.turn;
  send({ kind: "thinking_meta", tokens: 0 }, reply);
  assert.equal(checkTranscript(p), turn);
  assert.equal(p.turn, turn);
  assert.equal(p.busy, true);
  assert.equal(doingOf(p).now, "Thinking");

  send(tool);
  checkRunning(p);
  send(output);
  checkOutput(p);
  send({ kind: "text_delta", text: "All three" });
  assert.equal(checkTranscript(p, "steps", "All three"), turn);
  assert.equal(visible(turn)[2].streaming, true);
  send(result);
  assert.equal(checkTranscript(p, "steps", "All three tests passed."), turn);
  assert.equal(visible(turn)[2].streaming, false);
  send(done);
  checkFinished(p);
});

test("an active reload keeps the steered reply and accepts live output and prose once", () => {
  // replay_for_page reopens a busy turn immediately after the latest user message.
  const { p, send } = setupPane("c-steered-active", [
    restored, request, built, question, { ...busy, elapsed: 30 }, { kind: "starting", phase: null }, reply, tool,
  ]);
  checkRunning(p);
  send(output);
  checkOutput(p);
  send({ kind: "text_delta", text: "All three tests passed." }, result, done);
  checkFinished(p);
});

test("a completed reload keeps both answers once without live deltas or tool output", () => {
  // Recent history keeps just the tool marker for a finished turn.
  const { p } = setupPane("c-steered-finished", [
    restored, request, built, question, reply, { kind: "tool", label: tool.label }, result, done,
  ]);
  checkFinished(p);
});
