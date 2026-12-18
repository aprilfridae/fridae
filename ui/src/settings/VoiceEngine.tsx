import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { Listen, VoiceFields } from "../promos/VoiceControls";
import { voiceOptions, voiceReady } from "../promos/model";
import { loadVoice, stopVoice, tts, voiceError } from "../promos/voice";
import { showPage } from "./state";

export function VoiceEngine() {
  const failed = voiceError.use(), v = tts.use(), [busy, setBusy] = useState(false), [error, setError] = useState("");
  useEffect(() => { void loadVoice(); }, []);
  const act = async (action: string, body = {}) => {
    setBusy(true); setError("");
    try {
      if (action === "remove") stopVoice();
      const r = await api("/api/tts/" + action, body);
      if (r.ok === false) setError(r.error || "Could not update voice settings.");
      else if (action === "settings" && r.settings) tts.set({ ...v, settings: r.settings });
      else if (r.tts?.settings) tts.set(r.tts);
      else await loadVoice();
    } catch { setError("Could not reach the voice engine."); }
    finally { setBusy(false); }
  };
  if (failed) return <SettingsRow title="Caramel-2" desc={failed}
    ctl={<button class="pill" onClick={loadVoice}>Retry</button>} />;
  const state = !v ? "Checking…" : v.running ? "Installing " + (v.step || "") + " · " + Math.round((v.fraction || 0) * 100) + "%"
    : v.model ? (v.backend ? `Ready · ${v.backend}` : "Ready")
    : v.weights ? "Weights saved · repair runtime" : "2.55 GB download";
  const el = v?.elevenlabs;
  const elDesc = el?.connected
    ? [
        "Connected",
        el.voice_count ? `${el.voice_count} ${el.voice_count === 1 ? "voice" : "voices"}` : "",
        el.tier ? el.tier.charAt(0).toUpperCase() + el.tier.slice(1) : "",
      ].filter(Boolean).join(" · ")
    : "Cloud voices via your ElevenLabs API key · Not connected";
  const canSpeak = voiceReady(v, v?.settings?.voice);
  return <>
    <SettingsRow title="Caramel-2" desc={`naklecha/caramel-2 · 48 kHz local voice · ${state}`}
      ctl={<button class="pill" disabled={!v || v.running || busy} onClick={() => act(v.model ? "remove" : "setup")}>{v?.model ? "Remove" : v?.weights ? "Repair" : "Install"}</button>}>
      {(error || v?.error) && <p role="alert">{error || v.error}</p>}
    </SettingsRow>
    <SettingsRow title="ElevenLabs" desc={elDesc}
      ctl={
        <div class="pr-voices">
          {el?.connected && el.models?.length ? (
            <select class="r-sel" aria-label="ElevenLabs model" disabled={busy} value={el.model_id}
              onChange={e => act("elevenlabs", { action: "model", model_id: e.currentTarget.value })}>
              {el.models.map(m => <option key={m.id} value={m.id}>{m.label}</option>)}
            </select>
          ) : null}
          <button class="pill" disabled={busy} onClick={() => showPage("connections", "set-elevenlabs")}>
            {el?.connected ? "Manage" : "Connect"}
          </button>
        </div>
      } />
    {v && <>
      <SettingsRow title="Voice defaults" ctl={<VoiceFields defaults value={voiceOptions(v.settings)} disabled={busy} change={patch => act("settings", patch)} />} />
      <SettingsRow title="Speak chat replies" labelFor="tts-replies"
        ctl={<Switch id="tts-replies" disabled={busy || !canSpeak} on={!!v.settings.speak_replies} onChange={speak_replies => act("settings", { speak_replies })} />} />
      {canSpeak && <SettingsRow title="Voice preview" desc="Every sound has a shape. Let’s hear yours." ctl={<Listen text="" />} />}
    </>}
  </>;
}
