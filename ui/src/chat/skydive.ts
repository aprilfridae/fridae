/* Reactive state and API helpers for per-chat Computer Use (Skydive) and upgraded Voice settings. */
import { api } from "../api";
import { cell } from "../store";
import { note } from "./compose";
import { island, islandControl } from "./island";

export type SkydiveMode = "background" | "drive" | "guide" | "dry_run";
export type SkydiveScope = "private" | "full";
export type HudPhase = "idle" | "listening" | "thinking" | "acting" | "paused" | "done";

export type ChatSkydive = {
  enabled: boolean;
  mode: SkydiveMode;
  scope: SkydiveScope;
  target_app: string;
  live_video: boolean;
};

export type StreamStatus = {
  running: boolean;
  chat_id: string;
  fps: number;
  frames_captured: number;
  frames_changed: number;
  frames_dropped_unchanged: number;
  buffered: number;
  last_frame_ts: number;
  width: number;
  height: number;
};

export type LiveStatus = {
  active: boolean;
  connected: boolean;
  chat_id: string;
  protocol: string;
  provider: string;
  model: string;
  ws_url: string;
  fps: number;
  frames_sent: number;
  frames_dropped_rate_limit: number;
  audio_bytes_sent: number;
  reconnects: number;
  last_text: string;
  error: string;
};

export type LiveTargetInfo = {
  protocol: string;
  model: string;
  ws_url: string;
  provider: string;
};

export type SkydiveSettings = {
  default_mode: SkydiveMode;
  default_scope: SkydiveScope;
  app_notes: Record<string, string>;
  stt_language: string;
  stt_whisper_url: string;
  stt_adaptive_vad: boolean;
  stt_clean_tags: boolean;
  stream_fps: number;
  live_ws_url: string;
  live_protocol: string;
  live_model: string;
  has_live_key: boolean;
  has_gemini_key: boolean;
  has_openai_key: boolean;
};

export type HudState = {
  phase: HudPhase;
  chat_id: string;
  label: string;
  mode: string;
  target_app: string;
  paused_reason: string;
  took_ms?: number | null;
};

export type GuideItem = {
  id: string;
  kind: "box" | "arrow" | "step" | "label" | "answer" | string;
  x: number;
  y: number;
  w: number;
  h: number;
  x2: number;
  y2: number;
  num: number;
  text: string;
};

export type SkydiveState = {
  loaded: boolean;
  platform: string;
  desktopAvailable: boolean;
  apps: string[];
  settings: SkydiveSettings;
  chats: Record<string, ChatSkydive>;
  hud: HudState;
  guide: GuideItem[];
  stream: StreamStatus;
  live: LiveStatus;
  liveSupported: boolean;
  liveTarget: LiveTargetInfo | null;
};

const DEFAULT_SETTINGS: SkydiveSettings = {
  default_mode: "background",
  default_scope: "private",
  app_notes: {},
  stt_language: "",
  stt_whisper_url: "",
  stt_adaptive_vad: true,
  stt_clean_tags: true,
  stream_fps: 1.0,
  live_ws_url: "",
  live_protocol: "",
  live_model: "",
  has_live_key: false,
  has_gemini_key: false,
  has_openai_key: false,
};

const IDLE_STREAM: StreamStatus = {
  running: false,
  chat_id: "",
  fps: 1.0,
  frames_captured: 0,
  frames_changed: 0,
  frames_dropped_unchanged: 0,
  buffered: 0,
  last_frame_ts: 0,
  width: 0,
  height: 0,
};

const IDLE_LIVE: LiveStatus = {
  active: false,
  connected: false,
  chat_id: "",
  protocol: "",
  provider: "",
  model: "",
  ws_url: "",
  fps: 1.0,
  frames_sent: 0,
  frames_dropped_rate_limit: 0,
  audio_bytes_sent: 0,
  reconnects: 0,
  last_text: "",
  error: "",
};

const IDLE_HUD: HudState = {
  phase: "idle",
  chat_id: "",
  label: "",
  mode: "",
  target_app: "",
  paused_reason: "",
  took_ms: null,
};

