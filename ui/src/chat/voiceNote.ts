/* Composer dictation is a draft. PCM is transient and goes only to Fridae's
   speech endpoint, never to the attachment or chat APIs. */
import { api, reqId } from "../api";
import { cell } from "../store";
import { C, composerId, note, setText } from "./compose";
import { H } from "./host";
import { Dictation, dictationPrefix, isPoliteExitCommand, isStopCommand } from "./dictation";
import { islandControl, postIslandAudio, type IslandSnapshot } from "./island";
import { chatSkydive, setLocalHudPhase, skydive, skydiveControl, tryInstantCommand } from "./skydive";

export type VoiceState = { on: boolean; prefix: string; phase: "idle" | "starting" | "listening" | "finishing"; text: string; status: string };
const idle: VoiceState = { on: false, prefix: "", phase: "idle", text: "", status: "" };
export const V = cell(idle);
const patch = (p: Partial<VoiceState>) => V.set({ ...V.get(), ...p });

type Session = {
  chat: string; project: string; view: string; box: HTMLTextAreaElement; original: string;
  stream?: MediaStream; ctx?: AudioContext; node?: ScriptProcessorNode;
  analyser?: AnalyserNode; dictation?: Dictation; timer?: number;
};
let current: Session | null = null;
let hudListeningOwned = false;

export function voiceSupported() { return !!navigator.mediaDevices?.getUserMedia && !!(window.AudioContext || (window as any).webkitAudioContext); }

/** Inside the app's own window (window.rs), not a browser. */
const inApp = () => !!(window.__fridaeZoom && window.ipc?.postMessage);

/** Why this page has no microphone. Browsers only offer it on https or on the computer's own address. Inside the app,
 *  the Mac's web view leaves `navigator.mediaDevices` out unless the app's Info.plist names the microphone
 *  (NSMicrophoneUsageDescription, packaging/build_mac.py; missing before 2026-12-12), so an older copy needs updating.
 *  Anything else is a browser without it. */
function noMicrophone() {
  if (!window.isSecureContext) return "This address can’t use the microphone. Open Fridae on this computer, or over https.";
  if (inApp()) return "This copy of Fridae can’t use the microphone yet. Update it on this computer.";
  return "This browser cannot record. Try Chrome, Edge or Safari.";
}

function toWav(parts: Float32Array[], sampleRate: number): Blob {
  const n = parts.reduce((a, p) => a + p.length, 0);
  const buf = new ArrayBuffer(44 + n * 2), v = new DataView(buf);
  const str = (o: number, s: string) => { for (let i = 0; i < s.length; i++) v.setUint8(o + i, s.charCodeAt(i)); };
  str(0, "RIFF"); v.setUint32(4, 36 + n * 2, true); str(8, "WAVE"); str(12, "fmt ");
  v.setUint32(16, 16, true); v.setUint16(20, 1, true); v.setUint16(22, 1, true); v.setUint32(24, sampleRate, true);
  v.setUint32(28, sampleRate * 2, true); v.setUint16(32, 2, true); v.setUint16(34, 16, true); str(36, "data"); v.setUint32(40, n * 2, true);
  let o = 44;
  for (const p of parts) for (let i = 0; i < p.length; i++, o += 2) { const s = Math.max(-1, Math.min(1, p[i])); v.setInt16(o, s < 0 ? s * 32768 : s * 32767, true); }
  return new Blob([buf], { type: "audio/wav" });
}

const dataUrl = (b: Blob) => new Promise<string>((ok, no) => { const r = new FileReader(); r.onload = () => ok(r.result as string); r.onerror = () => no(r.error); r.readAsDataURL(b); });
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function release(s: Session) {
  clearTimeout(s.timer);
  if (s.node) { s.node.onaudioprocess = null; s.node.disconnect(); s.node = undefined; }
  s.analyser = undefined;
  s.stream?.getTracks().forEach(t => t.stop());
  s.stream = undefined;
  if (s.ctx) { void s.ctx.close().catch(() => {}); s.ctx = undefined; }
}

export function cancelVoice() {
  const s = current;
  if (!s) return;
  current = null;
  release(s);
  s.dictation?.cancel();
  if (hudListeningOwned) {
    hudListeningOwned = false;
    if (skydive.get().hud.phase === "listening") setLocalHudPhase("idle");
  }
  V.set(idle);
}

export function voiceLevel(buffer: Float32Array<ArrayBuffer>) {
  if (!current?.analyser) return 0;
  current.analyser.getFloatTimeDomainData(buffer);
  let sum = 0;
  for (const x of buffer) sum += x * x;
  return Math.min(1, Math.sqrt(sum / buffer.length) * 14);
}

function sameDraft(s: Session) {
  return s.chat === composerId() && s.project === H.curProj && s.view === H.view && s.box === C.box && s.box.value === s.original;
}

async function prepare(s: Session) {
  let st = await api("/api/stt/setup", {});
  while (current === s && st?.running) {
    patch({ status: "Getting speech model · " + Math.round(100 * (st.fraction || 0)) + "%" });
    await sleep(900);
    if (current !== s) return;
    st = await api("/api/stt");
  }
  if (!st?.model) throw new Error(st?.error || "Speech recognition is unavailable on this computer.");
}

