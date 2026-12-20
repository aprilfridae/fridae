/** Shared by navigation, settings, and the Shorts workspace. */
export const shortsEnabled = (status: { shorts_panel?: boolean }, project?: { shorts?: boolean }) =>
  Boolean(status?.shorts_panel || project?.shorts);

export type Guide = {
  id: string; name: string; description: string; auto_learn: boolean; learned_from_count: number;
  rules: Record<string, string>; recent_lessons: string[];
  references: { label?: string; url?: string; path?: string }[];
  /* A guide exists because a chat was asked to save one: the short it was saved from, and when (seconds). */
  saved_from?: string; saved_at?: number;
};
export function guideLinks(value: string) {
  const links = new Set<string>();
  const text = value.replace(/https?:\/\/[^\s<>"']+/gi, match => {
    const url = match.replace(/[.,;!?)\]]+$/, "");
    try { new URL(url); } catch { return match; }
    links.add(url);
    return "";
  });
  return { links: [...links], text: text.trim() };
}

export type Voice = { voice: string; tone: string; best_of: number };
export type VoiceItem = { id: string; label: string; engine?: string; category?: string; sample_rate?: number };
export type ElevenLabsModel = { id: string; label: string };
export type ElevenLabsStatus = {
  connected: boolean;
  source?: string;
  key_hint?: string;
  model_id: string;
  models: ElevenLabsModel[];
  tier?: string;
  character_count?: number;
  character_limit?: number;
  voice_count?: number;
  voices: VoiceItem[];
  agent_access?: string;
};
export const NO_VOICE = "none";
export const tones = ["normal", "thinking", "happy", "excited", "serious", "shout"];
export const SUPERTONIC_VOICES: Record<string, string> = Object.fromEntries(
  Array.from({ length: 10 }, (_, i) => [`supertonic-${i}`, `Supertonic 3 · Voice ${i + 1}`])
);
export const voices: Record<string, string> = {
  ...SUPERTONIC_VOICES,
  "caramel-2-female": "Caramel-2 Female", "caramel-2-male": "Caramel-2 Male",
  af_heart: "Kokoro · Heart", af_bella: "Kokoro · Bella", am_adam: "Kokoro · Adam", am_michael: "Kokoro · Michael",
};
export const isSupertonicVoice = (id?: string) => !!id && /^supertonic-[0-9]$/.test(id);
export const isCaramelVoice = (id?: string) => !!id && id.startsWith("caramel-");
export const isElevenLabsVoice = (id?: string) => !!id && /^elevenlabs:[A-Za-z0-9_-]{4,64}$/.test(id);
export const voiceReady = (
  engine?: { model?: boolean; supertonic?: boolean; elevenlabs?: { connected?: boolean } } | null,
  voice?: string
) => {
  if (!engine || voice === NO_VOICE) return false;
  if (voice) {
    return isSupertonicVoice(voice) ? !!engine.supertonic
      : isElevenLabsVoice(voice) ? !!engine.elevenlabs?.connected
      : isCaramelVoice(voice) ? !!engine.model
      : false;
  }
  return !!engine.supertonic || !!engine.model || !!engine.elevenlabs?.connected;
};
export function voiceList(
  engine?: { voices?: VoiceItem[]; elevenlabs?: { connected?: boolean; voices?: VoiceItem[] } } | null,
  defaults?: boolean
): [string, string][] {
  const out: [string, string][] = Object.entries(voices).filter(([id]) => !defaults || isSupertonicVoice(id) || isCaramelVoice(id));
  const seen = new Set(out.map(([id]) => id));
  const extra = [...(engine?.voices || []), ...(engine?.elevenlabs?.voices || [])];
  for (const v of extra) {
    if (!v?.id || seen.has(v.id)) continue;
    if (isElevenLabsVoice(v.id) && engine?.elevenlabs?.connected !== false) {
      out.push([v.id, v.label || v.id]);
      seen.add(v.id);
    }
  }
  return out;
}
export function voiceShortLabel(
  id?: string,
  engine?: { voices?: VoiceItem[]; elevenlabs?: { voices?: VoiceItem[] } } | null
): string {
  if (!id || id === NO_VOICE) return "No voice";
  if (id === "supertonic-0") return "Supertonic 3";
  if (isSupertonicVoice(id)) return `Supertonic 3 · ${Number(id.slice(11)) + 1}`;
  if (voices[id]) return voices[id];
  const found = [...(engine?.elevenlabs?.voices || []), ...(engine?.voices || [])].find(v => v?.id === id);
  return found?.label || id;
}
// The speech endpoint supports Supertonic 3 (ONNX CPU), Caramel-2 and connected ElevenLabs voices. Kokoro renders in Shorts.
export function voiceOptions(v?: Partial<Voice>): Voice {
  const chosen = v?.voice;
  const voice = (chosen === "caramel-2-female" || chosen === "caramel-2-male" || isSupertonicVoice(chosen) || isElevenLabsVoice(chosen))
    ? chosen!
    : "caramel-2-female";
  return {
    voice,
    tone: tones.includes(v?.tone) ? v.tone : "normal",
    best_of: [1, 2, 3, 4].includes(v?.best_of) ? v.best_of : 4,
  };
}
export function defaultVoiceOptions(
  engine?: { model?: boolean; supertonic?: boolean; elevenlabs?: { connected?: boolean; voices?: VoiceItem[] }; settings?: Partial<Voice> } | null
): Voice {
  const base = voiceOptions(engine?.settings);
  if (!engine || voiceReady(engine, base.voice)) return base;
  if (engine.supertonic) return { ...base, voice: "supertonic-0" };
  if (engine.model) return { ...base, voice: "caramel-2-female" };
  const firstEl = engine.elevenlabs?.connected ? engine.elevenlabs.voices?.find(v => isElevenLabsVoice(v?.id))?.id : undefined;
  if (firstEl) return { ...base, voice: firstEl };
  return base;
}
export function splitSpeech(text: string) {
  const chunks: string[] = [];
  let rest = text.trim();
  while (rest.length > 4000) {
    const gap = rest.lastIndexOf(" ", 4000);
    const end = gap > 2000 ? gap : /[\uD800-\uDBFF]/.test(rest[3999]) ? 3999 : 4000;
    chunks.push(rest.slice(0, end).trim());
    rest = rest.slice(end).trimStart();
  }
  if (rest) chunks.push(rest);
  return chunks;
}

