import { useRef, useState } from "preact/hooks";
import { api } from "../api";
import { useStore } from "../store";
import { openSetup } from "../windows";
import { baseName } from "../project/kind";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { Segmented } from "../ui/Segmented";
import { Brief, pick } from "./Brief";
import { attach, uploading } from "./files";
import { guides } from "./data";
import { engineInstall, engineReady, engineKnown } from "./engine";
import { form, lib, prChats, prNote, promoPick, scope, setChats, setForm, upsert } from "./lib";
import { guideLinks, isCaramelVoice, isElevenLabsVoice, voiceOptions, voiceReady } from "./model";
import { tts } from "./voice";
import { Listen, VoiceFields } from "./VoiceControls";

function EngineRow() {
  const e = useStore((s) => s.engine);
  return (
    <div class={"eng-row compact" + (e?.ready ? " ready" : "")} id="pr-engine">
      <p class="sub eng-state" title={e?.title}>{e ? e.short : "Checking the Shorts renderer..."}</p>
      <div class="act"><button class="pill sm eng-install" hidden={!e?.button} disabled={!!e?.running} onClick={() => engineInstall()}>{e?.button || "Install"}</button></div>
      <div class="eng-bar" hidden={!e || e.bar < 0}><i style={e && e.bar >= 0 ? `width: ${e.bar}%` : undefined} /></div>
      <pre class="eng-error">{e ? e.error : ""}</pre>
    </div>
  );
}

function Voiceover() {
  const f = form.use(), engine = tts.use(), box = useRef<HTMLTextAreaElement>(null);
  const options = f.options || voiceOptions(engine?.settings);
  const supportsPreview = isCaramelVoice(options.voice) || isElevenLabsVoice(options.voice);
  const ready = voiceReady(engine, options.voice);
  const pause = (ms: number) => {
    const el = box.current;
    el.focus();
    el.setRangeText(`<p:${ms}>`, el.selectionStart, el.selectionEnd, "end");
    setForm({ voice: el.value });
  };
  return <div class="pr-voice">
    <div class="pr-title"><label class="pr-label" for="pr-voice">Voiceover <small>Optional</small></label>
      <VoiceFields value={options} change={patch => setForm({ options: { ...options, ...patch } })} />
    </div>
    <div class="pr-compose">
      <textarea class="pr-brief" id="pr-voice" ref={box} rows={2} maxLength={4000} value={f.voice}
        placeholder="Write the narration, or leave blank for no voiceover." onInput={e => setForm({ voice: e.currentTarget.value })} />
      {supportsPreview && <div class="pr-cbar"><span class="pr-clips-n">Pause</span>
        {[200, 500, 900].map(ms => <button class="pill sm" title={`<p:${ms}>`} onClick={() => pause(ms)}>{ms} ms</button>)}
        <span class="grow" />
        {ready ? <Listen text={f.voice} options={options} /> :
          <button class="linkish" onClick={() => openSetup(isElevenLabsVoice(options.voice) ? "connections" : "voice")}>
            {isElevenLabsVoice(options.voice) ? "Connect ElevenLabs" : "Set up Caramel-2"}
          </button>}
      </div>}
    </div>
  </div>;
}

