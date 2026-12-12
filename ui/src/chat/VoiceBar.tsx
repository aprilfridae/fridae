/* The composer's microphone button and the recording bar that takes the box's place while a voice message is made. */
import { useEffect, useRef } from "preact/hooks";
import { cancelVoice, clock, finishVoice, startVoice, type VoiceState } from "./voiceNote";

const MIC = "M12 15a4 4 0 0 0 4-4V6a4 4 0 1 0-8 0v5a4 4 0 0 0 4 4Zm6-4a6 6 0 0 1-12 0H4a8 8 0 0 0 7 7.93V22h2v-3.07A8 8 0 0 0 20 11Z";

export function MicButton() {
  return (
    <button class="c-mic" type="button" aria-label="Record a voice message" title="Record a voice message. It is transcribed on this computer and sent with the recording." onClick={() => void startVoice()}>
      <svg width="16" height="16" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d={MIC} /></svg>
    </button>
  );
}

export function VoiceBar({ v }: { v: VoiceState }) {
  const bars = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") { ev.preventDefault(); ev.stopPropagation(); cancelVoice(); }
      else if (ev.key === "Enter" && !ev.shiftKey && !ev.isComposing && v.phase === "rec") { ev.preventDefault(); void finishVoice(); }
    };
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [v.phase]);
  useEffect(() => { if (bars.current) bars.current.scrollLeft = bars.current.scrollWidth; }, [v.levels.length]);
  const working = v.phase === "busy" || v.phase === "model";
  const label = v.phase === "model" ? `${v.note} · ${Math.round(v.fraction * 100)}%` : v.phase === "busy" ? v.note : "";
  return (
    <div class={"vn " + v.phase} role="group" aria-label="Voice message">
      <button class="vn-x" type="button" aria-label="Cancel the voice message" title="Cancel (Esc)" onClick={cancelVoice}>
        <svg width="10" height="10" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><path d="M1.5 1.5l6 6M7.5 1.5l-6 6" /></svg>
      </button>
      <span class="vn-dot" aria-hidden="true" />
      <span class="vn-bars" ref={bars} aria-hidden="true">
        {v.levels.map((l, i) => <i key={i} style={{ height: Math.max(8, Math.round(l * 100)) + "%" }} />)}
      </span>
      <span class="vn-time" aria-live="polite">{working ? label : clock(v.secs)}</span>
      <button class="send" type="button" aria-label="Send the voice message" title="Send (Enter)" disabled={working} onClick={() => void finishVoice()}>
        <span class="stars" aria-hidden="true" />
        {working
          ? <svg class="vn-wait" width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M8 2.5a5.5 5.5 0 1 1-5.2 3.7" /></svg>
          : <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M8 13V3M3.5 7.5 8 3l4.5 4.5" /></svg>}
      </button>
    </div>
  );
}