export const skydive = cell<SkydiveState>({
  loaded: false,
  platform: "",
  desktopAvailable: true,
  apps: [],
  settings: DEFAULT_SETTINGS,
  chats: {},
  hud: IDLE_HUD,
  guide: [],
  stream: IDLE_STREAM,
  live: IDLE_LIVE,
  liveSupported: false,
  liveTarget: null,
});

let doneFadeTimer = 0;

function scheduleDoneFade(phase: HudPhase) {
  clearTimeout(doneFadeTimer);
  if (phase !== "done") return;
  doneFadeTimer = window.setTimeout(() => {
    const cur = skydive.get();
    if (cur.hud.phase === "done") {
      skydive.set({ ...cur, hud: IDLE_HUD });
    }
  }, 3400);
}

export function chatSkydive(chatId: string | undefined): ChatSkydive {
  const s = skydive.get();
  if (chatId && s.chats[chatId]) return { live_video: false, ...s.chats[chatId] };
  return {
    enabled: false,
    mode: s.settings.default_mode,
    scope: s.settings.default_scope,
    target_app: "",
    live_video: false,
  };
}

export function modeLabel(m: string): string {
  if (m === "dry_run") return "Dry-run";
  if (m === "drive") return "Drive";
  if (m === "guide") return "Guide";
  return "Background";
}

export async function loadSkydive(chatId?: string) {
  const q = chatId ? "?chat=" + encodeURIComponent(chatId) : "";
  let r: any;
  try {
    r = await api("/api/skydive" + q);
  } catch {
    return;
  }
  if (!r?.ok) return;
  const cur = skydive.get();
  const chats = { ...cur.chats };
  if (chatId && r.chat) chats[chatId] = r.chat;
  const hud: HudState = r.hud?.phase ? r.hud : cur.hud;
  skydive.set({
    loaded: true,
    platform: r.platform || cur.platform,
    desktopAvailable: r.desktop_available !== false,
    apps: Array.isArray(r.apps) ? r.apps : cur.apps,
    settings: r.settings ? { ...DEFAULT_SETTINGS, ...r.settings } : cur.settings,
    chats,
    hud,
    guide: Array.isArray(r.guide) ? r.guide : cur.guide,
    stream: r.stream ? { ...IDLE_STREAM, ...r.stream } : cur.stream,
    live: r.live ? { ...IDLE_LIVE, ...r.live } : cur.live,
    liveSupported: typeof r.live_supported === "boolean" ? r.live_supported : cur.liveSupported,
    liveTarget: r.live_target !== undefined ? r.live_target : cur.liveTarget,
  });
  scheduleDoneFade(hud.phase);
}

export async function saveChatSkydive(chatId: string, patch: Partial<ChatSkydive>) {
  if (!chatId) return;
  const cur = skydive.get();
  const prevCfg = cur.chats[chatId];
  const next: ChatSkydive = { ...chatSkydive(chatId), ...patch };
  if (!next.enabled) next.live_video = false;
  skydive.set({ ...cur, chats: { ...cur.chats, [chatId]: next } });
  if (chatId === "__draft__") return;
  const r = await api("/api/skydive/config", { chat: chatId, ...next }).catch(() => ({ ok: false, error: "Could not save computer use settings." }));
  if (!r?.ok) {
    const latest = skydive.get();
    const chats = { ...latest.chats };
    if (prevCfg) chats[chatId] = prevCfg;
    else delete chats[chatId];
    skydive.set({ ...latest, chats });
    note(r?.error || "Could not update computer use.");
    return;
  }
  const latest = skydive.get();
  skydive.set({
    ...latest,
    chats: r.chat ? { ...latest.chats, [chatId]: r.chat } : latest.chats,
    stream: r.stream ? { ...IDLE_STREAM, ...r.stream } : latest.stream,
    live: r.live ? { ...IDLE_LIVE, ...r.live } : latest.live,
  });
  if (r.permission_error) {
    note(String(r.permission_error));
  } else if (r.live_error) {
    note(String(r.live_error));
  }
}

export async function saveSkydiveSettings(patch: Record<string, unknown>): Promise<{ ok: boolean; error?: string }> {
  const r = await api("/api/skydive/config", patch).catch(() => ({ ok: false, error: "Could not reach the app." }));
  if (r?.ok && r.settings) {
    const cur = skydive.get();
    skydive.set({ ...cur, loaded: true, settings: { ...DEFAULT_SETTINGS, ...r.settings } });
  }
  return r || { ok: false, error: "Could not save settings." };
}

