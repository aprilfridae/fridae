import { test } from "node:test";
import assert from "node:assert/strict";
import { mine, named, offered, says, type Account, type App } from "../src/apps/model";
import { find } from "../src/console/book";
import { searchSettings } from "../src/settings/search";

const app = (slug: string, name: string, line = ""): App => ({ slug, name, line });
const all = [app("gmail", "Gmail", "Read and send email"), app("googlecalendar", "Google Calendar", "Read and create events"), app("slack", "Slack", "Post updates"), app("outlook", "Outlook", "Email and calendar")];
const on: Account = { id: "a", label: "", state: "on" }, out: Account = { id: "b", label: "Work", state: "out" }, waits: Account = { id: "c", label: "", state: "waiting" };

test("what needs a hand comes first, and an app the list lacks still has a name", () => {
  const l = mine({ slack: [on], gmail: [out], my_crm: [waits], googlecalendar: [], outlook: [on] }, all);
  assert.deepEqual(l.map((x) => x.app.name), ["Gmail", "My Crm", "Outlook", "Slack"]);
  assert.equal(named("google_maps", all).name, "Google Maps");
});

test("only what is not connected is offered, and a search puts names before what they do", () => {
  assert.deepEqual(offered(all, { slack: [on] }, "").map((a) => a.slug), ["gmail", "googlecalendar", "outlook"]);
  assert.deepEqual(offered(all, {}, "calendar").map((a) => a.slug), ["googlecalendar", "outlook"]);
  assert.deepEqual(offered(all, {}, " GoogleCal ").map((a) => a.slug), ["googlecalendar"]);
  assert.deepEqual(offered(all, {}, "email").map((a) => a.slug), ["gmail", "outlook"]);
  assert.deepEqual(offered(all, {}, "zzz"), []);
});

test("an app's line says how it stands", () => {
  assert.deepEqual(says([on]), { text: "Connected", bad: false });
  assert.equal(says([{ ...on, label: "Home" }]).text, "Connected · Home");
  assert.ok(says([out]).bad && /sign in again/.test(says([out]).text));
  assert.match(says([waits]).text, /^Waiting/);
  assert.deepEqual(says([on, out]), { text: "1 of 2 accounts signed out", bad: true });
  assert.deepEqual(says([on, on]), { text: "2 accounts", bad: false });
});

test("it is found by the words people use, in Settings and on a server's page, and the old one is gone", () => {
  for (const look of [(q: string) => searchSettings(q), find]) {
    for (const q of ["gmail", "integrations", "connected apps"]) assert.ok(look(q).some((h) => h.page === "apps" && h.target === "set-apps"), q);
    assert.ok(!look("webhooks").some((h) => h.target === "set-connections"));
  }
});
