/* Compact Computer Use composer popover (Astra native .menu redesign), Floating Companion HUD (reusing Stars + VoiceWave), and Guide overlay. */
import { useEffect, useState } from "preact/hooks";
import { TICK } from "./AccountChip";
import { Stars } from "./Twinkle";
import { VoiceWave } from "./VoiceBar";
import { setText, text } from "./compose";
import {
  chatSkydive,
  loadSkydive,
  saveChatSkydive,
  skydive,
  skydiveControl,
  type SkydiveMode,
  type SkydiveScope,
} from "./skydive";

const MODES: readonly [SkydiveMode, string][] = [
  ["background", "Background"],
  ["drive", "Drive"],
  ["guide", "Guide"],
  ["dry_run", "Dry-run"],
];

const SCOPES: readonly [SkydiveScope, string][] = [
  ["private", "Private (1 app)"],
  ["full", "Full screen"],
];

export const ScreenIcon = (
  <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.65" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
    <rect x="2" y="2.75" width="12" height="8.25" rx="1.6" />
    <path d="M5.75 13.25h4.5M8 11v2.25" />
  </svg>
);

export function ScreenMenu({ chatId }: { chatId: string }) {
  const s = skydive.use();
  const cfg = chatSkydive(chatId);
  useEffect(() => {
    void loadSkydive(chatId === "__draft__" ? undefined : chatId);
  }, [chatId]);

  const targets = ["", ...new Set(s.apps.filter(Boolean))];
  if (cfg.target_app && !targets.includes(cfg.target_app)) {
    targets.push(cfg.target_app);
  }
  const update = (patch: Partial<typeof cfg>) => {
    if (!chatId) return;
    void saveChatSkydive(chatId, patch);
  };

  return (
    <div class="menu sk-menu" id="screen-menu" role="menu" aria-label="Computer use">
      <button
        type="button"
        class="switch"
        id="sk-chat-on"
        role="switch"
        aria-checked={cfg.enabled ? "true" : "false"}
        onClick={() => update({ enabled: !cfg.enabled })}
      >
        <span class="track"><span class="knob" /></span>
        <span>
          <span class="swl">Computer use</span>
          <small>Let this chat see and act on your screen.</small>
        </span>
      </button>
      {cfg.enabled && (
        <div class="controls">
          <h5 class="rule">Mode</h5>
          <div class="seg mode" id="sk-chat-mode" role="group" aria-label="Mode">
            {MODES.map(([mode, label]) => (
              <button
                type="button"
                key={mode}
                class={cfg.mode === mode ? "on" : ""}
                aria-pressed={cfg.mode === mode}
                onClick={() => update({ mode })}
              >
                {label}
              </button>
            ))}
          </div>
          <h5 class="rule">Capture</h5>
          <div class="seg" id="sk-chat-scope" role="group" aria-label="Capture">
            {SCOPES.map(([scope, label]) => (
              <button
                type="button"
                key={scope}
                class={cfg.scope === scope ? "on" : ""}
                aria-pressed={cfg.scope === scope}
                onClick={() => update({ scope })}
              >
                {label}
              </button>
            ))}
          </div>
          {cfg.scope === "private" && (
            <>
              <h5 class="rule">Target app</h5>
              <div class="targets" role="group" aria-label="Target app">
                {targets.map((app) => (
                  <button
                    type="button"
                    key={app || "__frontmost__"}
                    class="opt"
                    role="menuitemradio"
                    aria-checked={cfg.target_app === app ? "true" : "false"}
                    onClick={() => update({ target_app: app })}
                  >
                    {TICK}
                    <span><b title={app || "Frontmost app"}>{app || "Frontmost app"}</b></span>
                  </button>
                ))}
              </div>
            </>
          )}
          <h5 class="rule">Stream</h5>
          <button
            type="button"
            class="switch"
            id="sk-chat-live"
            role="switch"
            aria-checked={cfg.live_video ? "true" : "false"}
            onClick={() => update({ live_video: !cfg.live_video })}
          >
            <span class="track"><span class="knob" /></span>
            <span>
              <span class="swl">Live video socket</span>
              <small>
                {s.live.active && s.live.connected && s.live.chat_id === chatId
                  ? `Live · ${s.live.fps} fps (${s.live.provider})`
                  : s.live.error && cfg.live_video
                    ? s.live.error
                    : s.liveSupported && s.liveTarget
                      ? `Stream video over ${s.liveTarget.provider === "gemini" ? "Gemini" : s.liveTarget.provider === "openai" ? "OpenAI" : s.liveTarget.provider} Live socket.`
                      : `Change-gated stream (${s.settings.stream_fps || 1} fps). Set a Live socket in Settings for realtime video.`}
              </small>
            </span>
          </button>
          <div class="stop-hint">
            {s.live.active && s.live.connected && s.live.chat_id === chatId
              ? `Live video · ${s.live.fps} fps · Esc × 2 stops`
              : `Screen stream · ${s.settings.stream_fps || 1} fps · Esc × 2 stops`}
          </div>
        </div>
      )}
    </div>
  );
}

