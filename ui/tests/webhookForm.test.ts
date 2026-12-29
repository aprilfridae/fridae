import assert from "node:assert/strict";
import { test } from "node:test";
import { came, forGithub, GITHUB, githubOf, inboundPayload, NEW_WEBHOOK } from "../src/agents/webhookForm";

const form = { ...NEW_WEBHOOK, name: " CI " };

test("a webhook for a task is sent as before, with nothing of a routine's", () => {
  assert.deepEqual(inboundPayload({ ...form, project: "/p/a", filters: "action = opened" }), {
    action: "create_inbound", name: "CI", agent_id: null, priority: "normal", project: "/p/a", prompt_template: "Handle incoming webhook event:\n\n{{payload}}",
  });
  assert.equal(inboundPayload({ ...form, prompt: "  " }).prompt_template, "{{payload}}");
});

test("a webhook for a routine sends its rules, and nothing of a task's", () => {
  assert.deepEqual(inboundPayload({ ...form, project: "/p/a", routine: "rt-1", filters: "event = push\n\n  ref = refs/heads/main ", merge: "60", mergeBy: " ref ", sameBy: "", age: "0" }), {
    action: "create_inbound", name: "CI", routine_id: "rt-1", prompt_template: "Handle incoming webhook event:\n\n{{payload}}",
    filters: ["event = push", "ref = refs/heads/main"], replay_key: null, coalesce_seconds: 60, coalesce_key: "ref", max_age_minutes: 0,
  });
  assert.equal(inboundPayload({ ...form, routine: "rt-1", merge: "0", mergeBy: "ref" }).coalesce_key, null, "nothing merges, so nothing to merge by");
});

test("a delivery says in words what came of it", () => {
  const d = (status: string, note: string | null = null) => came({ at: 1, event: "push", id: "g", status, note });
  assert.deepEqual(d("started"), ["Started the routine", "ok"]);
  assert.deepEqual(d("duplicate"), ["Came before, not run again", ""]);
  assert.deepEqual(d("filtered", "action = opened"), ["Left out, it needs action = opened", ""]);
  assert.deepEqual(came({ at: 1, event: "ping", id: "g", status: "filtered", note: "GitHub's hello: the webhook works." }), ["GitHub's hello: the webhook works.", "ok"]);
  assert.deepEqual(d("failed", "No such folder."), ["Could not start: No such folder.", "is-err"]);
  assert.deepEqual(d("something new"), ["something new", ""], "a newer server's word is shown as it is");
});

test("a choice for GitHub fills in the filters, and is still shown as chosen until they are changed", () => {
  const f = { ...form, routine: "rt-1", ...forGithub("checks") };
  assert.deepEqual(inboundPayload(f).filters, ["event = check_suite", "check_suite.conclusion = failure | timed_out"]);
  assert.equal(githubOf(f.filters), "checks");
  assert.equal(githubOf(f.filters + "\nrepository.private = true"), "");
  assert.deepEqual([forGithub("").filters, githubOf("")], ["", ""]);
  for (const g of GITHUB) assert.ok(g.filters.startsWith("event = ") && g.tick, g.id);
});
