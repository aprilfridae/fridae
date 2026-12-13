import { test } from "node:test";
import assert from "node:assert/strict";
import { tasksForAgent, plansForAgent, toSchedule, scheduleDraft } from "../src/routines/agentWorkModel.ts";

test("jobs belong to one peer, with the current claimant taking precedence", () => {
  const jobs: any[] = [
    { id: "a", agent_id: "mira" },
    { id: "b", agent_id: "mira", claimed_by: "jules" },
    { id: "c", claimed_by: " mira " },
    { id: "d", agent_id: "jules", claimed_by: " " },
    { id: "e" },
  ];
  assert.deepEqual(tasksForAgent(jobs, "mira").map(j => j.id), ["a", "c"]);
  assert.deepEqual(tasksForAgent(jobs, "jules").map(j => j.id), ["b", "d"]);
  assert.deepEqual(tasksForAgent(jobs, "mira", true).map(j => j.id), ["a", "c", "e"]);
  assert.deepEqual(tasksForAgent(jobs, ""), []);
});

test("plans stay scoped when switching agents, including disabled plans and legacy schedules", () => {
  const plans: any[] = [{ agent_id: "mira", enabled: false }, { agent_id: "jules" }, { agent_id: " " }];
  assert.deepEqual(plansForAgent(plans, "mira"), [plans[0]]);
  assert.deepEqual(plansForAgent(plans, "jules", true), [plans[1], plans[2]]);
  assert.deepEqual(plansForAgent(plans, ""), []);
});

test("plan edits round-trip every supported schedule without changing its execution time", () => {
  for (const schedule of [
    { kind: "daily", hour: 0, minute: 5, days: [] },
    { kind: "weekly", hour: 23, minute: 59, days: [0, 2, 6] },
    { kind: "interval", every_minutes: 120 },
    { kind: "cron", expr: "0 9 * * 1-5" },
    { kind: "once", at: 2012345640 },
    { kind: "manual" },
  ] as const) {
    assert.deepEqual(toSchedule(scheduleDraft(schedule as any), 1000), schedule);
  }
});

test("an incomplete or past plan cannot silently become a different schedule", () => {
  const draft = scheduleDraft();
  for (const minutes of ["", "0", "-1", "1.5", "43201"]) {
    assert.equal(toSchedule({ ...draft, kind: "interval", minutes }), null);
  }
  assert.equal(toSchedule({ ...draft, kind: "daily", time: "" }), null);
  assert.equal(toSchedule({ ...draft, kind: "weekly", days: [] }), null);
  assert.equal(toSchedule({ ...draft, kind: "cron", expr: " " }), null);
  assert.equal(toSchedule({ ...draft, kind: "once", once: "2023-03-01T09:00" }, 2000000000), null);
});
