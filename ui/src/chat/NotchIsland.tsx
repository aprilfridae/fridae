/* macOS Notch / Dynamic Island status overlay — rendered ONLY in the dedicated OS overlay window (?island_overlay=1).
   Reuses Fridae's existing Stars thinking atom (Twinkle.tsx) and VoiceWave ribbon (VoiceBar.tsx). */
import { useEffect, useState } from "preact/hooks";
import { Stars } from "./Twinkle";
import { VoiceWave } from "./VoiceBar";
import { getIslandAudioLevel, island, islandControl } from "./island";

function formatElapsed(startedAtMs: number, nowMs: number): string {
  if (!startedAtMs || nowMs < startedAtMs) return "0:00";
  const secs = Math.floor((nowMs - startedAtMs) / 1000);
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return `${mins}:${rem < 10 ? "0" : ""}${rem}`;
}

export function NotchIsland() {
  const { snap, notch } = island.use();
  const [nowMs, setNowMs] = useState(() => Date.now());
  const [hovered, setHovered] = useState(false);

  const active = snap.visual_state !== "idle";
  const isBg = snap.visual_state === "background";
  const isInter = snap.visual_state === "interactive";
  const isAlert = snap.visual_state === "alert";
  const expanded = isBg && (snap.expanded || hovered);

  useEffect(() => {
    if (!isBg && !isInter) return;
    setNowMs(Date.now());
    const id = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [isBg, isInter, snap.started_at_ms]);

  const setHoverExpanded = (next: boolean) => {
    setHovered(next);
    if (isBg) {
      void islandControl("hover", { expanded: next });
    }
  };

  const notchPad = notch.has_notch ? Math.max(34, Math.ceil(notch.notch_h || 34)) : 0;
  const shellStyle = notchPad ? ({ "--ni-notch-h": `${notchPad}px` } as any) : undefined;

  if (!active) {
    return (
      <div class={"ni-shell" + (notch.has_notch ? " ni-notched" : "")} style={shellStyle} aria-hidden="true">
        <div class="ni-pill ni-idle" />
      </div>
    );
  }

  const alertKind = snap.alert?.kind || "success";
  const pillClass =
    "ni-pill" +
    (isBg ? " ni-bg" : "") +
    (isInter ? " ni-inter" : "") +
    (isAlert ? ` ni-alert ni-alert-${alertKind}` : "") +
    (!isBg && !isInter && !isAlert ? " ni-sky" : "") +
    (expanded ? " ni-expanded" : "") +
    (notch.has_notch ? " ni-anchored" : "");

  return (
    <div class={"ni-shell" + (notch.has_notch ? " ni-notched" : "")} style={shellStyle}>
      <div
        class={pillClass}
        role="status"
        aria-live="polite"
        onMouseEnter={() => setHoverExpanded(true)}
        onMouseLeave={() => setHoverExpanded(false)}
      >
        {isBg && (
          <>
            <button
              type="button"
              class="ni-head-btn"
              onClick={() => void islandControl("expand", { expanded: !snap.expanded })}
              title={expanded ? "Collapse logs" : "Expand live logs"}
            >
              <span class="ni-stars" aria-hidden="true">
                <Stars size={16} variant="mini" />
              </span>
              <span class="ni-title">{snap.title || "Working in background"}</span>
              {snap.active_background_count > 1 && (
                <span class="ni-count">+{snap.active_background_count - 1}</span>
              )}
              <span class="ni-timer">{formatElapsed(snap.started_at_ms, nowMs)}</span>
            </button>
            {expanded && (
              <div class="ni-drawer">
                <div class="ni-sub">{snap.subtitle || "Running autonomously…"}</div>
                <div class="ni-logs" role="log" aria-label="Background worker activity">
                  {(snap.logs.length ? snap.logs.slice(-10) : [{ ts_ms: snap.started_at_ms, kind: "info", text: "Starting background worker…" }]).map((entry, idx) => (
                    <div key={`${entry.ts_ms}-${idx}`} class={`ni-log ni-log-${entry.kind}`}>
                      <span class="ni-log-dot" aria-hidden="true" />
                      <span class="ni-log-txt">{entry.text}</span>
                    </div>
                  ))}
                </div>
                <div class="ni-actions">
                  <button
                    type="button"
                    class="ni-btn"
                    onClick={() => void islandControl("open_chat", { chat: snap.chat_id || snap.parent_chat_id })}
                  >
                    Open chat
                  </button>
                  <button
                    type="button"
                    class="ni-btn ni-btn-danger"
                    onClick={() => void islandControl("cancel_background", { chat: snap.chat_id })}
                  >
                    Cancel
                  </button>
                </div>
              </div>
            )}
          </>
        )}

        {isInter && (
          <div class="ni-inter-row">
            <span class={"ni-wave" + (snap.paused ? " ni-wave-paused" : "")} aria-hidden="true">
              <VoiceWave compact level={getIslandAudioLevel} />
            </span>
            <div class="ni-inter-meta">
              <div class="ni-inter-top">
                <span class={"ni-dot " + (snap.paused ? "ni-dot-warn" : "ni-dot-live")} aria-hidden="true" />
                <span class="ni-title">{snap.title || "Computer use"}</span>
                <span class="ni-timer">{formatElapsed(snap.started_at_ms, nowMs)}</span>
              </div>
              <div class="ni-sub">{snap.paused ? "Paused" : snap.subtitle || (snap.voice_listening ? "Listening…" : "Guiding")}</div>
            </div>
            <div class="ni-inter-btns">
              <button
                type="button"
                class="ni-icon-btn"
                title={snap.paused ? "Resume listening" : "Pause computer use"}
                aria-label={snap.paused ? "Resume" : "Pause"}
                onClick={() => void islandControl(snap.paused ? "resume" : "pause", { chat: snap.chat_id })}
              >
                {snap.paused ? (
                  <svg width="11" height="11" viewBox="0 0 12 12" fill="currentColor" aria-hidden="true">
                    <path d="M3 2.2v7.6L9.8 6 3 2.2z" />
                  </svg>
                ) : (
                  <svg width="11" height="11" viewBox="0 0 12 12" fill="currentColor" aria-hidden="true">
                    <rect x="2.4" y="2.2" width="2.4" height="7.6" rx="0.8" />
                    <rect x="7.2" y="2.2" width="2.4" height="7.6" rx="0.8" />
                  </svg>
                )}
              </button>
              <button
                type="button"
                class="ni-icon-btn ni-icon-stop"
                title="Stop computer use (Esc × 2)"
                aria-label="Stop computer use"
                onClick={() => void islandControl("stop", { chat: snap.chat_id, reason: "Stopped" })}
              >
                <svg width="10" height="10" viewBox="0 0 10 10" fill="currentColor" aria-hidden="true">
                  <rect x="2" y="2" width="6" height="6" rx="1.2" />
                </svg>
              </button>
            </div>
          </div>
        )}

        {isAlert && (
          <button
            type="button"
            class="ni-alert-row"
            onClick={() => void islandControl("dismiss")}
            title="Dismiss"
          >
            {alertKind === "success" ? (
              <svg class="ni-check" width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M2.5 7.5l3 3 6-6.5" />
              </svg>
            ) : (
              <span class={"ni-dot " + (alertKind === "error" ? "ni-dot-err" : "ni-dot-muted")} aria-hidden="true" />
            )}
            <div class="ni-alert-meta">
              <div class="ni-title">{snap.title}</div>
              {snap.subtitle && <div class="ni-sub">{snap.subtitle}</div>}
            </div>
          </button>
        )}

        {!isBg && !isInter && !isAlert && (
          <div class="ni-sky-row">
            <span class={"ni-dot " + (snap.paused ? "ni-dot-warn" : "ni-dot-live")} aria-hidden="true" />
            <div class="ni-sky-meta">
              <div class="ni-title">{snap.title || "Computer use"}</div>
              {snap.subtitle && <div class="ni-sub" title={snap.subtitle}>{snap.subtitle}</div>}
            </div>
            <button
              type="button"
              class="ni-icon-btn ni-icon-stop"
              title="Stop computer use (Esc × 2)"
              aria-label="Stop computer use"
              onClick={() => void islandControl("stop", { chat: snap.chat_id, reason: "Stopped" })}
            >
              <svg width="10" height="10" viewBox="0 0 10 10" fill="currentColor" aria-hidden="true">
                <rect x="2" y="2" width="6" height="6" rx="1.2" />
              </svg>
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
