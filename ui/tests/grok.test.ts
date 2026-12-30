import assert from "node:assert/strict";
import test from "node:test";
import { canvasLinks, questionSteps, replyText } from "../src/chat/grok";

test("only complete Grok Canvas links become Page cards", () => {
  const link = "https://cursor.com/canvas/" + "a".repeat(42) + "/12345678-1234-1234-1234-123456789abc";
  assert.deepEqual(canvasLinks("Read [Plan](" + link + ") " + link), [{ title: "Plan", url: link }]);
  for (const wrong of [link.replace(".com", ".com.evil"), link + "/other", link + "?token=test", link.replace("https", "http")])
    assert.deepEqual(canvasLinks(wrong), []);
});

test("validate persisted questions, preserve multiple choices and step order", () => {
  const steps = [{ prompt: "Format", options: ["A", "B"], multi: true, custom: false }, { prompt: "Name", options: ["C"], custom: true, multi: false }];
  assert.deepEqual(questionSteps({ steps }), steps);
  assert.deepEqual(questionSteps({ steps: [{ options: [{}] }] }), []);
  assert.equal(replyText(steps, [[0,1],[]], ["", "Other"]), "Format — A, B\nName — Other");
  assert.equal(replyText(steps, [[0],[]], ["", ""]), "");
});

import { legacyGrok, grokAgent } from "../src/chat/grok";
test("only Fridae's exact old placeholder offers transcript lookup", () => {
  const old = "It sent something fridae cannot show (attachment). Have a look in Grok Bot.";
  assert.ok(legacyGrok(old));
  assert.ok(!legacyGrok("Example: " + old));
  const agent = "11111111-2222-3333-4444-555555555555";
  assert.ok(grokAgent(agent) && !grokAgent(agent + "&redirect=bad"));
});
