import { api } from "../api";
import { cell } from "../store";
import { defaultVoiceOptions, splitSpeech, voiceOptions, voiceReady, type ElevenLabsStatus, type Voice, type VoiceItem } from "./model";

export type Tts = {
  model: boolean; runtime?: boolean; weights?: boolean; backend?: string;
  supertonic?: boolean; supertonic_available?: boolean;
  supertonic_install?: { running: boolean; step?: string; fraction?: number; error?: string };
  running: boolean; step?: string; fraction?: number; error?: string;
  voices?: VoiceItem[];
  elevenlabs?: ElevenLabsStatus;
  settings: Voice & { speak_replies: boolean };
};
export const tts = cell<Tts | null>(null);
export const voiceError = cell("");
let request = 0, timer: ReturnType<typeof setTimeout>;
export async function loadVoice() {
  const id = ++request;
  clearTimeout(timer);
  try {
    const status = await api("/api/tts");
    if (id !== request) return;
    if (!status?.settings) throw Error();
    voiceError.set("");
    if (!voiceReady(status) && playback.get()) stopVoice();
    tts.set(status);
    if (status.running || status.supertonic_install?.running) timer = setTimeout(loadVoice, 1800);
  } catch { if (id === request) voiceError.set("Could not check voice engines."); }
}

type Playback = { owner: object; loading?: boolean; error?: string };
export const playback = cell<Playback | null>(null);
let audio: HTMLAudioElement | null = null;
export function stopVoice(owner?: object) {
  if (owner && playback.get()?.owner !== owner) return;
  playback.set(null);
  if (!audio) return;
  audio.onended = audio.onerror = null;
  audio.pause();
  audio.removeAttribute("src");
  audio = null;
}

// One stream for replies and previews. Stopping during synthesis invalidates its response.
export function speak(owner: object, text: string, options?: Voice) {
  const stop = playback.get()?.owner === owner && !playback.get()?.error;
  stopVoice();
  if (stop) return;
  const chunks = splitSpeech(text);
  const next = async () => {
    const part = chunks.shift();
    if (!part) { stopVoice(owner); return; }
    const pending = { owner, loading: true };
    playback.set(pending);
    const fail = (error = "Could not play the voice.") => {
      if (playback.get()?.owner !== owner) return;
      stopVoice();
      playback.set({ owner, error });
    };
    try {
      const r = await api("/api/tts/speak", { text: part, ...(options ? voiceOptions(options) : defaultVoiceOptions(tts.get())) });
      if (playback.get() !== pending) return;
      if (r.needs_install) void loadVoice();
      if (!r.ok || !r.audio_base64) return fail(r.error);
      const mime = typeof r.mime === "string" && r.mime.startsWith("audio/") ? r.mime : "audio/wav";
      const player = audio = new Audio(`data:${mime};base64,${r.audio_base64}`);
      player.onended = () => { if (audio === player) void next(); };
      player.onerror = () => { if (audio === player) fail(); };
      await player.play();
      if (audio === player) playback.set({ owner });
    } catch { if (playback.get() === pending) fail(); }
  };
  void next();
}

export const replyText = (parts: { k: string; text?: string; streaming?: boolean }[]) =>
  parts.filter(p => p.k === "prose" && !p.streaming && p.text).map(p => p.text).join("\n").trim();