export function NewShort() {
  const f = form.use(), nav = useStore(s => s.nav), projects = useStore(s => s.projects);
  const chats = useStore(s => s.chats).filter(c => !c.helper && !c.agentOwner);
  const { items, error, loading } = guides.use(), engine = tts.use();
  useStore(s => s.engine);
  const web = useStore(s => s.status.web_mode), musicPicker = useRef<HTMLInputElement>(null), progress = uploading.use();
  const [busy, setBusy] = useState(false);
  const target = chats.find(c => c.id === (f.target ?? nav.chat));
  const project = projects.find(p => p.path === (target ? target.project : nav.proj))?.path || null;
  const selected = items.find(g => g.id === f.guide);
  const { links, text } = guideLinks(f.brief);
  const references = [...new Set([...f.references, ...links])];
  const why = !engineReady() ? (engineKnown() ? "Install the renderer first." : "Checking the renderer…")
    : loading && f.guide ? "Loading style guide…" : !text ? "Describe the short to get started." : !f.clips.length && !references.length ? "Attach a clip or paste a reference link."
    : f.clips.length > 60 ? "Use up to 60 clips." : references.length > 12 ? "Use up to 12 references." : f.voice.length > 4000 ? "Shorten the voiceover to 4,000 characters." : "";
  const make = async () => {
    const options = f.options || voiceOptions(engine?.settings);
    const previous = [...lib.get().values()].filter(c => c.agent === target?.id).map(c => c.id);
    setBusy(true);
    try {
      const r = await api("/api/shorts/start", {
        agent: target?.id || null, project, in_chat: !!target, brief: text, clips: f.clips, references,
        guide_id: selected?.id || "", guide_name: selected?.name || "", auto_learn: f.learn,
        length: f.length, voice_text: f.voice.trim(), voice_model: options.voice, voice_tone: options.tone,
        voice_best_of: options.best_of, music: f.music || null, mute_game_sound: f.mute,
      });
      if (!r.ok || (!r.card?.id && !r.agent)) { prNote(r.error || "Could not start the short."); return; }
      if (r.card) upsert(r.card);
      else setChats([...prChats.get().filter(x => x.agent !== r.agent), {
        agent: r.agent, title: text.split(/\s+/).slice(0, 6).join(" "), at: Date.now(), project, previous,
      }]);
      setForm({ clips: [], music: "", references: [], brief: "", voice: "", mute: false, msg: "" });
      scope.set("all");
      promoPick.set(r.card?.id || "chat:" + r.agent);
    } catch { prNote("Could not reach Fridae."); }
    finally { setBusy(false); }
  };
  return <div class="pr-new">
    <h2>New short</h2>
    <EngineRow />
    <Brief value={{ text: f.brief, clips: f.clips, references: f.references }}
      change={v => setForm({ brief: v.text, clips: v.clips, references: v.references })} />
    <div class="sg">
      <SettingsRow title="Style guide" labelFor="pr-guide" desc={error || undefined}
        ctl={<select class="r-sel" id="pr-guide" value={selected?.id || ""} onChange={e => {
          const id = e.currentTarget.value;
          setForm({ guide: id, learn: items.find(g => g.id === id)?.auto_learn ?? true });
        }}>
          <option value="">{f.learn || selected ? "Auto-learn new guide from this short" : "No guide"}</option>
          {items.map(g => <option value={g.id}>{g.name}</option>)}
        </select>} />
      <SettingsRow title="Auto-learn from this short" labelFor="pr-learn"
        ctl={<Switch id="pr-learn" on={f.learn} onChange={learn => setForm({ learn })} />} />
      <SettingsRow title="Length" ctl={<Segmented cls="seg" id="pr-length" label="Length" value={f.length}
        options={[15, 30, 60].map(value => ({ value, label: value + " s" }))} onPick={length => setForm({ length })} />} />
      <SettingsRow title="Target chat" labelFor="pr-target" ctl={<select id="pr-target" class="r-sel"
        value={target?.id || ""} onChange={e => setForm({ target: e.currentTarget.value })}>
        {chats.map(c => <option value={c.id}>{c.name || "Untitled chat"}{c.id === nav.chat ? " (current)" : ""}</option>)}
        <option value="">New chat</option>
      </select>} />
    </div>
    <Voiceover />
    <details class="pr-more"><summary><svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.4"><path d="M3 1l4 4-4 4"/></svg>Music &amp; original sound{f.music && " · " + baseName(f.music)}</summary>
      <div><div class="act">
      {web && <input ref={musicPicker} type="file" hidden accept=".mp3,.wav,.m4a,.ogg" onChange={e => {
        void attach([...e.currentTarget.files]); e.currentTarget.value = "";
      }} />}
      <button class="pill sm" disabled={!!progress} onClick={async () => {
        if (web) { musicPicker.current?.click(); return; }
        try { const [music] = await pick("music"); if (music) setForm({ music }); } catch (e) { prNote(e.message); }
      }}>{f.music ? "Change music" : "Choose music"}</button>
      {f.music && <button class="linkish" onClick={() => setForm({ music: "" })}>Remove music</button>}</div>
      <Switch label="Mute original sound" on={f.mute} onChange={mute => setForm({ mute })} /></div>
    </details>
    <div class="pr-go"><button class="pill main" id="pr-make" disabled={busy || !!why || !!progress} onClick={make}>{busy ? "Starting…" : "Create short"}</button>
      <span class="r-note" role="status">{Date.now() < f.msgUntil ? f.msg : why}</span>
    </div>
  </div>;
}