async function decode(s: Session, rate: number, parts: Float32Array[]) {
  const data = await dataUrl(toWav(parts, rate));
  if (current !== s) return "";
  const words = await api("/api/transcribe", { data });
  if (!words?.ok) throw new Error(words?.error || "Could not transcribe speech.");
  return words.text || "";
}

export async function startVoice() {
  if (current || !C.box) return;
  if (!voiceSupported()) { note(noMicrophone()); return; }
  const s: Session = { chat: composerId(), project: H.curProj, view: H.view, box: C.box, original: C.box.value };
  current = s;
  patch({ on: true, prefix: dictationPrefix(s.original), phase: "starting", status: "Preparing dictation…" });
  try {
    // Create the audio context in the user's click, but do not open the mic
    // until the local model is ready.
    const AC = window.AudioContext || (window as any).webkitAudioContext;
    try { s.ctx = new AC({ sampleRate: 16000 }); } catch { s.ctx = new AC(); }
    const ctx = s.ctx;
    await ctx.resume();
    await prepare(s);
    if (current !== s) return;
    if (!sameDraft(s)) { cancelVoice(); return; }
    patch({ status: "Opening microphone…" });
    const stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true } });
    if (current !== s || !sameDraft(s)) {
      stream.getTracks().forEach(t => t.stop());
      if (current === s) cancelVoice();
      return;
    }
    s.stream = stream;
    const src = ctx.createMediaStreamSource(stream);
    const analyser = s.analyser = ctx.createAnalyser();
    analyser.fftSize = 1024;
    const processor = s.node = ctx.createScriptProcessor(1024, 1, 1);
    const sk = skydive.get().settings;
    const d = s.dictation = new Dictation(ctx.sampleRate, parts => decode(s, ctx.sampleRate, parts),
      text => { if (current === s) patch({ text }); }, () => { if (current === s) void finishVoice(); },
      { adaptiveVad: sk.stt_adaptive_vad, cleanTags: sk.stt_clean_tags });
    processor.onaudioprocess = ev => d.push(ev.inputBuffer.getChannelData(0));
    src.connect(analyser);
    analyser.connect(processor);
    processor.connect(ctx.destination);
    stream.getAudioTracks()[0]?.addEventListener("ended", () => { if (current === s) void finishVoice(); });
    patch({ phase: "listening", status: "" });
    const hudPhase = skydive.get().hud.phase;
    if (chatSkydive(s.chat).enabled && (hudPhase === "idle" || hudPhase === "done")) {
      hudListeningOwned = true;
      setLocalHudPhase("listening", "Listening");
    }
    s.timer = window.setTimeout(finishVoice, 300000);
  } catch (err: any) {
    if (current !== s) return;
    cancelVoice();
    const denied = err?.name === "NotAllowedError" || err?.name === "PermissionDeniedError";
    note(denied ? (inApp() ? "Allow Fridae to use the microphone in your system’s privacy settings." : "Allow microphone access for this site and try again.")
      : err?.message || "Could not start dictation.");
  }
}

export async function finishVoice() {
  const s = current;
  if (!s?.dictation || V.get().phase !== "listening") return;
  release(s);
  patch({ phase: "finishing", status: "Finishing…" });
  let error = "";
  try { await s.dictation.finish(); }
  catch (e: any) { error = e?.message || "Dictation was interrupted."; }
  if (current !== s) return;
  const words = s.dictation.text;
  const chatId = s.chat;
  const hudBefore = skydive.get().hud.phase;
  const skydiveWasBusy = hudBefore === "thinking" || hudBefore === "acting" || hudBefore === "paused";
  cancelVoice();
  if (!sameDraft(s)) return;
  if (words && isStopCommand(words)) {
    const p = H.agents.get(chatId);
    if (p?.busy || skydiveWasBusy) {
      void skydiveControl("stop", { chat: chatId, reason: "Stopped" });
      return;
    }
  }
  if (words && !s.original.trim() && chatSkydive(chatId).enabled) {
    if (await tryInstantCommand(chatId, words)) return;
    if (current || !sameDraft(s)) return;
  }
  if (words) setText(dictationPrefix(s.original) + words, true);
  if (error || !words) note(error || "No speech detected. Try again.");
}

/* ---------- Continuous non-blocking voice listener loop for Interactive Computer Use Mode ---------- */

type InteractiveVoiceSession = {
  chatId: string;
  stream?: MediaStream;
  ctx?: AudioContext;
  node?: ScriptProcessorNode;
  analyser?: AnalyserNode;
  dictation?: Dictation;
  meterTimer?: number;
  stopped: boolean;
};

let interVoice: InteractiveVoiceSession | null = null;

async function decodeInteractive(s: InteractiveVoiceSession, rate: number, parts: Float32Array[]) {
  const data = await dataUrl(toWav(parts, rate));
  if (interVoice !== s || s.stopped) return "";
  const words = await api("/api/transcribe", { data });
  if (!words?.ok) throw new Error(words?.error || "Could not transcribe speech.");
  return words.text || "";
}

