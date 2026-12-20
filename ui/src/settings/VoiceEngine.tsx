import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { useStore } from "../store";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { Listen, VoiceFields } from "../promos/VoiceControls";
import { defaultVoiceOptions, voiceReady } from "../promos/model";
import { loadVoice, stopVoice, tts, voiceError } from "../promos/voice";

export function VoiceEngine() {
  const failed = voiceError.use(), v = tts.use(), engineReady = useStore(s => !!s.engine?.ready);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<{ engine?: string; text: string }>({ text: "" });
  useEffect(() => { void loadVoice(); }, [engineReady]);
  const act = async (action: string, body: Record<string, unknown> = {}) => {
    const scope = typeof body.engine === "string" ? body.engine : "caramel-2";
    setBusy(true); setErr({ text: "" });
    try {
      if (action === "remove") stopVoice();
      const r = await api("/api/tts/" + action, body);
      if (r.ok === false) setErr({ engine: scope, text: r.error || "Could not update voice settings." });
      else if (action === "settings" && r.settings) {
        const cur = tts.get();
        if (cur) tts.set({ ...cur, settings: r.settings });
      } else if (r.tts?.settings) tts.set(r.tts);
      else await loadVoice();
    } catch { setErr({ engine: scope, text: "Could not reach the voice engine." }); }
    finally { setBusy(false); }
  };
  if (failed) return <SettingsRow title="Voice engines" desc={failed}
    ctl={<button class="pill" onClick={loadVoice}>Retry</button>} />;
  const state = !v ? "Checking…" : v.running ? "Installing " + (v.step || "") + " · " + Math.round((v.fraction || 0) * 100) + "%"
    : v.model ? (v.backend ? `Ready · ${v.backend}` : "Ready")
    : v.weights ? "Weights saved · repair runtime" : "2.55 GB download";
  const stInst = v?.supertonic_install;
  const stState = !v ? "Checking…"
    : stInst?.running ? "Installing " + (stInst.step || "") + " · " + Math.round((stInst.fraction || 0) * 100) + "%"
    : v.supertonic ? "Ready · 10 voices"
    : v.supertonic_available === false ? "Install the Shorts renderer first"
    : "~130 MB offline pack · no Python required";
  const currentVoice = defaultVoiceOptions(v);
  const canSpeak = voiceReady(v, currentVoice.voice);
  const stErr = (err.engine === "supertonic-3" ? err.text : "") || stInst?.error || "";
  const carErr = (err.engine !== "supertonic-3" ? err.text : "") || v?.error || "";
  return <>
    <SettingsRow title="Supertonic 3" desc={`ONNX Runtime CPU · 44.1 kHz · 31 languages · ${stState}`}
      ctl={<button class="pill" disabled={!v || !!stInst?.running || busy || (!v.supertonic && v.supertonic_available === false)}
        onClick={() => act(v.supertonic ? "remove" : "setup", { engine: "supertonic-3" })}>{v?.supertonic ? "Remove" : "Install"}</button>}>
      {stErr && <p role="alert">{stErr}</p>}
    </SettingsRow>
    <SettingsRow title="Caramel-2" desc={`naklecha/caramel-2 · 48 kHz local voice · ${state}`}
      ctl={<button class="pill" disabled={!v || v.running || busy} onClick={() => act(v.model ? "remove" : "setup")}>{v?.model ? "Remove" : v?.weights ? "Repair" : "Install"}</button>}>
      {carErr && <p role="alert">{carErr}</p>}
    </SettingsRow>
    {v && <>
      <SettingsRow title="Voice defaults" ctl={<VoiceFields defaults value={currentVoice} disabled={busy} change={patch => act("settings", patch)} />} />
      <SettingsRow title="Speak chat replies" labelFor="tts-replies"
        ctl={<Switch id="tts-replies" disabled={busy || !canSpeak} on={!!v.settings.speak_replies} onChange={speak_replies => act("settings", { speak_replies })} />} />
      {canSpeak && <SettingsRow title="Voice preview" desc="Every sound has a shape. Let’s hear yours." ctl={<Listen text="" options={currentVoice} />} />}
    </>}
  </>;
}
