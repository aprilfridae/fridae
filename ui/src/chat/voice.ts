/* Live Voice Control ("Yap & Yell"): Web Speech API streaming + MediaRecorder /api/transcribe fallback + audio meter + optional TTS. */
import { api, apiRaw } from "../api";
import { cell } from "../store";
import { C, composerId, fit, note, send, setText, text } from "./compose";
import { H } from "./host";
import { poke } from "./chatStore";

export type VoiceMode = "dictate" | "handsfree";
export type VoicePhase = "idle" | "listening" | "transcribing" | "speaking" | "error";

export type VoiceState = {
  on: boolean;
  mode: VoiceMode;
  speak: boolean;
  phase: VoicePhase;
  bars: number[];
  interim: string;
  status: string;
  error: string;
  engine: "none" | "speech" | "recorder";
};

const lsGet = (k: string) => { try { return localStorage.getItem(k); } catch { return null; } };
const lsSet = (k: string, v: string) => { try { localStorage.setItem(k, v); } catch {} };

const IDLE_BARS = [0.16, 0.16, 0.16, 0.16, 0.16];

export const voice = cell<VoiceState>({
  on: false,
  mode: lsGet("fridae_voice_mode") === "handsfree" ? "handsfree" : "dictate",
  speak: lsGet("fridae_voice_speak") === "1",
  phase: "idle",
  bars: IDLE_BARS,
  interim: "",
  status: "",
  error: "",
  engine: "none",
});

/** Normalized 0..1 audio level from hands-free voice meter for shared VoiceWave canvas. */
export function liveVoiceLevel(): number {
  const b = voice.get().bars;
  if (!b.length) return 0;
  let sum = 0;
  for (let i = 0; i < b.length; i++) sum += b[i];
  return Math.max(0, Math.min(1, sum / b.length));
}

function patch(p: Partial<VoiceState>) {
  voice.set({ ...voice.get(), ...p });
}

type SpeechRecCtor = new () => any;
function speechCtor(): SpeechRecCtor | null {
  const w = window as any;
  return w.SpeechRecognition || w.webkitSpeechRecognition || null;
}

let rec: any = null;
let mediaRec: MediaRecorder | null = null;
let voiceSession = 0;
let stream: MediaStream | null = null;
let audioCtx: AudioContext | null = null;
let meterRaf = 0;
let silenceTimer = 0;
let restartTimer = 0;
let statusTimer = 0;
let pausedForTts = false;
let baseDraft = "";
let committed = "";
let lastSpokenKey = "";

const AUTO_SEND_MS = 1500;

function flashStatus(msg: string, ms = 1800) {
  clearTimeout(statusTimer);
  patch({ status: msg });
  statusTimer = window.setTimeout(() => {
    if (voice.get().status === msg) patch({ status: "" });
  }, ms);
}

function joinDraft(a: string, b: string) {
  const left = a.replace(/\s+$/, "");
  const right = b.replace(/^\s+/, "");
  if (!left) return right;
  if (!right) return left;
  return left + " " + right;
}

function syncBox(interimText: string) {
  const combined = joinDraft(joinDraft(baseDraft, committed), interimText);
  if (C.box && C.box.value !== combined) {
    C.box.value = combined;
    fit();
    poke();
  }
}

function clearSilenceTimer() {
  clearTimeout(silenceTimer);
  silenceTimer = 0;
}

function scheduleHandsfreeSend() {
  clearSilenceTimer();
  if (!voice.get().on || voice.get().mode !== "handsfree") return;
  if (!text().trim()) return;
  silenceTimer = window.setTimeout(() => {
    silenceTimer = 0;
    if (!voice.get().on || voice.get().mode !== "handsfree") return;
    const t = text().trim();
    if (!t) return;
    baseDraft = "";
    committed = "";
    patch({ interim: "" });
    send();
    flashStatus("Sent");
  }, AUTO_SEND_MS);
}