async function handleInteractiveUtterance(chatId: string, phrase: string) {
  const clean = phrase.trim();
  if (!clean) return;
  if (isPoliteExitCommand(clean)) {
    void islandControl("stop", { chat: chatId, reason: "Computer use ended" });
    return;
  }
  if (isStopCommand(clean)) {
    void islandControl("pause", { chat: chatId, reason: "Paused by voice" });
    return;
  }
  if (await tryInstantCommand(chatId, clean)) return;
  const pane = H.agents.get(chatId);
  const busy = !!pane?.busy;
  void api("/api/send", {
    agent: chatId,
    text: clean,
    client_request_id: reqId(),
    full: true,
    ...(busy ? { steer: true } : {}),
  }).catch(() => {});
}

export function stopInteractiveVoice() {
  const s = interVoice;
  if (!s) return;
  interVoice = null;
  s.stopped = true;
  if (s.meterTimer) window.clearInterval(s.meterTimer);
  if (s.node) { s.node.onaudioprocess = null; s.node.disconnect(); s.node = undefined; }
  s.analyser = undefined;
  s.stream?.getTracks().forEach((t) => t.stop());
  s.stream = undefined;
  if (s.ctx) { void s.ctx.close().catch(() => {}); s.ctx = undefined; }
  s.dictation?.cancel();
  postIslandAudio(0);
}

export async function startInteractiveVoice(chatId: string) {
  if (!chatId || !voiceSupported()) return;
  if (interVoice && interVoice.chatId === chatId && !interVoice.stopped) return;
  stopInteractiveVoice();
  if (current) cancelVoice();

  const s: InteractiveVoiceSession = { chatId, stopped: false };
  interVoice = s;
  try {
    const AC = window.AudioContext || (window as any).webkitAudioContext;
    try { s.ctx = new AC({ sampleRate: 16000 }); } catch { s.ctx = new AC(); }
    const ctx = s.ctx;
    await ctx.resume();
    let st = await api("/api/stt/setup", {});
    while (interVoice === s && !s.stopped && st?.running) {
      await sleep(900);
      if (interVoice !== s || s.stopped) return;
      st = await api("/api/stt");
    }
    if (interVoice !== s || s.stopped || !st?.model) {
      if (interVoice === s) stopInteractiveVoice();
      return;
    }
    const stream = await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
    });
    if (interVoice !== s || s.stopped) {
      stream.getTracks().forEach((t) => t.stop());
      return;
    }
    s.stream = stream;
    const src = ctx.createMediaStreamSource(stream);
    const analyser = s.analyser = ctx.createAnalyser();
    analyser.fftSize = 1024;
    const processor = s.node = ctx.createScriptProcessor(1024, 1, 1);
    const sk = skydive.get().settings;
    const d = s.dictation = new Dictation(
      ctx.sampleRate,
      (parts) => decodeInteractive(s, ctx.sampleRate, parts),
      () => {},
      () => { if (interVoice === s) stopInteractiveVoice(); },
      {
        adaptiveVad: sk.stt_adaptive_vad,
        cleanTags: sk.stt_clean_tags,
        resetPerPhrase: true,
        onPhraseFinal: (phrase) => {
          if (interVoice === s && !s.stopped) {
            void handleInteractiveUtterance(chatId, phrase);
          }
        },
      },
    );
    processor.onaudioprocess = (ev) => d.push(ev.inputBuffer.getChannelData(0));
    src.connect(analyser);
    analyser.connect(processor);
    processor.connect(ctx.destination);
    stream.getAudioTracks()[0]?.addEventListener("ended", () => {
      if (interVoice === s) stopInteractiveVoice();
    });
    /* Feed lightweight ~8 Hz audio levels to `island_audio` BUS so the Dynamic Island waveform
       animates smoothly without triggering AppKit geometry syncs. */
    const meterBuf = new Float32Array(1024);
    let lastSent = -1;
    s.meterTimer = window.setInterval(() => {
      if (interVoice !== s || s.stopped || !s.analyser) return;
      s.analyser.getFloatTimeDomainData(meterBuf);
      let sum = 0;
      for (let i = 0; i < meterBuf.length; i++) sum += meterBuf[i] * meterBuf[i];
      const lvl = Math.min(1, Math.sqrt(sum / meterBuf.length) * 14);
      if (Math.abs(lvl - lastSent) > 0.025 || (lvl === 0 && lastSent !== 0)) {
        lastSent = lvl;
        postIslandAudio(lvl);
      }
    }, 125);
  } catch {
    if (interVoice === s) stopInteractiveVoice();
  }
}

/** Sync continuous voice listening with live Dynamic Island state (including Pause -> Resume restoration). */
export function syncInteractiveVoiceFromIsland(snap: Partial<IslandSnapshot> | null | undefined) {
  if (!snap) return;
  const shouldListen = snap.visual_state === "interactive" && !!snap.voice_listening && !snap.paused && !!snap.chat_id;
  if (shouldListen && snap.chat_id) {
    void startInteractiveVoice(snap.chat_id);
  } else if (interVoice) {
    stopInteractiveVoice();
  }
}
