import { useEffect, useRef } from "preact/hooks";
import { isCaramelVoice, isElevenLabsVoice, tones, voiceList, voiceReady, type Voice } from "./model";
import { playback, speak, stopVoice, tts } from "./voice";

export function VoiceFields({ value, change, disabled, defaults }: {
  value: Voice; change(patch: Partial<Voice>): void; disabled?: boolean; defaults?: boolean;
}) {
  const engine = tts.use();
  const list = voiceList(engine, defaults);
  const caramel = isCaramelVoice(value.voice);
  const eleven = isElevenLabsVoice(value.voice);
  const hasSelected = list.some(([id]) => id === value.voice);
  return <div class="pr-voices">
    <select class="r-sel" aria-label="Voice" disabled={disabled} value={value.voice} onChange={e => change({ voice: e.currentTarget.value })}>
      {list.map(([id, label]) => <option key={id} value={id}>{label}</option>)}
      {!hasSelected && value.voice && <option value={value.voice}>{value.voice}</option>}
    </select>
    {!eleven && <>
      <select class="r-sel" aria-label="Tone" disabled={disabled || !caramel} value={value.tone} onChange={e => change({ tone: e.currentTarget.value })}>
        {tones.map(t => <option value={t}>{t[0].toUpperCase() + t.slice(1)}</option>)}
      </select>
      <select class="r-sel" aria-label="Quality" disabled={disabled || !caramel} value={value.best_of} onChange={e => change({ best_of: Number(e.currentTarget.value) })}>
        {[2, 3].includes(value.best_of) && <option value={value.best_of}>Best of {value.best_of}</option>}
        <option value="4">Best of 4</option><option value="1">Fast (1 take)</option>
      </select>
    </>}
  </div>;
}

export function Listen({ text, reply, options }: { text: string; reply?: object; options?: Voice }) {
  const owner = useRef(reply || {}).current, state = playback.use(), engine = tts.use();
  const here = state?.owner === owner ? state : null, active = here && !here.error;
  useEffect(() => () => stopVoice(owner), [owner]);
  const chosen = options?.voice || engine?.settings?.voice;
  if (!voiceReady(engine, chosen)) return null;
  const title = active ? (here.loading ? "Cancel preview" : "Stop") : reply ? "Listen" : "Preview voice";
  return <>
    <button class={reply ? "linkish pr-listen" : "pill sm pr-listen"} type="button" aria-label={title} aria-pressed={!!active}
      title={here?.error || title} onClick={() => speak(owner, text.trim() || "Every sound has a shape. Let’s hear yours.", options)}>
      <svg aria-hidden="true" width="12" height="12" viewBox="0 0 16 16" fill="currentColor">
        {active ? <rect x="3" y="3" width="10" height="10" rx="2" /> : <path d="M4 2.6Q4 1.4 5.1 2L14 7.3Q15 8 14 8.7L5.1 14Q4 14.6 4 13.4Z" />}
      </svg>{title}
    </button>
    {here?.error && <small class="sub warn" role="alert">{here.error}</small>}
  </>;
}
