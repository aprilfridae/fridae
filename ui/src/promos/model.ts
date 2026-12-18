/** Shared by navigation, settings, and the Shorts workspace. */
export const shortsEnabled = (status: { shorts_panel?: boolean }, project?: { shorts?: boolean }) =>
  Boolean(status?.shorts_panel || project?.shorts);

export type Scope = "chat" | "project" | "all";
export function inScope(scope: Scope, nav: { chat: string | null; proj: string | null }, agent?: string, project?: string | null) {
  return scope === "all" || (scope === "chat" ? !!nav.chat && agent === nav.chat : !!nav.proj && project === nav.proj);
}

export type Guide = {
  id: string; name: string; description: string; auto_learn: boolean; learned_from_count: number;
  rules: Record<string, string>; recent_lessons: string[];
  references: { label?: string; url?: string; path?: string }[];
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
export const tones = ["normal", "thinking", "happy", "excited", "serious", "shout"];
export const voices: Record<string, string> = {
  "caramel-2-female": "Caramel-2 Female", "caramel-2-male": "Caramel-2 Male",
  af_heart: "Kokoro · Heart", af_bella: "Kokoro · Bella", am_adam: "Kokoro · Adam", am_michael: "Kokoro · Michael",
};
export const isCaramelVoice = (id?: string) => !!id && id.startsWith("caramel-");
export const isElevenLabsVoice = (id?: string) => !!id && /^elevenlabs:[A-Za-z0-9_-]{4,64}$/.test(id);
export const voiceReady = (engine?: { model?: boolean; elevenlabs?: { connected?: boolean } } | null, voice?: string) => {
  if (!engine) return false;
  if (voice) return isElevenLabsVoice(voice) ? !!engine.elevenlabs?.connected : isCaramelVoice(voice) ? !!engine.model : false;
  return !!engine.model || !!engine.elevenlabs?.connected;
};
export function voiceList(engine?: { voices?: VoiceItem[]; elevenlabs?: { connected?: boolean; voices?: VoiceItem[] } } | null, defaults?: boolean): [string, string][] {
  const out: [string, string][] = Object.entries(voices).filter(([id]) => !defaults || isCaramelVoice(id));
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
// The speech endpoint supports Caramel-2 and connected ElevenLabs voices. Kokoro voices can be used for rendering.
export function voiceOptions(v?: Partial<Voice>): Voice {
  const voice = v?.voice === "caramel-2-male" || isElevenLabsVoice(v?.voice) ? v!.voice! : "caramel-2-female";
  return { voice,
    tone: tones.includes(v?.tone) ? v.tone : "normal", best_of: [1, 2, 3, 4].includes(v?.best_of) ? v.best_of : 4 };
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

export type Connection = { platform: string; name: string; connected: boolean; handle?: string; has_token?: boolean; account_name?: string };
export const connectionReady = (c: Pick<Connection, "connected" | "has_token">) => c.connected && c.has_token !== false;
export const modes: Record<string, string> = {
  youtube: "Native publishAt API",
  instagram: "Fridae Server · Reels Graph API",
  tiktok: "Fridae Server · Direct Post or Mobile Inbox Draft",
};
export type Schedule = {
  id: string; short_title: string; platform: string; handle: string; publish_at: string; status: string; error?: string;
};
export function scheduleBody(card: { id: string; agent?: string; video?: string }, title: string, platform: string,
  publishAt: string, caption: string, mode: string) {
  return {
    action: publishAt ? "schedule" : "publish_now", platform, publish_at: publishAt, caption,
    short_id: card.id, short_title: title, chat_id: card.agent || "", tiktok_mode: mode,
    video_path: card.video && !card.video.startsWith("/media/promo/") ? card.video : "",
  };
}
