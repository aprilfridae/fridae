import test from "node:test";
import assert from "node:assert/strict";
import { dayTime, dayTimeIn, dayTimeShort, postsOf, postTotals, shelf, whenOf } from "../src/promos/library";
import type { Card } from "../src/promos/lib";
import type { Connection, Schedule } from "../src/promos/model";
import { engagement, fmtCount, fmtRate, isSocialPick, pickPlatform, socialPick, summarizeSocials, SOCIAL, type SocialRecord } from "../src/usage/socialStats";
import { dayStarts } from "../src/usage/usage";
import { engineOf, pickGuide, shortsSendOpts, voiceLine } from "../src/chat/shortsPicks";
import { guides } from "../src/promos/data";
import { lib, loadPromos } from "../src/promos/lib";
import { store } from "../src/store";

const post = (short: string, account: string, status: string, extra: Partial<Schedule> = {}): Schedule => ({
  id: `${short}:${account}`, short_id: short, short_title: short, platform: account.split("-")[0] === "yt" ? "youtube" : account.split("-")[0] === "ig" ? "instagram" : "tiktok",
  handle: "@" + account, account, publish_at: "2026-12-20T09:00:00.000Z", status, ...extra,
});
const cards = (...list: Card[]) => new Map(list.map((c) => [c.id, c]));

test("a short sits in exactly one tab: live anywhere is Posted, anything waiting is Scheduled, else Ready", () => {
  const items = [post("a", "yt-1", "posted"), post("a", "tt-1", "failed"), post("b", "yt-1", "scheduled"), post("c", "ig-1", "posting"), post("d", "tt-1", "failed")];
  assert.equal(postsOf(items, "a").state, "posted");
  assert.equal(postsOf(items, "b").state, "scheduled");
  assert.equal(postsOf(items, "c").state, "scheduled");
  assert.equal(postsOf(items, "d").state, "scheduled");
  assert.equal(postsOf(items, "e").state, "ready");
  const a = postsOf(items, "a");
  assert.deepEqual([a.all.length, a.posted.length, a.failed.length], [2, 1, 1]);
});

test("the tab counts add up to All, for every account and for one", () => {
  const lib = cards({ id: "a", title: "Low tide", mtime: 4 }, { id: "b", title: "Dunes", mtime: 3 }, { id: "c", title: "Harbour", mtime: 2 }, { id: "d", title: "Night market", mtime: 1 });
  const items = [post("a", "yt-1", "posted"), post("a", "tt-1", "scheduled"), post("b", "yt-1", "scheduled"), post("c", "tt-1", "posted")];
  const every = shelf(lib, items, "", "");
  assert.deepEqual([every.all.length, every.ready.length, every.scheduled.length, every.posted.length], [4, 1, 1, 2]);
  assert.equal(every.ready.length + every.scheduled.length + every.posted.length, every.all.length);
  /* on one account a short counts by what happened there; shorts sent nowhere stay, since they can still go to it */
  const tt = shelf(lib, items, "tt-1", "");
  assert.deepEqual(tt.all.map((e) => e.card.id).sort(), ["a", "c", "d"]);
  assert.deepEqual(tt.scheduled.map((e) => e.card.id), ["a"]);
  assert.deepEqual(tt.posted.map((e) => e.card.id), ["c"]);
  assert.deepEqual(tt.ready.map((e) => e.card.id), ["d"]);
  assert.equal(tt.ready.length + tt.scheduled.length + tt.posted.length, tt.all.length);
});

test("search looks at the name, the caption and the style guide", () => {
  const lib = cards({ id: "a", title: "Low tide", caption_text: "Salt on everything" }, { id: "b", title: "Dunes", guide_name: "Quiet travel" }, { id: "c", title: "Harbour" });
  assert.deepEqual(shelf(lib, [], "", "  SALT ").all.map((e) => e.card.id), ["a"]);
  assert.deepEqual(shelf(lib, [], "", "quiet").all.map((e) => e.card.id), ["b"]);
  assert.deepEqual(shelf(lib, [], "", "harb").all.map((e) => e.card.id), ["c"]);
  assert.equal(shelf(lib, [], "", "nothing like this").all.length, 0);
});