export async function skydiveControl(action: "stop" | "pause" | "resume" | "clear_guide" | "dismiss_hud", extra?: Record<string, unknown>) {
  const cur = skydive.get();
  if (action === "clear_guide") skydive.set({ ...cur, guide: [] });
  else if (action === "stop" || action === "dismiss_hud") skydive.set({ ...cur, hud: IDLE_HUD });
  else if (action === "resume" && cur.hud.phase === "paused") skydive.set({ ...cur, hud: { ...cur.hud, phase: "acting", paused_reason: "" } });
  const chat = (extra?.chat as string | undefined) || cur.hud.chat_id || undefined;
  await api("/api/skydive/control", { action, ...(chat ? { chat } : {}), ...(extra || {}) }).catch(() => {});
}

export async function tryInstantCommand(chatId: string, text: string): Promise<boolean> {
  if (!chatId || !text.trim() || !chatSkydive(chatId).enabled) return false;
  const r = await api("/api/skydive/instant", { chat: chatId, text }).catch(() => null);
  if (!r?.matched) return false;
  if (!r.ok && r.error) {
    note(r.error);
    return true;
  }
  const cur = skydive.get();
  const label = r.summary || (r.stopped ? "Stopped" : "Done");
  const hud: HudState = r.stopped
    ? IDLE_HUD
    : {
        phase: "done",
        chat_id: chatId,
        label,
        mode: chatSkydive(chatId).mode,
        target_app: chatSkydive(chatId).target_app,
        paused_reason: "",
        took_ms: typeof r.took_ms === "number" ? r.took_ms : 1,
      };
  skydive.set({ ...cur, hud });
  scheduleDoneFade(hud.phase);
  return true;
}

export function setLocalHudPhase(phase: HudPhase, label = "") {
  const cur = skydive.get();
  const hud: HudState = phase === "idle" ? IDLE_HUD : { ...cur.hud, phase, label: label || cur.hud.label, took_ms: null };
  skydive.set({ ...cur, hud });
  scheduleDoneFade(phase);
}

export function onSkydiveEvent(e: any) {
  const cur = skydive.get();
  const hud: HudState = e?.hud?.phase ? e.hud : cur.hud;
  const guide: GuideItem[] = Array.isArray(e?.guide) ? e.guide : cur.guide;
  skydive.set({ ...cur, hud, guide });
  scheduleDoneFade(hud.phase);
}

export function onSkydiveLiveEvent(e: any) {
  const cur = skydive.get();
  if (e?.live) {
    skydive.set({ ...cur, live: { ...IDLE_LIVE, ...e.live } });
  }
}

let keysInstalled = false;
let lastEscAt = 0;

/** Global Esc x2 emergency stop + Esc to clear active Guide overlays (respects open modals and defaultPrevented). */
export function installSkydiveKeys() {
  if (keysInstalled || typeof document === "undefined") return;
  keysInstalled = true;
  document.addEventListener("keydown", (e: KeyboardEvent) => {
    if (e.key !== "Escape" || e.repeat || e.defaultPrevented) return;
    if (document.querySelector(".modal.on, .pal.on, .st-wrap.on")) return;
    const s = skydive.get();
    if (s.guide.length > 0) {
      e.preventDefault();
      void skydiveControl("clear_guide");
      return;
    }
    const isl = island.get().snap;
    const interactiveActive = isl.visual_state === "interactive";
    const active = interactiveActive || s.hud.phase === "thinking" || s.hud.phase === "acting" || s.hud.phase === "paused" || s.hud.phase === "listening";
    const now = performance.now();
    if (active && now - lastEscAt <= 450) {
      lastEscAt = 0;
      e.preventDefault();
      void skydiveControl("stop", { chat: s.hud.chat_id || isl.chat_id, reason: "Stopped (Esc × 2)" });
      if (interactiveActive) {
        void islandControl("stop", { chat: isl.chat_id, reason: "Stopped (Esc × 2)" });
      }
      return;
    }
    lastEscAt = active ? now : 0;
  });
}
