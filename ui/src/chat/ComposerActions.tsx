import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { finishVoice, startVoice, type VoiceState } from "./voiceNote";

// Blend from the Send arrow toward either end state.
const shapes = {
  mic:  { mic: 1, check: 0 },
  send: { mic: 0, check: 0 },
  done: { mic: 0, check: 1 },
};

function ActionIcon({ mode }: { mode: keyof typeof shapes }) {
  const target = shapes[mode];
  const current = useRef(target);
  const [points, setPoints] = useState(target);
  useLayoutEffect(() => {
    const from = current.current;
    if (from === target) return;
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
      setPoints(current.current = target);
      return;
    }
    // A reversal starts at the last frame, even on a single quick backspace.
    const start = performance.now();
    let frame: number;
    const step = (now: number) => {
      const t = Math.max(0, Math.min(1, (now - start) / 260));
      const ease = 1 - (1 - t) ** 2;
      current.current = t === 1 ? target : {
        mic: from.mic + (target.mic - from.mic) * ease,
        check: from.check + (target.check - from.check) * ease,
      };
      setPoints(current.current);
      if (t < 1) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [target]);

  const { mic, check } = points;
  const blend = (send: number, capsule: number, tick: number) =>
    send + (capsule - send) * mic + (tick - send) * check;
  // The two sides of the arrowhead coincide to make a round microphone capsule.
  const x = blend(8, 8, 6.2), y = blend(3, 3.56, 11.6);
  const left = `${blend(3.5, 8, 2.8)} ${blend(7.5, 6.96, 8.2)}`;
  const right = `${blend(12.5, 8, 13)} ${blend(7.5, 6.96, 4.8)}`;
  // Fold the cradle early, so the shaft meets the opening arrowhead without a loop.
  const fold = mic ** 3, arm = 5.24 * fold, control = 2.9 * fold;
  const rim = blend(3, 7.2, 11.6), bend = blend(5, 10.1, 11.6);
  const base = 7 + 5.44 * fold + 4.6 * check, foot = blend(13, 14.52, 11.6);
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor"
      stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path stroke-width={blend(1.8, 1.65, 0)}
        d={`M${x-arm} ${rim} C${x-arm} ${bend} ${x-control} ${base} ${x} ${base} V${foot} V${base} C${x+control} ${base} ${x+arm} ${bend} ${x+arm} ${rim}`} />
      <path stroke-width={blend(1.8, 5.29, 1.9)} d={`M${left} L${x} ${y} L${right}`} />
    </svg>
  );
}

export function DraftMic() {
  return (
    <button type="button" class="icon c-dictate" title="Dictate more" aria-label="Dictate more"
      onClick={() => void startVoice()}>
      <ActionIcon mode="mic" />
    </button>
  );
}

type Actions = {
  v: VoiceState; mic: boolean; stop: boolean; steer: boolean;
  label: string; title: string; disabled: boolean; onSend: () => void;
};

export function ComposerActions({ v, mic, stop, steer, label, title, disabled, onSend }: Actions) {
  const voice = v.on || mic, showStop = stop && !v.on;
  const hint = !v.on ? "Start dictation" : v.phase === "listening" ? "Finish dictation (Enter)" : v.status;
  return (
    <div class={"c-actions" + (showStop && mic ? " with-stop" : "")}>
      {(voice || !stop) && (
        <button type="button" class={"send" + (voice ? " c-mic" : steer ? " steer" : "")}
          id={voice ? undefined : "send"} title={voice ? hint : title} aria-label={voice ? hint : label}
          disabled={voice ? v.on && v.phase !== "listening" : disabled}
          onClick={voice ? () => void (v.on ? finishVoice() : startVoice()) : onSend}>
          <span class="stars" aria-hidden="true" />
          <ActionIcon mode={v.on ? "done" : mic ? "mic" : "send"} />
        </button>
      )}
      {showStop && (
        <button type="button" class="send stop" id="send" title="Stop" aria-label="Stop" disabled={disabled} onClick={onSend}>
          <svg class="i-stop" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true"><rect width="12" height="12" rx="2.5" fill="currentColor" /></svg>
        </button>
      )}
    </div>
  );
}