test("scheduled shorts list soonest first, posted ones newest first, and totals sum every live post", () => {
  const lib = cards({ id: "a" }, { id: "b" }, { id: "c" }, { id: "d" });
  const items = [
    post("a", "yt-1", "scheduled", { publish_at: "2026-12-22T09:00:00.000Z" }), post("b", "yt-1", "scheduled", { publish_at: "2026-12-21T09:00:00.000Z" }),
    post("c", "yt-1", "posted", { posted_at: "2026-12-10T09:00:00.000Z", stats: { views: 1000, likes: 50, comments: 5, shares: 2 } }),
    post("c", "tt-1", "posted", { posted_at: "2026-12-11T09:00:00.000Z", stats: { views: 400, likes: 20, comments: 1, shares: 0 } }),
    post("d", "yt-1", "posted", { posted_at: "2026-12-15T09:00:00.000Z" }),
  ];
  const s = shelf(lib, items, "", "");
  assert.deepEqual(s.scheduled.map((e) => e.card.id), ["b", "a"]);
  assert.deepEqual(s.posted.map((e) => e.card.id), ["d", "c"]);
  assert.deepEqual(postTotals(postsOf(items, "c").posted), { views: 1400, likes: 70, comments: 6, shares: 2, posts: 2 });
  assert.deepEqual(postTotals([]), { views: 0, likes: 0, comments: 0, shares: 0, posts: 0 });
  assert.equal(whenOf(items[2]), Date.parse("2026-12-10T09:00:00.000Z"));
});

test("a tile says when in few enough letters to sit beside three platform marks; the inspector spells it out", () => {
  const at = (days: number) => { const d = new Date(); d.setDate(d.getDate() + days); d.setHours(10, 30, 0, 0); return d.getTime(); };
  const time = new Date(at(0)).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  const weekday = (ms: number) => new Date(ms).toLocaleDateString([], { weekday: "short" });
  assert.equal(dayTimeShort(at(0)), "Today " + time);
  assert.equal(dayTimeShort(at(1)), `${weekday(at(1))} ${time}`, "tomorrow goes by its weekday on a tile");
  assert.equal(dayTimeShort(at(6)), `${weekday(at(6))} ${time}`);
  assert.equal(dayTimeShort(at(7)), `${new Date(at(7)).toLocaleDateString([], { day: "numeric", month: "short" })}, ${time}`, "a week out it is the date");
  assert.equal(dayTimeShort(at(-1)), `${new Date(at(-1)).toLocaleDateString([], { day: "numeric", month: "short" })}, ${time}`, "a time gone by is a date too");
  assert.ok(!/Tomorrow|Yesterday/.test([-1, 0, 1, 2].map((n) => dayTimeShort(at(n))).join(" ")), "the long day names stay off tiles");
  assert.equal(dayTime(at(1)), "Tomorrow " + time);
  assert.equal(dayTimeIn(at(1)), "tomorrow " + time);
  assert.equal(dayTimeShort(0), "");
});

test("Stats picks name All socials or one service", () => {
  assert.equal(isSocialPick(SOCIAL), true);
  assert.equal(isSocialPick(socialPick("youtube")), true);
  assert.equal(isSocialPick("all"), false);
  assert.equal(isSocialPick("claude"), false);
  assert.equal(pickPlatform(socialPick("tiktok")), "tiktok");
  assert.equal(pickPlatform(SOCIAL), "");
});

test("social numbers read short and never invent a rate", () => {
  assert.deepEqual([0, 999, 1000, 12482, 99949, 99950, 482300, 1250000, 12500000].map(fmtCount), ["0", "999", "1k", "12.5k", "99.9k", "100k", "482k", "1.3M", "13M"]);
  assert.equal(engagement({ views: 0, likes: 3, comments: 0, shares: 0, posts: 1 }), null);
  assert.equal(fmtRate(null), "–");
  assert.equal(fmtRate(engagement({ views: 1000, likes: 60, comments: 10, shares: 5, posts: 1 })), "7.5%");
  assert.equal(fmtRate(12.4), "12%");
});

