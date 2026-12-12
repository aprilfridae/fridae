/* Voice messages: record in the composer (plain PCM through the Web Audio API, kept as WAV), have the words
   transcribed on this computer (`/api/transcribe`, Parakeet via sherpa-onnx), then send the transcript with the
   recording attached so the bubble plays it back. */
import { api } from "../api";
import { at } from "../remote/route";
import { boxMachine } from "../remote/remote";
import { C, fit, note, send } from "./compose";
import { poke } from "./chatStore";
import { cell } from "../store";

export type VoicePhase = "idle" | "rec" | "busy" | "model";
export type VoiceState = { on: boolean; phase: VoicePhase; secs: number; levels: number[]; fraction: number; note: string };

const LEVELS = 40, MAX_SECS = 300, FRAME = 50;
export const V = cell<VoiceState>({ on: false, phase: "idle", secs: 0, levels: [], fraction: 0, note: "" });
const patch = (p: Partial<VoiceState>) => V.set({ ...V.get(), ...p });

let stream: MediaStream | null = null, ctx: AudioContext | null = null, node: ScriptProcessorNode | null = null;
let chunks: Float32Array[] = [], frames = 0, rate = 16000, acc = 0, accN = 0, lastBar = 0, tick = 0;

export const clock = (s: number) => Math.floor(s / 60) + ":" + String(Math.floor(s % 60)).padStart(2, "0");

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

function release() {
  clearInterval(tick); tick = 0;
  if (node) { try { node.disconnect(); } catch {} node.onaudioprocess = null; node = null; }
  if (ctx) { const c = ctx; ctx = null; void c.close().catch(() => {}); }
  if (stream) { stream.getTracks().forEach((t) => { try { t.stop(); } catch {} }); stream = null; }
}

/** Start listening. The composer shows the recording bar while `V.on`. */
export async function startVoice() {
  if (V.get().on) return;
  if (!voiceSupported()) { note(noMicrophone()); return; }
  chunks = []; frames = 0; acc = 0; accN = 0; lastBar = 0;
  patch({ on: true, phase: "rec", secs: 0, levels: [], fraction: 0, note: "" });
  try {
    stream = await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true } });
  } catch (err: any) {
    patch({ on: false, phase: "idle" });
    const refused = err?.name === "NotAllowedError" || err?.name === "PermissionDeniedError";
    note(!refused ? "No microphone could be opened."
      : inApp() ? "Fridae isn’t allowed to use the microphone. Allow it in your system’s privacy settings, then try again."
      : "Microphone access was refused. Allow it for this site, then try again.");
    return;
  }
  if (!V.get().on) { release(); return; }
  const AC = window.AudioContext || (window as any).webkitAudioContext;
  try { ctx = new AC({ sampleRate: 16000 }); } catch { ctx = new AC(); }
  rate = ctx!.sampleRate;
  const src = ctx!.createMediaStreamSource(stream);
  node = ctx!.createScriptProcessor(4096, 1, 1);
  node.onaudioprocess = (ev) => {
    if (V.get().phase !== "rec") return;
    const input = ev.inputBuffer.getChannelData(0);
    chunks.push(new Float32Array(input));
    frames += input.length;
    let sum = 0;
    for (let i = 0; i < input.length; i++) sum += input[i] * input[i];
    acc += Math.sqrt(sum / input.length); accN++;
    const now = performance.now();
    if (now - lastBar >= FRAME) {
      lastBar = now;
      const rms = accN ? acc / accN : 0; acc = 0; accN = 0;
      const level = Math.min(1, Math.pow(rms * 3.2, 0.7));
      const levels = V.get().levels.concat(level).slice(-LEVELS);
      patch({ levels, secs: frames / rate });
    }
    if (frames / rate >= MAX_SECS) void finishVoice();
  };
  src.connect(node);
  node.connect(ctx!.destination);
  void ctx!.resume();
}

/** Throw the recording away. */
export function cancelVoice() {
  release();
  chunks = [];
  patch({ on: false, phase: "idle", secs: 0, levels: [], note: "" });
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

/** The words, fetching the speech model first when this computer does not have it yet. */
async function transcribe(data: string): Promise<{ ok: boolean; text?: string; error?: string }> {
  let r = await api("/api/transcribe", { data });
  while (r?.downloading) {
    // the model is on its way: show that once, then follow its progress until it is in place
    if (V.get().phase !== "model") patch({ phase: "model", fraction: +r.fraction || 0, note: "Getting the speech model" });
    await sleep(900);
    if (!V.get().on) return { ok: false };
    const st = await api("/api/stt").catch(() => null);
    if (st?.error) return { ok: false, error: st.error };
    if (st?.model && !st.running) { patch({ phase: "busy", note: "Listening" }); r = await api("/api/transcribe", { data }); }
    else patch({ fraction: +st?.fraction || 0 });
  }
  return r || { ok: false, error: "Could not reach the app." };
}

/** Stop, transcribe, and send the words with the recording attached. */
export async function finishVoice() {
  const st = V.get();
  if (!st.on || st.phase !== "rec") return;
  release();
  const parts = chunks; chunks = [];
  if (st.secs < 0.4 || !parts.length) { cancelVoice(); note("Hold on a little longer: nothing was recorded."); return; }
  patch({ phase: "busy", note: "Listening" });
  try {
    const data = await dataUrl(toWav(parts, rate)), target = boxMachine() || "";
    const [kept, words] = await Promise.all([api(at(target, "/api/attach"), { data, voice: true }).catch(() => null), transcribe(data)]);
    if (!V.get().on) return;
    if (!words.ok) { note(words.error || "Could not hear the recording. Try again."); patch({ on: false, phase: "idle", note: "" }); return; }
    const text = (words.text || "").trim();
    if (!text) { note("Nothing was heard in that recording."); patch({ on: false, phase: "idle", note: "" }); return; }
    if (kept?.ok && kept.name) C.pending = [{ image: false, label: kept.label || "Voice message", preview: "", name: kept.name, failed: false, target: target || undefined }];
    if (C.box) { C.box.value = text; fit(); }
    patch({ on: false, phase: "idle", secs: 0, levels: [], note: "" });
    send();
  } catch {
    note("The voice message did not go through.");
    patch({ on: false, phase: "idle", note: "" });
  }
}