function renderInlineAnswer(raw: string) {
  const lines = raw.split(/\r?\n/).filter((l) => l.trim().length > 0);
  return lines.map((line, idx) => {
    const parts = line.split(/(`[^`]+`)/g);
    return (
      <p key={idx} class="sk-ans-line">
        {parts.map((part, j) =>
          part.startsWith("`") && part.endsWith("`") && part.length > 2
            ? <code key={j}>{part.slice(1, -1)}</code>
            : <span key={j}>{part}</span>
        )}
      </p>
    );
  });
}

export function SkydiveOverlay() {
  const s = skydive.use();
  const [copied, setCopied] = useState(false);
  const [vp, setVp] = useState(() => ({ w: typeof window !== "undefined" ? window.innerWidth : 1440, h: typeof window !== "undefined" ? window.innerHeight : 900 }));
  useEffect(() => {
    const onResize = () => setVp({ w: window.innerWidth, h: window.innerHeight });
    window.addEventListener("resize", onResize, { passive: true });
    return () => window.removeEventListener("resize", onResize);
  }, []);
  const hud = s.hud;
  const guide = s.guide;
  const showHud = hud.phase !== "idle";
  const answers = guide.filter((g) => g.kind === "answer");
  const shapes = guide.filter((g) => g.kind !== "answer");
  const answerText = answers.map((a) => a.text).join("\n\n");

  const copyAnswer = async () => {
    if (!answerText) return;
    try {
      await navigator.clipboard.writeText(answerText);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {}
  };

  const insertAnswer = () => {
    if (!answerText) return;
    const prev = text();
    setText(prev ? prev.trimEnd() + "\n" + answerText : answerText, true);
    void skydiveControl("clear_guide");
  };

  if (!showHud && !guide.length) return null;

  return (
    <>
      {guide.length > 0 && (
        <div class="sk-guide-layer" aria-label="Guide overlay">
          <svg class="sk-guide-svg" width={vp.w} height={vp.h} viewBox={`0 0 ${vp.w} ${vp.h}`} aria-hidden="true">
            <defs>
              <marker id="sk-arrowhead" markerWidth="8" markerHeight="8" refX="6" refY="4" orient="auto">
                <path d="M1 1.2L6.8 4L1 6.8" fill="none" stroke="var(--accent)" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" />
              </marker>
            </defs>
            {shapes.map((it) => {
              if (it.kind === "box") {
                return (
                  <g key={it.id}>
                    <rect class="sk-g-box" x={it.x} y={it.y} width={Math.max(12, it.w)} height={Math.max(12, it.h)} rx="10" />
                    {it.text && (
                      <g transform={`translate(${it.x + Math.max(12, it.w) + 10}, ${it.y + Math.max(12, it.h) / 2 - 12})`}>
                        <rect class="sk-g-tag-bg" width={Math.max(54, it.text.length * 7.5 + 18)} height="24" rx="12" />
                        <text class="sk-g-tag-txt" x="9" y="16">{it.text}</text>
                      </g>
                    )}
                  </g>
                );
              }
              if (it.kind === "arrow") {
                const mx = (it.x + it.x2) / 2 + 34;
                const my = (it.y + it.y2) / 2;
                return <path key={it.id} class="sk-g-arrow" d={`M ${it.x} ${it.y} Q ${mx} ${my} ${it.x2} ${it.y2}`} marker-end="url(#sk-arrowhead)" />;
              }
              if (it.kind === "step") {
                return (
                  <g key={it.id} transform={`translate(${it.x}, ${it.y})`}>
                    <circle class="sk-g-step-bg" r="11" />
                    <text class="sk-g-step-txt" text-anchor="middle" y="4">{it.num || 1}</text>
                  </g>
                );
              }
              if (it.kind === "label" && it.text) {
                return (
                  <g key={it.id} transform={`translate(${it.x}, ${it.y})`}>
                    <rect class="sk-g-tag-bg" width={Math.max(48, it.text.length * 7.5 + 18)} height="24" rx="12" />
                    <text class="sk-g-tag-txt" x="9" y="16">{it.text}</text>
                  </g>
                );
              }
              return null;
            })}
          </svg>
          {answerText && (
            <div class="sk-guide-card" role="dialog" aria-label="Fridae Guide">
              <div class="sk-gc-head">
                <span class="sk-gc-brand">Fridae · Guide</span>
                <button type="button" class="linkish" onClick={() => void skydiveControl("clear_guide")}>Esc to clear</button>
              </div>
              <div class="sk-gc-body">{renderInlineAnswer(answerText)}</div>
              <div class="sk-gc-foot">
                <button type="button" class="pill sm" onClick={() => void copyAnswer()}>{copied ? "Copied" : "Copy"}</button>
                <button type="button" class="pill sm" onClick={insertAnswer}>Insert</button>
              </div>
            </div>
          )}
        </div>
      )}

      {showHud && (
        <div class={"sk-hud phase-" + hud.phase} id="skydive-hud" role="status" aria-live="polite">
          {hud.phase === "listening" && (
            <>
              <span class="sk-hud-wave"><VoiceWave compact /></span>
              <span class="sk-hud-txt">{hud.label || "Listening"}</span>
            </>
          )}
          {hud.phase === "thinking" && (
            <>
              <span class="sk-hud-stars"><Stars run size={18} variant="mini" /></span>
              <span class="sk-hud-txt sheen">{hud.label || "Thinking"}</span>
            </>
          )}
          {hud.phase === "acting" && (
            <>
              <span class="sk-dot live" aria-hidden="true" />
              <span class="sk-hud-txt">{hud.label || "Acting on screen"}</span>
              <kbd class="sb-kbd">Esc × 2</kbd>
              <button type="button" class="sk-stop" title="Stop (Esc × 2)" aria-label="Stop" onClick={() => void skydiveControl("stop", { chat: hud.chat_id })}>
                <svg width="9" height="9" viewBox="0 0 9 9" fill="currentColor" aria-hidden="true"><rect width="9" height="9" rx="2" /></svg>
              </button>
            </>
          )}
          {hud.phase === "paused" && (
            <>
              <span class="sk-dot warn" aria-hidden="true" />
              <span class="sk-hud-txt">Paused · {hud.paused_reason || "you moved the mouse"}</span>
              <button type="button" class="pill sm" onClick={() => void skydiveControl("resume")}>Resume</button>
              <button type="button" class="sk-stop" title="Stop" aria-label="Stop" onClick={() => void skydiveControl("stop", { chat: hud.chat_id })}>
                <svg width="9" height="9" viewBox="0 0 9 9" fill="currentColor" aria-hidden="true"><rect width="9" height="9" rx="2" /></svg>
              </button>
            </>
          )}
          {hud.phase === "done" && (
            <>
              <svg class="sk-check" width="13" height="13" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 7.5 5.5 10.5 11.5 3.5" /></svg>
              <span class="sk-hud-txt">
                {hud.label || "Done"}
                {typeof hud.took_ms === "number" ? ` · ${Math.max(1, hud.took_ms)} ms` : ""}
              </span>
            </>
          )}
        </div>
      )}
    </>
  );
}