/** Match crisp voice commands on a finalized spoken chunk. Returns true if handled as a command. */
function handleVoiceCommand(finalChunk: string): boolean {
  const clean = finalChunk.trim().toLowerCase().replace(/[.!?,;]+$/g, "").trim();
  if (!clean) return false;
  const p = H.agents.get(composerId());

  // Stop AI generation immediately ("stop", "stop generating", "shut up")
  if (p?.busy && /^(stop|stop generating|stop it|shut up|cancel)$/.test(clean)) {
    clearSilenceTimer();
    void api("/api/stop", { agent: p.id }).catch(() => {});
    syncBox("");
    flashStatus("Stopped");
    return true;
  }

  // Clear draft ("clear", "scratch that", "never mind")
  if (/^(clear|clear that|scratch that|never mind|nevermind)$/.test(clean)) {
    clearSilenceTimer();
    baseDraft = "";
    committed = "";
    setText("", false);
    patch({ interim: "" });
    flashStatus("Cleared");
    return true;
  }

  // Open new chat ("new chat")
  if (/^(new chat|start a new chat)$/.test(clean) && !baseDraft.trim() && !committed.trim()) {
    clearSilenceTimer();
    baseDraft = "";
    committed = "";
    patch({ interim: "" });
    if (C.agent) C.agent.onNewChat(); else H.newChat?.();
    flashStatus("New chat");
    return true;
  }

  // Trailing or standalone "send it" / "send message" / "send that"
  const sendMatch = /^(.*?)(?:\s*,?\s*|\b)(send it|send message|send that|go ahead and send)\s*[.!?]*$/i.exec(finalChunk.trim());
  if (sendMatch) {
    clearSilenceTimer();
    const beforeCmd = sendMatch[1].trim();
    if (beforeCmd) committed = joinDraft(committed, beforeCmd);
    syncBox("");
    if (text().trim()) {
      baseDraft = "";
      committed = "";
      patch({ interim: "" });
      send();
      flashStatus("Sent");
    }
    return true;
  }

  return false;
}

function stopMeter() {
  cancelAnimationFrame(meterRaf);
  meterRaf = 0;
  if (audioCtx) { try { void audioCtx.close(); } catch {} audioCtx = null; }
  if (stream) { stream.getTracks().forEach((t) => { try { t.stop(); } catch {} }); stream = null; }
  patch({ bars: IDLE_BARS });
}

async function startMeter(existingStream?: MediaStream): Promise<MediaStream | null> {
  const session = voiceSession;
  try {
    const s = existingStream || await navigator.mediaDevices.getUserMedia({
      audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true },
    });
    if (!voice.get().on || session !== voiceSession) {
      if (!existingStream) s.getTracks().forEach((t) => t.stop());
      return null;
    }
    stream = s;
    const AC = window.AudioContext || (window as any).webkitAudioContext;
    if (!AC) return s;
    const ctx = new AC();
    audioCtx = ctx;
    const src = ctx.createMediaStreamSource(s);
    const analyser = ctx.createAnalyser();
    analyser.fftSize = 64;
    analyser.smoothingTimeConstant = 0.72;
    src.connect(analyser);
    const data = new Uint8Array(analyser.frequencyBinCount);
    let lastTick = 0;
    const prev = [...IDLE_BARS];
    const loop = (now: number) => {
      if (!voice.get().on || !audioCtx) return;
      if (now - lastTick >= 42) {
        lastTick = now;
        analyser.getByteFrequencyData(data);
        // Sample 5 vocal frequency bands across 150 Hz – 4 kHz
        const picks = [1, 3, 5, 8, 12];
        const bars = picks.map((idx, i) => {
          const raw = (data[idx] || 0) / 255;
          const boosted = Math.min(1, Math.pow(raw * 1.45, 0.85));
          const target = Math.max(0.14, boosted);
          prev[i] = target > prev[i] ? prev[i] * 0.35 + target * 0.65 : prev[i] * 0.72 + target * 0.28;
          return +prev[i].toFixed(2);
        });
        patch({ bars });
      }
      meterRaf = requestAnimationFrame(loop);
    };
    meterRaf = requestAnimationFrame(loop);
    return s;
  } catch (err: any) {
    if (err?.name === "NotAllowedError" || err?.name === "PermissionDeniedError") {
      patch({ on: false, phase: "error", error: "Microphone permission denied — allow mic access in your browser." });
      note("Microphone access was denied. Allow mic access in your browser's site settings.");
    }
    return null;
  }
}

