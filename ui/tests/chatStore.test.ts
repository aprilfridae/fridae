// Regression tests for autopilot STATUS: stripping during streaming and prose deduplication.
// Run:
//   esbuild ui/tests/chatStore.test.ts --bundle --platform=node --format=esm --outfile=/tmp/chatStore.test.mjs \
//     --alias:preact=$PWD/ui/vendor/preact --alias:preact/hooks=$PWD/ui/vendor/preact/hooks \
//     --alias:preact/jsx-runtime=$PWD/ui/vendor/preact/jsx-runtime \
//     --banner:js='globalThis.location={search:"",hash:"",pathname:"/"};globalThis.window=globalThis;globalThis.addEventListener=()=>{};globalThis.removeEventListener=()=>{};globalThis.matchMedia=()=>({matches:false,addEventListener:()=>{}});globalThis.localStorage={getItem:()=>null,setItem:()=>{},removeItem:()=>{}};globalThis.sessionStorage=globalThis.localStorage;globalThis.document={body:{classList:{contains:()=>false}},documentElement:{classList:{toggle:()=>{},add:()=>{},remove:()=>{}},dataset:{},style:{setProperty:()=>{}}},hidden:false,querySelector:()=>null,getElementById:()=>null,addEventListener:()=>{}};'
//   node --test /tmp/chatStore.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { cleanStreamingText, event, parseStatusText, tlOf } from "../src/chat/chatStore.ts";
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
