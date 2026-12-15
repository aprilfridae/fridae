/* Dictation lives in the composer. Only the meter and cancel action sprout above it. */
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { cancelVoice, finishVoice, voiceLevel, type VoiceState } from "./voiceNote";
import { Sprout } from "./Sprout";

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
      {v.prefix && <span class="vn-prefix">{v.prefix}</span>}
      {words.length ? words.map((word, i) =>
        <span key={i + ":" + word} style={{ animationDelay: Math.min(100, i * 16) + "ms" }}>
          {i ? " " : ""}{word}{i === words.length - 1 && caret}
        </span>) : caret}
    </div>
  );
}

export function VoiceWave({ compact = false, cls, level }: { compact?: boolean; cls?: string; level?: () => number }) {
  const ref = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    const canvas = ref.current!, ctx = canvas.getContext("2d");
    if (!ctx) return;
    const samples = new Float32Array(1024), still = matchMedia("(prefers-reduced-motion: reduce)");
    const W = compact ? 240 : 720, H = compact ? 64 : 114, steps = compact ? 96 : 240;
    let frame = 0, last = performance.now(), volume = 0;
    const draw = (now: number) => {
      const dt = Math.min(80, now - last);
      last = now;
      const target = level ? level() : voiceLevel(samples);
      volume += (target - volume) * (1 - Math.exp(-dt / (target > volume ? 42 : 155)));
      const t = still.matches ? 1.4 : now / 1000;
      ctx.clearRect(0, 0, W, H);
      ctx.strokeStyle = getComputedStyle(canvas).color;
      // The overlaid lines travel at different phases but meet at both ends.
      const sin = Math.sin, mid = H / 2, amp = compact ? (still.matches ? 16 : 6 + 22 * volume) : (still.matches ? 30 : 9 + 44 * volume);
      for (let j = 0; j < 10; j++) {
        ctx.globalAlpha = j ? .11 + .21 * (1 - j / 10) : .99;
        ctx.lineWidth = compact ? (j ? 1.8 : 3.2) : (j ? 2.7 : 4.8);
        ctx.beginPath();
        for (let i = 0; i <= steps; i++) {
          const x = i / steps, phase = x * Math.PI * 2;
          const u = phase * 3.3 - t * 4.8 + j * .26, drift = phase * 1.4 + t * 3.2 + j * .18;
          const wave = .66 * sin(u + .7 * sin(drift)) + .28 * sin(phase * 5.6 + t * 4 + j * .38) + .18 * sin(phase * 8 - t * 6 - j * .52);
          const envelope = sin(x * Math.PI) ** 1.6 * (.86 + .14 * sin(drift));
          ctx.lineTo((i / steps) * W, mid + wave * envelope * amp);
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
  }, [compact, level]);
  return <canvas ref={ref} class={cls} width={compact ? 240 : 720} height={compact ? 64 : 114} aria-hidden="true" />;
}

export function VoiceBar({ v }: { v: VoiceState }) {
  return (
    <Sprout open={v.on} id="dictation-wrap" cls="voice-sprout" kind="dictation">
      <div class="vn-meter" role="group" aria-label="Dictation">
        {v.status ? <span role="status">{v.status}</span> : <VoiceWave />}
        <button class="vn-x" type="button" aria-label="Cancel dictation" title="Cancel dictation (Esc)" onClick={cancelVoice}>
          <svg width="12" height="12" viewBox="0 0 12 12" stroke="currentColor" stroke-linecap="round" stroke-width="1.6" aria-hidden="true"><path d="M2 2L10 10M2 10L10 2" /></svg>
        </button>
      </div>
    </Sprout>
  );
}