function startSpeechEngine() {
  const Ctor = speechCtor();
  if (!Ctor) { void startRecorderEngine(); return; }
  try {
    const r = new Ctor();
    r.continuous = true;
    r.interimResults = true;
    r.lang = navigator.language || "en-US";
    r.maxAlternatives = 1;
    rec = r;
    patch({ engine: "speech", phase: "listening", error: "" });

    r.onresult = (ev: any) => {
      if (!voice.get().on || pausedForTts || rec !== r) return;
      let interim = "";
      let gotFinal = false;
      for (let i = ev.resultIndex; i < ev.results.length; i++) {
        const res = ev.results[i];
        const transcript = String(res[0]?.transcript || "");
        if (res.isFinal) {
          gotFinal = true;
          if (!handleVoiceCommand(transcript)) {
            committed = joinDraft(committed, transcript);
          }
        } else {
          interim += transcript;
        }
      }
      patch({ interim: interim.trim() });
      syncBox(interim);
      if (interim.trim()) clearSilenceTimer();
      else if (gotFinal) scheduleHandsfreeSend();
    };

    r.onerror = (ev: any) => {
      if (rec !== r) return;
      const code = String(ev?.error || "");
      if (code === "no-speech" || code === "aborted") return;
      if (code === "not-allowed" || code === "audio-capture") {
        stopVoice();
        const msg = code === "not-allowed"
          ? "Microphone permission denied — allow mic access in your browser."
          : "No microphone found on this device.";
        patch({ phase: "error", error: msg });
        note(msg);
        return;
      }
      if (code === "service-not-allowed" || code === "network") {
        // Browser speech service unavailable — transparently fall back to MediaRecorder + /api/transcribe
        try { r.stop(); } catch {}
        rec = null;
        if (voice.get().on) void startRecorderEngine();
        return;
      }
      flashStatus(`Voice: ${code}`);
    };

    r.onend = () => {
      if (!voice.get().on || rec !== r) return;
      if (pausedForTts) return;
      // Seamless auto-restart on continuous session timeout
      clearTimeout(restartTimer);
      restartTimer = window.setTimeout(() => {
        if (!voice.get().on || pausedForTts || rec !== r) return;
        // Preserve whatever is currently in the box as the new baseDraft
        baseDraft = text();
        committed = "";
        try { r.start(); } catch { void startRecorderEngine(); }
      }, 160);
    };

    r.start();
  } catch {
    void startRecorderEngine();
  }
}

async function startRecorderEngine() {
  if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === "undefined") {
    stopVoice();
    note("Voice control is not supported in this browser. Try Chrome, Edge, or Safari.");
    return;
  }
  const s = stream || await startMeter();
  if (!s || !voice.get().on) return;
  const mime = ["audio/webm;codecs=opus", "audio/webm", "audio/ogg;codecs=opus", "audio/mp4"].find((m) => MediaRecorder.isTypeSupported(m)) || "";
  const chunks: Blob[] = [], session = voiceSession;
  const mr = mime ? new MediaRecorder(s, { mimeType: mime }) : new MediaRecorder(s);
  mediaRec = mr;
  patch({ engine: "recorder", phase: "listening", error: "", status: "Recording — press Stop to transcribe" });
  mr.ondataavailable = (ev) => { if (ev.data.size > 0) chunks.push(ev.data); };
  mr.onstop = async () => {
    if (session !== voiceSession || !chunks.length) return;
    const blob = new Blob(chunks, { type: mr.mimeType || "audio/webm" });
    patch({ phase: "transcribing", status: "Transcribing…" });
    try {
      const r = await apiRaw("/api/transcribe", blob, { contentType: blob.type || "audio/webm" });
      if (session !== voiceSession) return;
      if (r?.ok && r.text) {
        const spoken = String(r.text).trim();
        if (spoken && !handleVoiceCommand(spoken)) {
          committed = joinDraft(committed, spoken);
          syncBox("");
          if (voice.get().mode === "handsfree") scheduleHandsfreeSend();
        }
      } else if (r?.error) {
        note(r.error);
      }
    } catch {
      if (session === voiceSession) note("Could not transcribe voice recording.");
    } finally {
      if (session === voiceSession) patch({ phase: voice.get().on ? "listening" : "idle", status: "" });
    }
  };
  mr.start(250);
}

