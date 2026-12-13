/* Dictation lives in the composer. Only the meter and cancel action sprout above it. */
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { cancelVoice, finishVoice, startVoice, voiceLevel, type VoiceState } from "./voiceNote";
import { Sprout } from "./Sprout";

export function MicButton({ v }: { v: VoiceState }) {
  const label = !v.on ? "Start dictation" : v.phase === "listening" ? "Finish dictation (Enter)" : v.status;
  return (
    <button class="send c-mic" type="button" title={label} aria-label={label} disabled={v.on && v.phase !== "listening"}
      onClick={() => void (v.on ? finishVoice() : startVoice())}>
      <span class="stars" aria-hidden="true" />
      <svg class={v.on ? "vn-hidden" : ""} width="17" height="17" viewBox="0 0 18 18" fill="currentColor" aria-hidden="true">
        <rect x="6.2" y="1.5" width="5.6" height="9.2" rx="2.8" />
        <path d="M3.45 8.15a5.55 5.55 0 0 0 11.1 0M9 13.7v2.2" stroke="currentColor" stroke-linecap="round" fill="none" stroke-width="1.75" />
      </svg>
      <svg class={v.on ? "" : "vn-hidden"} width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.8 8.2l3.4 3.4L13 4.8" /></svg>
    </button>
  );
}

export function VoiceDraft({ v }: { v: VoiceState }) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current!;
    el.scrollTop = el.scrollHeight;
  }, [v.text]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing || (e.key !== "Escape" && e.key !== "Enter")) return;
      if (e.target !== document.body && !(e.target instanceof Element && e.target.closest(".c-mic, #box"))) return;
      e.preventDefault(); e.stopPropagation();
      if (e.key === "Escape") cancelVoice();
      else if (!e.repeat) void finishVoice();
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, []);
  // Keep stable words mounted as the recognizer revises the last phrase.
  // The caret travels with the incoming word, including during its fade.
  const words = v.text ? v.text.split(/\s+/) : [];
  const caret = v.phase === "listening" && <i aria-hidden="true" />;
  return (
    <div ref={ref} class="vn-draft" role="status" aria-label="Dictation">
      {words.length ? words.map((word, i) =>
        <span key={i + ":" + word} style={{ animationDelay: Math.min(100, i * 16) + "ms" }}>
          {i ? " " : ""}{word}{i === words.length - 1 && caret}
        </span>) : caret}
    </div>
  );
}

function Meter() {
  const ref = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    const canvas = ref.current!, ctx = canvas.getContext("2d");
    if (!ctx) return;
    const samples = new Float32Array(1024), still = matchMedia("(prefers-reduced-motion: reduce)");
    let frame = 0, last = performance.now(), volume = 0;
    const draw = (now: number) => {
      const dt = Math.min(80, now - last);
      last = now;
      const target = voiceLevel(samples);
      volume += (target - volume) * (1 - Math.exp(-dt / (target > volume ? 42 : 155)));
      const t = still.matches ? 1.4 : now / 1000;
      ctx.clearRect(0, 0, 720, 114);
      ctx.strokeStyle = getComputedStyle(canvas).color;
      // The overlaid lines travel at different phases but meet at both ends.
      const sin = Math.sin;
      for (let j = 0; j < 10; j++) {
        ctx.globalAlpha = j ? .11 + .21 * (1 - j / 10) : .99;
        ctx.lineWidth = j ? 2.7 : 4.8;
        ctx.beginPath();
        for (let i = 0; i <= 240; i++) {
          const x = i / 240, phase = x * Math.PI * 2;
          const u = phase * 3.3 - t * 4.8 + j * .26, drift = phase * 1.4 + t * 3.2 + j * .18;
          const wave = .66 * sin(u + .7 * sin(drift)) + .28 * sin(phase * 5.6 + t * 4 + j * .38) + .18 * sin(phase * 8 - t * 6 - j * .52);
          const envelope = sin(x * Math.PI) ** 1.6 * (.86 + .14 * sin(drift));
          ctx.lineTo(i * 3, 57 + wave * envelope * (still.matches ? 30 : 9 + 44 * volume));
        }
        ctx.stroke();
      }
      if (!still.matches) frame = requestAnimationFrame(draw);
    };
    const restart = () => { cancelAnimationFrame(frame); draw(performance.now()); };
    restart();
    still.addEventListener("change", restart);
    window.addEventListener("themechange", restart);
    return () => {
      cancelAnimationFrame(frame);
      still.removeEventListener("change", restart);
      window.removeEventListener("themechange", restart);
    };
  }, []);
  return <canvas ref={ref} width="720" height="114" aria-hidden="true" />;
}

export function VoiceBar({ v }: { v: VoiceState }) {
  return (
    <Sprout open={v.on} id="dictation-wrap" cls="voice-sprout" kind="dictation">
      <div class="vn-meter" role="group" aria-label="Dictation">
        {v.status ? <span role="status">{v.status}</span> : <Meter />}
        <button class="vn-x" type="button" aria-label="Cancel dictation" title="Cancel dictation (Esc)" onClick={cancelVoice}>
          <svg width="12" height="12" viewBox="0 0 12 12" stroke="currentColor" stroke-linecap="round" stroke-width="1.6" aria-hidden="true"><path d="M2 2L10 10M2 10L10 2" /></svg>
        </button>
      </div>
    </Sprout>
  );
}
