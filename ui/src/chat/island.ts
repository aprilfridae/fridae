/* Reactive state, API helpers, and lightweight audio-level bus for the Dynamic Island & Execution Modes. */
import { api } from "../api";
import { cell } from "../store";

export type IslandVisualState = "idle" | "background" | "interactive" | "alert" | "skydive";

export type IslandLogEntry = {
  ts_ms: number;
  kind: string;
  text: string;
};

export type IslandAlert = {
  kind: "success" | "error" | "cancelled" | string;
  title: string;
  detail: string;
  chat_id: string;
  ts_ms: number;
};

export type BackgroundJob = {
  id: string;
  worker_chat_id: string;
  parent_chat_id: string;
  task_label: string;
  status: string;
  started_at_ms: number;
  finished_at_ms?: number | null;
  current_step: string;
  logs: IslandLogEntry[];
};

export type InteractiveSession = {
  chat_id: string;
  task_label: string;
  started_at_ms: number;
  paused: boolean;
  voice_listening: boolean;
  current_action: string;
  last_utterance: string;
};

export type IslandSnapshot = {
  visual_state: IslandVisualState;
  expanded: boolean;
  chat_id: string;
  parent_chat_id: string;
  title: string;
  subtitle: string;
  started_at_ms: number;
  paused: boolean;
  voice_listening: boolean;
  active_background_count: number;
  background?: BackgroundJob | null;
  interactive?: InteractiveSession | null;
  alert?: IslandAlert | null;
  logs: IslandLogEntry[];
};

export type NotchInfo = {
  has_notch: boolean;
  notch_w: number;
  notch_h: number;
};

export type IslandState = {
  loaded: boolean;
  snap: IslandSnapshot;
  notch: NotchInfo;
};

export const IDLE_ISLAND: IslandSnapshot = {
  visual_state: "idle",
  expanded: false,
  chat_id: "",
  parent_chat_id: "",
  title: "",
  subtitle: "",
  started_at_ms: 0,
  paused: false,
  voice_listening: false,
  active_background_count: 0,
  background: null,
  interactive: null,
  alert: null,
  logs: [],
};

function initialNotchFromUrl(): NotchInfo {
  if (typeof location === "undefined") return { has_notch: false, notch_w: 0, notch_h: 0 };
  const p = new URLSearchParams(location.search);
  const has = p.get("has_notch") === "1";
  const nh = Number(p.get("notch_h") || 0);
  const nw = Number(p.get("notch_w") || 0);
  return {
    has_notch: has,
    notch_w: Number.isFinite(nw) && nw > 0 ? nw : (has ? 188 : 0),
    notch_h: Number.isFinite(nh) && nh > 0 ? nh : (has ? 34 : 0),
  };
}

export const island = cell<IslandState>({
  loaded: false,
  snap: IDLE_ISLAND,
  notch: initialNotchFromUrl(),
});

/* Mutable level updated at ~8 Hz from `island_audio` BUS events so VoiceWave animates at 60–120 fps
   with zero Preact re-renders and zero AppKit frame syncs. */
let liveAudioLevel = 0;
let lastAudioAt = 0;

export function getIslandAudioLevel(): number {
  if (Date.now() - lastAudioAt > 1200) return 0;
  return liveAudioLevel;
}

export function onIslandAudioEvent(ev: any) {
  const lvl = Number(ev?.level ?? 0);
  liveAudioLevel = Number.isFinite(lvl) ? Math.max(0, Math.min(1, lvl)) : 0;
  lastAudioAt = Date.now();
}

export function onIslandEvent(ev: any) {
  if (!ev || typeof ev !== "object") return;
  const cur = island.get();
  const next: IslandSnapshot = {
    ...IDLE_ISLAND,
    ...cur.snap,
    ...ev,
    logs: Array.isArray(ev.logs) ? ev.logs : cur.snap.logs,
  };
  island.set({ ...cur, loaded: true, snap: next });
}

export async function loadIsland() {
  try {
    const r: any = await api("/api/execution-mode");
    if (!r?.ok) return;
    const cur = island.get();
    island.set({
      loaded: true,
      snap: r.island ? { ...IDLE_ISLAND, ...r.island, logs: Array.isArray(r.island.logs) ? r.island.logs : [] } : cur.snap,
      notch: r.notch ? { has_notch: !!r.notch.has_notch, notch_w: Number(r.notch.notch_w || 0), notch_h: Number(r.notch.notch_h || 0) } : cur.notch,
    });
  } catch {}
}

export async function islandControl(action: string, extra?: Record<string, any>) {
  try {
    const r: any = await api("/api/execution-mode/control", { action, ...(extra || {}) });
    if (r?.ok && r.island) {
      onIslandEvent(r.island);
    }
    return r;
  } catch {
    return null;
  }
}

export function postIslandAudio(level: number) {
  void api("/api/island/audio", { level: Math.max(0, Math.min(1, level)) }).catch(() => {});
}

export function isInteractiveActiveFor(chatId: string | undefined): boolean {
  if (!chatId) return false;
  const s = island.get().snap;
  return s.visual_state === "interactive" && s.chat_id === chatId;
}