export async function startVoice() {
  if (voice.get().on) return;
  if (!window.isSecureContext && location.hostname !== "localhost" && location.hostname !== "127.0.0.1") {
    note("Voice control requires HTTPS on LAN (open fridae's https://:47530 link) or localhost.");
    return;
  }
  if (typeof window !== "undefined" && "speechSynthesis" in window) {
    try { window.speechSynthesis.cancel(); } catch {}
  }
  pausedForTts = false;
  voiceSession++;
  baseDraft = text();
  committed = "";
  patch({ on: true, phase: "listening", interim: "", error: "", status: "", bars: IDLE_BARS });
  // Start live audio meter in parallel with speech recognition (gracefully optional)
  if (navigator.mediaDevices?.getUserMedia) {
    void startMeter();
  }
  if (speechCtor()) startSpeechEngine();
  else await startRecorderEngine();
}

export function stopVoice(discard = false) {
  if (discard) voiceSession++;
  clearSilenceTimer();
  clearTimeout(restartTimer);
  clearTimeout(statusTimer);
  pausedForTts = false;
  const wasRecorder = voice.get().engine === "recorder";
  const mr = mediaRec;
  mediaRec = null;
  if (rec) {
    const r = rec;
    rec = null;
    try { r.onend = null; r.stop(); } catch {}
  }
  if (mr && mr.state !== "inactive") {
    try { mr.stop(); } catch {}
  }
  stopMeter();
  // Commit any interim text already visible in the box
  baseDraft = "";
  committed = "";
  patch({ on: false, phase: !discard && wasRecorder && mr ? "transcribing" : "idle", interim: "", status: "", engine: "none" });
}

export function toggleVoice() {
  if (voice.get().on) stopVoice();
  else void startVoice();
}

export function setVoiceMode(mode: VoiceMode) {
  lsSet("fridae_voice_mode", mode);
  patch({ mode });
  clearSilenceTimer();
  if (mode === "handsfree" && voice.get().on) flashStatus("Hands-free: sends on pause");
  else if (voice.get().on) flashStatus("Dictate: say “send it” or press Enter");
}

export function toggleVoiceMode() {
  setVoiceMode(voice.get().mode === "handsfree" ? "dictate" : "handsfree");
}

export function toggleVoiceSpeak() {
  const next = !voice.get().speak;
  lsSet("fridae_voice_speak", next ? "1" : "0");
  patch({ speak: next });
  if (!next && typeof window !== "undefined" && "speechSynthesis" in window) {
    try { window.speechSynthesis.cancel(); } catch {}
    if (pausedForTts && voice.get().on) resumeAfterTts();
  }
  if (voice.get().on) flashStatus(next ? "Voice replies on" : "Voice replies off");
}

function resumeAfterTts() {
  pausedForTts = false;
  if (!voice.get().on) return;
  patch({ phase: "listening" });
  if (rec) {
    baseDraft = text();
    committed = "";
    try { rec.start(); } catch {}
  }
}

function speakableText(md: string): string {
  return md
    .replace(/```[\s\S]*?```/g, " (code block) ")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/!\[[^\]]*\]\([^)]+\)/g, "")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/^\s*#{1,6}\s+/gm, "")
    .replace(/[*_~>#]+/g, " ")
    .replace(/\bSTATUS:\s*(DONE|CONTINUE|NEEDS YOU:[^\n]*)/gi, "")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 900);
}

/** Speak a finished assistant reply when Voice Replies are enabled. */
export function speakReplyIfWanted(chatId: string, replyKey: string, rawText: string) {
  const v = voice.get();
  if (!v.speak || !rawText || chatId !== composerId()) return;
  const fullKey = `${chatId}:${replyKey}`;
  if (fullKey === lastSpokenKey) return;
  lastSpokenKey = fullKey;
  if (typeof window === "undefined" || !("speechSynthesis" in window)) return;
  const clean = speakableText(rawText);
  if (!clean) return;
  try {
    window.speechSynthesis.cancel();
    const u = new SpeechSynthesisUtterance(clean);
    u.rate = 1.05;
    if (v.on && rec) {
      pausedForTts = true;
      try { rec.stop(); } catch {}
      patch({ phase: "speaking" });
    }
    u.onend = () => resumeAfterTts();
    u.onerror = () => resumeAfterTts();
    window.speechSynthesis.speak(u);
  } catch {}
}

/** Reset draft tracking if the user sends or clears manually while Voice Control is active. */
export function onComposerSentOrCleared() {
  clearSilenceTimer();
  baseDraft = "";
  committed = "";
  if (voice.get().interim) patch({ interim: "" });
  if (typeof window !== "undefined" && "speechSynthesis" in window) {
    try { window.speechSynthesis.cancel(); } catch {}
    if (pausedForTts) resumeAfterTts();
  }
}