/* One connected account. A platform can have several (two YouTube channels, a second TikTok), so each has its own
   id; an older single-account server sends none and the platform stands in for it. `expired` means the sign-in
   ran out: the account stays listed, but cannot post or report stats until it is reconnected. */
export type Connection = { id?: string; platform: string; name: string; connected: boolean; handle?: string; has_token?: boolean; account_name?: string; expired?: boolean };
export const connectionId = (c: Pick<Connection, "id" | "platform">) => c.id || c.platform;
export const connectionReady = (c: Pick<Connection, "connected" | "has_token" | "expired">) => c.connected && c.has_token !== false && !c.expired;
export const PLATFORMS = ["youtube", "instagram", "tiktok"];
export const PLATFORM_NAME: Record<string, string> = { youtube: "YouTube", instagram: "Instagram", tiktok: "TikTok" };
export const platformName = (id: string) => PLATFORM_NAME[id] || id;
/* What a post is called on each service, for the Schedule & Post list. */
export const PLATFORM_POST: Record<string, string> = { youtube: "YouTube Shorts", instagram: "Instagram Reels", tiktok: "TikTok" };
export type PostStats = { views: number; likes: number; comments: number; shares: number };
/* One short going to one account: scheduled, posting, posted or failed. */
export type Schedule = {
  id: string; short_title: string; platform: string; handle: string; publish_at: string; status: string; error?: string;
  short_id?: string; account?: string; caption?: string; title?: string; posted_at?: string; url?: string; stats?: PostStats;
  tiktok_mode?: string; chat_id?: string; video_path?: string;
};
/* TikTok takes a short two ways: posted for everyone, or left in the account's inbox as a draft to finish in the app. */
export type TikTokMode = "direct" | "inbox";
export const isDraft = (x: Pick<Schedule, "platform" | "tiktok_mode">) => x.platform === "tiktok" && x.tiktok_mode === "inbox";
/* What Schedule & Post sends: one short to any number of accounts, now or at a set time. The video goes by its place
   on the server, never by a player URL, which carries the session's token. */
export function scheduleBody(card: { id: string; agent?: string; video?: string }, name: string, accounts: string[],
  publishAt: string, caption: string, title = "", tiktok: TikTokMode = "direct") {
  return {
    action: publishAt ? "schedule" : "publish_now", short_id: card.id, short_title: name, chat_id: card.agent || "",
    accounts, title, caption: caption.slice(0, CAPTION_MAX), publish_at: publishAt, tiktok_mode: tiktok,
    video_path: card.video && !card.video.startsWith("/media/promo/") ? card.video : "",
  };
}
/* The longest caption every service takes. */
export const CAPTION_MAX = 2200;
