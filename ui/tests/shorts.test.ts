import test from "node:test";
import assert from "node:assert/strict";
import { shortsEnabled, guideLinks, voiceOptions, defaultVoiceOptions, voiceReady, voiceList, voiceShortLabel, isSupertonicVoice, isElevenLabsVoice, NO_VOICE, connectionReady, isDraft, scheduleBody, splitSpeech } from "../src/promos/model";
import { cardSourceLabel, formatTimestamp, qualityPassed } from "../src/promos/lib";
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
  assert.ok(searchSettings("elevenlabs").some(h => h.page === "shorts" && h.target === "set-elevenlabs"));
  const long = "Hello. ".repeat(1500).trim(), parts = splitSpeech(long);
  assert.ok(parts.every(s => s.length <= 4000));
  assert.equal(parts.join(" "), long);
});
test("missing platform credentials do not count as authenticated", () => {
  assert.equal(connectionReady({ connected: false, has_token: true }), false);
  assert.equal(connectionReady({ connected: true, has_token: false }), false);
  assert.equal(connectionReady({ connected: true, has_token: true }), true);
});
test("scheduling keeps server file paths, never a tokenised player URL", () => {
  const card = {id:"one", agent:"chat", video:"/work/video.mp4"};
  const item = scheduleBody(card, "One", ["yt-a", "tt-b"], "2026-12-20T09:00:00.000Z", "caption", "A title");
  assert.equal(item.video_path, card.video);
  assert.equal(item.chat_id, "chat");
  assert.equal(item.action, "schedule");
  assert.deepEqual(item.accounts, ["yt-a", "tt-b"]);
  assert.equal(item.title, "A title");
  assert.equal(item.tiktok_mode, "direct");
  const now = scheduleBody({...card,video:"/media/promo/one/video?t=secret"}, "One", ["tt-b"], "", "x".repeat(3000), "", "inbox");
  assert.equal(now.video_path, "");
  assert.equal(now.action, "publish_now");
  assert.equal(now.tiktok_mode, "inbox");
  assert.equal(now.caption.length, 2200);
});
test("an expired sign-in cannot post, and only a TikTok inbox post is a draft", () => {
  assert.equal(connectionReady({ connected: true, has_token: true, expired: true }), false);
  assert.equal(isDraft({ platform: "tiktok", tiktok_mode: "inbox" }), true);
  assert.equal(isDraft({ platform: "tiktok", tiktok_mode: "direct" }), false);
  assert.equal(isDraft({ platform: "youtube", tiktok_mode: "inbox" }), false);
});

test("the sidebar and player agree on quality for legacy and current cards", () => {
  assert.equal(qualityPassed({id:"old", check:{passed:true}}), true);
  assert.equal(qualityPassed({id:"new", checks:{ok:true}}), true);
  assert.equal(qualityPassed({id:"mixed", checks:{passed:true}}), true);
  assert.equal(qualityPassed({id:"other", check:{ok:true}}), true);
  assert.equal(qualityPassed({id:"review", check:{passed:false, ok:true}}), false);
  assert.equal(qualityPassed({id:"missing"}), false);
});
test("speech ignores partial replies, tool output and private thinking", () => {
  assert.equal(replyText([{k:"prose",text:"Ready"}, {k:"steps",text:"logs"}, {k:"thinking",text:"draft"},
    {k:"prose",text:"still working",streaming:true}]),"Ready");
});
test("Supertonic 3, No voice, and general Shorts metadata helpers work cleanly", () => {
  assert.equal(isSupertonicVoice("supertonic-0"), true);
  assert.equal(isSupertonicVoice("supertonic-9"), true);
  assert.equal(isSupertonicVoice("supertonic-10"), false);
  assert.deepEqual(voiceOptions({ voice: "supertonic-3", tone: "normal", best_of: 4 }), { voice: "supertonic-3", tone: "normal", best_of: 4 });
  assert.equal(voiceReady({ model: false, supertonic: true }, "supertonic-0"), true);
  assert.equal(voiceReady({ model: false, supertonic: false }, "supertonic-0"), false);
  assert.equal(voiceReady({ model: true, supertonic: true }, NO_VOICE), false);
  assert.equal(defaultVoiceOptions({ model: false, supertonic: true, settings: { voice: "caramel-2-female", tone: "normal", best_of: 4 } }).voice, "supertonic-0");
  assert.equal(defaultVoiceOptions({ model: true, supertonic: true, settings: { voice: "caramel-2-female", tone: "normal", best_of: 4 } }).voice, "caramel-2-female");
  assert.equal(defaultVoiceOptions({ model: true, supertonic: false, settings: { voice: "supertonic-0", tone: "normal", best_of: 4 } }).voice, "caramel-2-female");
  assert.equal(defaultVoiceOptions({ model: false, supertonic: false, elevenlabs: { connected: true, voices: [{ id: "elevenlabs:21m00Tcm4TlvDq8ikWAM", label: "Rachel" }] }, settings: { voice: "supertonic-0", tone: "normal", best_of: 4 } }).voice, "elevenlabs:21m00Tcm4TlvDq8ikWAM");
  assert.equal(voiceShortLabel(NO_VOICE), "No voice");
  assert.equal(voiceShortLabel("supertonic-0"), "Supertonic 3");
  assert.equal(voiceShortLabel("supertonic-5"), "Supertonic 3 · 6");
  assert.ok(voiceList({ supertonic: true } as any, true).some(([id]) => id === "supertonic-0"));
  assert.equal(cardSourceLabel({ id: "a", guide_name: "Stream highlights" }), "Stream highlights");
  assert.equal(cardSourceLabel({ id: "b", source: "original" }), "Original");
  assert.equal(cardSourceLabel({ id: "c" }), "Short");
  assert.equal(formatTimestamp(0), "00:00");
  assert.equal(formatTimestamp(83.9), "01:23");
  assert.equal(searchSettings("supertonic")[0].target, "set-engine");
  assert.equal(searchSettings("onnx")[0].target, "set-engine");
});
test("publishing accounts are searchable separately from AI sign-in", () => {
  assert.equal(resolvePage("connections"),"shorts");
  assert.equal(searchSettings("TikTok")[0].page,"shorts");
  assert.equal(searchSettings("Caramel")[0].target,"set-engine");
  assert.equal(searchSettings("shorts panel")[0].page,"shorts");
  assert.equal(searchSettings("AI accounts")[0].page,"ais");
});
