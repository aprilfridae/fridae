import test from "node:test";
import assert from "node:assert/strict";
import { shortsEnabled, guideLinks, voiceOptions, voiceReady, voiceList, isElevenLabsVoice, connectionReady, inScope, scheduleBody, splitSpeech } from "../src/promos/model";
import { chatState, completed, dayGroups, lib, qualityPassed, upsert } from "../src/promos/lib";
import { replyText } from "../src/promos/voice";
import { searchSettings } from "../src/settings/search";
import { resolvePage } from "../src/settings/state";

test("Shorts is opt-in even for existing games, and either switch is sufficient", () => {
  assert.equal(shortsEnabled({}, undefined), false);
  for (const global of [false, true]) for (const project of [false, true])
    assert.equal(shortsEnabled({ shorts_panel: global }, { shorts: project }), global || project);
});
test("guide references deduplicate links, preserving queries and the plain brief", () => {
  const url = "https://www.tiktok.com/@artist/video/123?a=b";
  assert.deepEqual(guideLinks(`Open quietly. ${url} ${url}\nhttps://youtu.be/abc.`),
    { text: "Open quietly.", links: [url, "https://youtu.be/abc"] });
  assert.deepEqual(guideLinks("no link"), { text: "no link", links: [] });
});
test("Caramel preview uses a supported voice and respects quality and tone", () => {
  assert.deepEqual(voiceOptions({ voice: "af_heart", tone: "happy", best_of: 1 }), { voice: "caramel-2-female", tone: "happy", best_of: 1 });
  assert.deepEqual(voiceOptions({ voice: "caramel-2-male", tone: "thinking", best_of: 4 }), { voice: "caramel-2-male", tone: "thinking", best_of: 4 });
  assert.deepEqual(voiceOptions({ voice: "elevenlabs:21m00Tcm4TlvDq8ikWAM", tone: "normal", best_of: 4 }), { voice: "elevenlabs:21m00Tcm4TlvDq8ikWAM", tone: "normal", best_of: 4 });
  assert.equal(isElevenLabsVoice("elevenlabs:21m00Tcm4TlvDq8ikWAM"), true);
  assert.equal(isElevenLabsVoice("elevenlabs:../bad"), false);
  const elStatus = { model: false, elevenlabs: { connected: true, voices: [{ id: "elevenlabs:21m00Tcm4TlvDq8ikWAM", label: "ElevenLabs · Rachel" }] } };
  assert.equal(voiceReady(elStatus, "elevenlabs:21m00Tcm4TlvDq8ikWAM"), true);
  assert.equal(voiceReady(elStatus, "caramel-2-female"), false);
  assert.ok(voiceList(elStatus, true).some(([id]) => id === "elevenlabs:21m00Tcm4TlvDq8ikWAM"));
  assert.ok(searchSettings("elevenlabs").some(h => h.page === "connections" && h.target === "set-elevenlabs"));
  const long = "Hello. ".repeat(1500).trim(), parts = splitSpeech(long);
  assert.ok(parts.every(s => s.length <= 4000));
  assert.equal(parts.join(" "), long);
});
test("missing platform credentials do not count as authenticated", () => {
  assert.equal(connectionReady({ connected: false, has_token: true }), false);
  assert.equal(connectionReady({ connected: true, has_token: false }), false);
  assert.equal(connectionReady({ connected: true, has_token: true }), true);
});
test("scope excludes unassigned and other projects", () => {
  const nav = {chat:"a", proj:"/one"};
  assert.equal(inScope("chat", nav, "b", "/one"), false);
  assert.equal(inScope("project", nav, "b", "/one"), true);
  assert.equal(inScope("project", nav, "a", ""), false);
  assert.equal(inScope("all", nav, "b", "/two"), true);
});
test("scheduling keeps server file paths, never a tokenised player URL", () => {
  const card = {id:"one", agent:"chat", video:"/work/video.mp4"};
  const item = scheduleBody(card, "One", "youtube", "later", "caption", "direct");
  assert.equal(item.video_path, card.video);
  assert.equal(item.chat_id, "chat");
  assert.equal(item.action, "schedule");
  assert.equal(scheduleBody({...card,video:"/media/promo/one/video?t=secret"}, "One", "tiktok", "", "", "inbox").video_path, "");
});

test("the sidebar and player agree on quality for legacy and current cards", () => {
  assert.equal(qualityPassed({id:"old", check:{passed:true}}), true);
  assert.equal(qualityPassed({id:"new", checks:{ok:true}}), true);
  assert.equal(qualityPassed({id:"mixed", checks:{passed:true}}), true);
  assert.equal(qualityPassed({id:"other", check:{ok:true}}), true);
  assert.equal(qualityPassed({id:"review", check:{passed:false, ok:true}}), false);
  assert.equal(qualityPassed({id:"missing"}), false);
});
test("an existing chat's earlier short and previous turn cannot complete a new job", () => {
  const job = { agent: "x", project: "/project", title: "Second", at: Date.now(), previous: ["one"] };
  upsert({id:"one", agent:"x", mtime:1});
  assert.equal(completed(job), undefined);
  assert.equal(chatState({started:true, last:"Done"} as any, job.at), "Starting");
  upsert({id:"two", agent:"y", mtime:2});
  assert.equal(completed(job), undefined);
  upsert({id:"three", agent:"x", mtime:3});
  assert.equal(completed(job)?.id, "three");
  lib.get().clear();
});
test("library groups finished shorts by local day", () => {
  const now = new Date(2026,11,18,8).getTime();
  const cards = [0,1].map(i => ({id:String(i),mtime:(now - i * 86400000)/1000}));
  assert.deepEqual(dayGroups(cards,now).map(([day]) => day), ["Today","Yesterday"]);
});
test("speech ignores partial replies, tool output and private thinking", () => {
  assert.equal(replyText([{k:"prose",text:"Ready"}, {k:"steps",text:"logs"}, {k:"thinking",text:"draft"},
    {k:"prose",text:"still working",streaming:true}]),"Ready");
});
test("publishing accounts are searchable separately from AI sign-in", () => {
  assert.equal(resolvePage("connections"),"connections");
  assert.equal(searchSettings("TikTok")[0].page,"connections");
  assert.equal(searchSettings("Caramel")[0].target,"set-engine");
  assert.equal(searchSettings("shorts panel")[0].page,"general");
  assert.equal(searchSettings("AI accounts")[0].page,"ais");
});
