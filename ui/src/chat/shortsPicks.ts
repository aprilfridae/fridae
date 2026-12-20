/* What a Shorts project's chats make shorts with: the narration voice and the style guide. Both are chosen in the
   composer bar, kept per project on this device, and sent with every message as shorts_voice and shorts_guide, so
   the chat's AI never has to ask which to use. */
import { cell, store } from "../store";
import { NO_VOICE, defaultVoiceOptions, isElevenLabsVoice, isSupertonicVoice, voiceReady, type VoiceItem } from "../promos/model";
import { tts, type Tts } from "../promos/voice";
import { guides } from "../promos/data";

type Picks = { voice?: string; guide?: string; last?: Record<string, string> };
import { installs } from "../settings/catalog";
const KEY = "shorts-picks";
let saved: Record<string, Picks> = {};
try { const v = JSON.parse(localStorage.getItem(KEY) || "{}"); if (v && typeof v === "object") saved = v; } catch {}
export const shortsPicks = cell(saved);
function keep(project: string, patch: Picks) {
  const next = { ...shortsPicks.get(), [project]: { ...shortsPicks.get()[project], ...patch } };
  try { localStorage.setItem(KEY, JSON.stringify(next)); } catch {}
  shortsPicks.set(next);
}

export function isShortsProject(key?:string|null) {
  const p=key && store.get().projects.find(x=>x.path===key);
  return !!p && !!p.shorts && (p.machine ? p.plugin_access?.shorts!==false : installs.get().shorts==="on");
}

/* The voice models a short can be narrated with, in the order the menu lists them. */
export type VoiceEngine = "supertonic" | "caramel" | "elevenlabs";
export const VOICE_ENGINES: VoiceEngine[] = ["supertonic", "caramel", "elevenlabs"];
export const ENGINE_NAME: Record<VoiceEngine, string> = { supertonic: "Supertonic 3", caramel: "Caramel-2", elevenlabs: "ElevenLabs" };
export const engineOf = (voice: string): VoiceEngine | "none" =>
  !voice || voice === NO_VOICE ? "none" : isSupertonicVoice(voice) ? "supertonic" : isElevenLabsVoice(voice) ? "elevenlabs" : "caramel";

/* How each built-in speaker sounds, so a voice can be chosen without playing all of them. */
const SUPERTONIC_NOTES = ["Even · Mid", "Bright · Lively", "Soft · Measured", "High · Brisk", "Warm · Even", "Rich · Varied", "Low · Measured", "Low · Brisk", "Clear · Lively", "Deep · Even"];
export type Speaker = { id: string; name: string; note: string };
export function speakersOf(engine: VoiceEngine, status: Tts | null): Speaker[] {
  if (engine === "supertonic") return SUPERTONIC_NOTES.map((note, i) => ({ id: "supertonic-" + i, name: "Voice " + (i + 1), note }));
  if (engine === "caramel") return [{ id: "caramel-2-female", name: "Female", note: "Conversational" }, { id: "caramel-2-male", name: "Male", note: "Expressive" }];
  return (status?.elevenlabs?.voices || []).filter((v: VoiceItem) => isElevenLabsVoice(v?.id)).map((v: VoiceItem) => ({ id: v.id, name: v.label || v.id, note: v.category || "" }));
}
export const engineReady = (engine: VoiceEngine, status: Tts | null) =>
  engine === "supertonic" ? !!status?.supertonic : engine === "caramel" ? !!status?.model : !!status?.elevenlabs?.connected;

/* The voice a project's shorts use: the one picked here, else the app's own voice, else none when that is not set up. */
export function voiceFor(project: string, status: Tts | null = tts.get()): string {
  const picked = shortsPicks.get()[project]?.voice;
  if (picked === NO_VOICE) return NO_VOICE;
  if (picked && (!status || voiceReady(status, picked))) return picked;
  const usual = defaultVoiceOptions(status).voice;
  return !status || voiceReady(status, usual) ? usual : NO_VOICE;
}
export function pickVoice(project: string, voice: string) {
  const engine = engineOf(voice), last = { ...shortsPicks.get()[project]?.last };
  if (engine !== "none") last[engine] = voice;
  keep(project, { voice, last });
}
/* The speaker an engine goes back to when it is picked again. */
export const lastSpeaker = (project: string, engine: VoiceEngine) => shortsPicks.get()[project]?.last?.[engine] || "";

/* What the bar says for a voice: the speaker alone, since the menu beside it names the model. */
export function voiceWord(voice: string, status: Tts | null): string {
  const engine = engineOf(voice);
  if (engine === "none") return "No voice";
  const speaker = speakersOf(engine, status).find((s) => s.id === voice);
  return engine === "caramel" ? "Caramel-2 " + (speaker?.name || "") : speaker?.name || ENGINE_NAME[engine];
}

/* A voice in full, model then speaker: "Supertonic 3 · Voice 2". What a finished short says it was narrated with. */
export function voiceLine(voice: string | undefined, status: Tts | null): string {
  const engine = engineOf(voice || "");
  if (engine === "none") return "No voice";
  const speaker = speakersOf(engine, status).find((s) => s.id === voice);
  return ENGINE_NAME[engine] + (speaker ? " · " + speaker.name : "");
}

export const guideFor = (project: string) => shortsPicks.get()[project]?.guide || "";
export const pickGuide = (project: string, guide: string) => keep(project, { guide });

/* Sent with each message of a Shorts project's chat. */
export function shortsSendOpts(project?: string | null): Record<string, string> {
  if (!project || !isShortsProject(project)) return {};
  /* a guide that has since been deleted is not sent: the chip already reads Freeform for it */
  const known = guides.current(), guide = guideFor(project);
  return { shorts_voice: voiceFor(project), shorts_guide: !guides.loaded() || known.some((g) => g.id === guide) ? guide : "" };
}