test("All socials sums every connected account by service; one service splits by account", () => {
  const accounts: Connection[] = [
    { id: "yt-1", platform: "youtube", name: "YouTube", connected: true, handle: "@one" }, { id: "yt-2", platform: "youtube", name: "YouTube", connected: true, handle: "@two" },
    { id: "tt-1", platform: "tiktok", name: "TikTok", connected: true, handle: "@three" },
  ];
  const starts = dayStarts(7), today = starts[starts.length - 1], old = starts[0] - 86400;
  const rec = (t: number, account: string, short: string, views: number, posts = 0): SocialRecord => ({ t, account, short, views, likes: views / 10, comments: 0, shares: 0, posts });
  const records = [rec(today, "yt-1", "a", 100, 1), rec(today, "yt-2", "a", 300), rec(starts[2], "tt-1", "b", 1000, 1), rec(old, "yt-1", "a", 9999), rec(today, "gone", "a", 5000)];
  const all = summarizeSocials(records, accounts, 7, "", "views");
  assert.equal(all.all.views, 1400);                      /* nothing older than the window, nothing from an account that is gone */
  assert.equal(all.today.views, 400);
  assert.deepEqual(all.platforms.map(([p, t]) => [p, t.views]), [["tiktok", 1000], ["youtube", 400]]);
  assert.deepEqual(all.accounts.map(([id]) => id), ["yt-1", "yt-2", "tt-1"]);
  assert.deepEqual(all.shorts.map((s) => [s.id, s.tot.views, s.accounts.length]), [["b", 1000, 1], ["a", 400, 2]]);
  assert.equal(all.activeDays, 2);
  assert.equal(all.days.reduce((n, d) => n + Object.values(d).reduce((m, t) => m + t.views, 0), 0), all.all.views);
  const yt = summarizeSocials(records, accounts, 7, "youtube", "views");
  assert.equal(yt.all.views, 400);
  assert.deepEqual(yt.accounts.map(([id, t]) => [id, t.views]), [["yt-1", 100], ["yt-2", 300]]);
  assert.deepEqual(Object.keys(yt.days[yt.days.length - 1]).sort(), ["yt-1", "yt-2"]);
  const empty = summarizeSocials([], accounts, 7, "instagram", "views");
  assert.deepEqual([empty.all.views, empty.accounts.length, empty.shorts.length, empty.activeDays], [0, 0, 0, 0]);
});

test("the composer names a voice the way the inspector does", () => {
  assert.equal(voiceLine("none", null), "No voice");
  assert.equal(voiceLine("supertonic-1", null), "Supertonic 3 · Voice 2");
  assert.equal(engineOf("supertonic-4"), "supertonic");
  assert.equal(engineOf("caramel-2-male"), "caramel");
  assert.equal(engineOf("elevenlabs:21m00Tcm4TlvDq8ikWAM"), "elevenlabs");
});

test("deleting the last style guide clears shorts_guide and errors propagate from resource.request", async () => {
  const prevFetch = globalThis.fetch;
  try {
    store.set({ projects: [{ path: "/p/shorts", name: "Shorts", shorts: true }] } as any);
    pickGuide("/p/shorts", "g-deleted");

    // Before guides are loaded, saved pick is preserved
    assert.equal(guides.loaded(), false);
    assert.equal(shortsSendOpts("/p/shorts").shorts_guide, "g-deleted");

    // Server returns error: request() must return the error object (not undefined)
    globalThis.fetch = (async () => ({ status: 200, json: async () => ({ ok: false, error: "Guide locked" }) })) as any;
    const fail = await guides.request({ action: "delete", id: "g-deleted" });
    assert.equal(fail?.ok, false);
    assert.equal(fail?.error, "Guide locked");

    // Server returns empty list after deleting last guide -> loaded() becomes true and shorts_guide clears to ""
    globalThis.fetch = (async () => ({ status: 200, json: async () => ({ ok: true, guides: [] }) })) as any;
    const ok = await guides.request();
    assert.equal(ok?.ok, true);
    assert.equal(guides.loaded(), true);
    assert.equal(shortsSendOpts("/p/shorts").shorts_guide, "");

    // loadPromos prunes deleted cards absent from server response
    lib.get().set("gone-1", { id: "gone-1", title: "Deleted" });
    globalThis.fetch = (async () => ({ status: 200, json: async () => ({ ok: true, cards: [{ id: "keep-1", title: "Live", mtime: 5 }] }) })) as any;
    await loadPromos();
    assert.equal(lib.get().has("gone-1"), false);
    assert.equal(lib.get().has("keep-1"), true);
  } finally {
    globalThis.fetch = prevFetch;
  }
});
