/* Settings, General: default AI, follow-up mode, voice & computer use, desktop alerts, background tray, web session, files and notes. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { cell, store, useStore } from "../store";
import { host } from "../host";
import { defaultAi } from "../ai";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Fold } from "./Fold";
import { Segmented } from "../ui/Segmented";
import { SlideTabs } from "../ui/SlideTabs";
import { Press } from "../ui/controls";
import { Switch } from "../ui/Switch";
import { setFollowUp } from "../chat/compose";
import { loadSkydive, saveSkydiveSettings, skydive, type SkydiveMode, type SkydiveScope } from "../chat/skydive";
import { whenOpened } from "./state";

const notes = cell<{ line: string; game: boolean }>({ line: "", game: false });
const sttInfo = cell<{ model: boolean; running: boolean; fraction: number; name: string; error: string }>({ model: false, running: false, fraction: 0, name: "Parakeet TDT 0.6B v3", error: "" });
const count = (c: any, what: string) => `${what}: ${c.notes} ${c.notes === 1 ? "note" : "notes"}, ${c.rules} ${c.rules === 1 ? "house rule" : "house rules"}`;

async function loadNotes() {
  void loadSkydive();
  void api("/api/stt").then((s) => {
    if (s?.ok) sttInfo.set({ model: !!s.model, running: !!s.running, fraction: Number(s.fraction || 0), name: s.model_name || "Parakeet TDT 0.6B v3", error: String(s.error || "") });
  }).catch(() => {});
  let r; try { r = await api("/api/notes?path=" + encodeURIComponent(store.get().curProj)); } catch { return; }
  if (!r?.all) return;
  const lines = [count(r.all, "For everything"), ...(r.game ? [count(r.game, "For this project")] : [])];
  notes.set({ line: lines.join(". ") + ".", game: !!r.game });
}
whenOpened(loadNotes);

const SKYDIVE_MODES: { id: SkydiveMode; label: string }[] = [
  { id: "background", label: "Background" },
  { id: "drive", label: "Drive" },
  { id: "guide", label: "Guide" },
  { id: "dry_run", label: "Dry-run" },
];

const LANGUAGES: [string, string][] = [
  ["", "Auto-detect"], ["en", "English"], ["es", "Spanish"], ["fr", "French"], ["de", "German"],
  ["pt", "Portuguese"], ["it", "Italian"], ["nl", "Dutch"], ["pl", "Polish"], ["ar", "Arabic"],
  ["hi", "Hindi"], ["zh", "Chinese"], ["ja", "Japanese"], ["ko", "Korean"], ["ru", "Russian"], ["tr", "Turkish"], ["uk", "Ukrainian"],
];

export function General() {
  const ais = useStore((s) => s.ais), n = notes.use(), st = useStore((s) => s.status) || {}, webMode = !!st.web_mode, followUp = useStore((s) => s.followUp);
  const sk = skydive.use().settings, stt = sttInfo.use();
  const [pendingAi, setPendingAi] = useState<string | null>(null);
  const [whisperDraft, setWhisperDraft] = useState<string | null>(null);
  const [whisperErr, setWhisperErr] = useState("");
  const [liveUrlDraft, setLiveUrlDraft] = useState<string | null>(null);
  const [liveModelDraft, setLiveModelDraft] = useState<string | null>(null);
  const [liveKeyDraft, setLiveKeyDraft] = useState("");
  const [liveErr, setLiveErr] = useState("");
  const [noteApp, setNoteApp] = useState("");
  const [noteText, setNoteText] = useState("");
  useEffect(() => {
    const onStt = (ev: Event) => {
      const d = (ev as CustomEvent).detail || {};
      const cur = sttInfo.get();
      if (d.done) sttInfo.set({ ...cur, model: true, running: false, fraction: 1, error: "" });
      else if (d.failed) sttInfo.set({ ...cur, running: false, error: String(d.error || "Download failed.") });
      else if (typeof d.fraction === "number") sttInfo.set({ ...cur, running: true, fraction: d.fraction, error: "" });
    };
    window.addEventListener("fridae-stt", onStt);
    return () => window.removeEventListener("fridae-stt", onStt);
  }, []);
  const pickAi = async (id: string) => { setPendingAi(id); try { await api("/api/ai", { choice: id }); await host.refresh(); } finally { setPendingAi(null); } };
  const toggle = (path: string) => async (on: boolean) => { await api(path, { on }); await host.refresh(); };
  const saveWhisper = async () => {
    const val = (whisperDraft ?? sk.stt_whisper_url).trim();
    const r = await saveSkydiveSettings({ stt_whisper_url: val });
    setWhisperErr(r.ok ? "" : r.error || "Could not save URL.");
    if (r.ok) setWhisperDraft(null);
  };
  const addAppNote = async () => {
    if (!noteApp.trim() || !noteText.trim()) return;
    const r = await saveSkydiveSettings({ note_app: noteApp.trim(), note_text: noteText.trim() });
    if (r.ok) { setNoteApp(""); setNoteText(""); }
  };
  const appNoteEntries = Object.entries(sk.app_notes || {});
  return (
    <>
      <Group id="set-chats-start" title="New chats">
        <SettingsRow id="set-default-ai" title="Default AI" labelFor="ai-default"
          ctl={<select id="ai-default" class="r-sel" disabled={pendingAi !== null}
            value={pendingAi ?? defaultAi()} onChange={e => pickAi(e.currentTarget.value)}>
            {ais.map(([id, name]) => <option value={id} key={id}>{name}</option>)}
          </select>} />
        <SettingsRow id="set-followup" title="When a chat is busy"
          ctl={<Segmented id="followup-seg" label="Follow-up behavior" pressed value={followUp} onPick={setFollowUp}
            options={[{ value: "queue", label: "Queue", title: "Wait until the current turn finishes" }, { value: "steer", label: "Steer", title: "Change direction during the current turn" }]} />} />
        <SettingsRow id="set-suggest" labelFor="suggest-on" title={<span title="Suggestions may use a small extra request on your plan. Tab accepts and Escape dismisses.">Suggest the next message</span>}
          ctl={<Switch id="suggest-on" on={st.prompt_suggestions !== false} onChange={toggle("/api/prompt-suggestions")} />} />
      </Group>
      <Group id="set-voice-skydive" find="voice dictation speech parakeet whisper vad skydive computer use screen guide" title="Voice & computer use">
        <SettingsRow id="set-stt-model" title="Local speech model"
          desc={`${stt.name} · on-device, nothing leaves this computer.`}
          ctl={stt.model
            ? <span class="sr-status">Installed</span>
            : <button type="button" class="pill sm" disabled={stt.running} onClick={async () => { const r = await api("/api/stt/setup", {}); if (r?.ok) sttInfo.set({ ...stt, model: !!r.model, running: !!r.running, fraction: Number(r.fraction || 0), error: String(r.error || "") }); }}>
                {stt.running ? `Downloading ${Math.round(stt.fraction * 100)}%` : "Download"}
              </button>}>
          {stt.error && <p class="sr-status" style={{ color: "var(--bad)" }}>{stt.error}</p>}
        </SettingsRow>
        <SettingsRow id="set-stt-vad" labelFor="stt-vad-on" title="Adaptive noise-floor VAD"
          desc="Tracks room noise and ignores background hum during composer dictation."
          ctl={<Switch id="stt-vad-on" on={sk.stt_adaptive_vad} onChange={(on) => void saveSkydiveSettings({ stt_adaptive_vad: on })} />} />
        <SettingsRow id="set-stt-tags" labelFor="stt-tags-on" title="Noise-tag cleanup"
          desc="Strips non-speech hallucinations like [BLANK_AUDIO], (coughing), and ♪."
          ctl={<Switch id="stt-tags-on" on={sk.stt_clean_tags} onChange={(on) => void saveSkydiveSettings({ stt_clean_tags: on })} />} />
        <SettingsRow id="set-skydive-mode" title="Default computer use mode"
          desc="Turn on Screen in any chat composer. Esc × 2 stops immediately."
          ctl={<SlideTabs id="skydive-default-mode" cls="compact" label="Default computer use mode" value={sk.default_mode}
            onChange={(id) => void saveSkydiveSettings({ default_mode: id as SkydiveMode })} items={SKYDIVE_MODES} />} />
        <SettingsRow id="set-skydive-scope" title="Capture scope"
          desc="Private captures only the target app window; never type into password fields."
          ctl={<Segmented id="skydive-default-scope" label="Capture scope" pressed value={sk.default_scope}
            onPick={(v) => void saveSkydiveSettings({ default_scope: v as SkydiveScope })}
            options={[{ value: "private", label: "Private (1 app)" }, { value: "full", label: "Full screen" }]} />} />
        <Fold title="Advanced voice & app notes" id="set-skydive-adv">
          <div class="sg">
            <SettingsRow id="set-stt-lang" title="Speech language" labelFor="stt-lang-sel"
              ctl={<select id="stt-lang-sel" class="r-sel" value={sk.stt_language}
                onChange={(e) => void saveSkydiveSettings({ stt_language: e.currentTarget.value })}>
                {LANGUAGES.map(([code, label]) => <option key={code || "auto"} value={code}>{label}</option>)}
              </select>} />
            <SettingsRow id="set-stt-whisper" title="Local Whisper server" desc="Optional loopback URL (127.0.0.1 / localhost only)."
              ctl={<div style={{ display: "flex", gap: "6px", alignItems: "center" }}>
                <input id="stt-whisper-url" type="text" class="r-sel" placeholder="http://127.0.0.1:8178"
                  value={whisperDraft ?? sk.stt_whisper_url}
                  onInput={(e) => setWhisperDraft(e.currentTarget.value)}
                  onKeyDown={(e) => { if (e.key === "Enter") void saveWhisper(); }} />
                <button type="button" class="pill sm" onClick={() => void saveWhisper()}>Save</button>
              </div>}>
              {whisperErr && <p class="sr-status" style={{ color: "var(--bad)" }}>{whisperErr}</p>}
            </SettingsRow>
            <SettingsRow id="set-skydive-fps" title="Screen stream rate" desc="Change-gated capture cadence (static screens drop duplicate frames)."
              ctl={<Segmented id="skydive-stream-fps" label="Screen stream rate" pressed value={String(sk.stream_fps || 1)}
                onPick={(v) => void saveSkydiveSettings({ stream_fps: Number(v) })}
                options={[{ value: "0.5", label: "0.5 fps" }, { value: "1", label: "1 fps" }, { value: "2", label: "2 fps" }]} />} />
            <SettingsRow id="set-skydive-live-proto" title="Live video protocol" desc="Auto-detects Gemini Live or OpenAI Realtime, or override for any compatible WebSocket."
              ctl={<select id="skydive-live-proto" class="r-sel" value={sk.live_protocol || ""}
                onChange={(e) => void saveSkydiveSettings({ live_protocol: e.currentTarget.value })}>
                <option value="">Auto</option>
                <option value="gemini_live">Gemini Live (BidiGenerateContent)</option>
                <option value="openai_realtime">OpenAI Realtime (compatible WS)</option>
              </select>} />
            <SettingsRow id="set-skydive-live-url" title="Custom Live socket URL" desc="Optional wss:// (or loopback ws://) endpoint for any model exposing a Live video socket."
              ctl={<div style={{ display: "flex", gap: "6px", alignItems: "center" }}>
                <input id="skydive-live-url" type="text" class="r-sel" placeholder="wss://... (optional)"
                  value={liveUrlDraft ?? sk.live_ws_url}
                  onInput={(e) => setLiveUrlDraft(e.currentTarget.value)} />
                <button type="button" class="pill sm" onClick={async () => {
                  const r = await saveSkydiveSettings({ live_ws_url: (liveUrlDraft ?? sk.live_ws_url).trim(), live_model: (liveModelDraft ?? sk.live_model).trim(), ...(liveKeyDraft.trim() ? { live_api_key: liveKeyDraft.trim() } : {}) });
                  setLiveErr(r.ok ? "" : r.error || "Invalid Live settings.");
                  if (r.ok) { setLiveUrlDraft(null); setLiveModelDraft(null); setLiveKeyDraft(""); }
                }}>Save</button>
              </div>}>
              <div style={{ display: "flex", gap: "6px", marginTop: "6px", flexWrap: "wrap" }}>
                <input id="skydive-live-model" type="text" class="r-sel" placeholder="Live model (e.g. gpt-realtime or gemini-2.5-flash-native-audio-preview)"
                  style={{ flex: "1 1 200px" }}
                  value={liveModelDraft ?? sk.live_model}
                  onInput={(e) => setLiveModelDraft(e.currentTarget.value)} />
                <input id="skydive-live-key" type="password" class="r-sel" placeholder={sk.has_live_key ? "Live API key (saved)" : "Live API key (optional)"}
                  style={{ flex: "1 1 160px" }}
                  value={liveKeyDraft}
                  onInput={(e) => setLiveKeyDraft(e.currentTarget.value)} />
              </div>
              {liveErr && <p class="sr-status" style={{ color: "var(--bad)" }}>{liveErr}</p>}
            </SettingsRow>
            <SettingsRow id="set-skydive-notes" title="Per-app notes" desc="Short standing hints given to the AI when acting in that app.">
              <div class="sk-notes-list">
                {appNoteEntries.map(([app, txt]) => (
                  <div class="sk-note-row" key={app}>
                    <b>{app}</b>
                    <span>{txt}</span>
                    <button type="button" class="linkish" onClick={() => void saveSkydiveSettings({ note_app: app, note_delete: true })}>Remove</button>
                  </div>
                ))}
                <div class="sk-note-add">
                  <input type="text" placeholder="App (e.g. FL Studio)" value={noteApp} onInput={(e) => setNoteApp(e.currentTarget.value)} />
                  <input type="text" placeholder="Instruction (e.g. Export 24-bit WAV at 48 kHz)" value={noteText}
                    onInput={(e) => setNoteText(e.currentTarget.value)}
                    onKeyDown={(e) => { if (e.key === "Enter") void addAppNote(); }} />
                  <button type="button" class="pill sm" onClick={() => void addAppNote()}>Add</button>
                </div>
              </div>
            </SettingsRow>
          </div>
        </Fold>
      </Group>
      <Group id={webMode ? "set-web" : "set-alerts"} title={webMode ? "Server" : "App"}>
        {!webMode ? <>
          <SettingsRow id="set-alert" title="Chat notifications" labelFor="alerts-on"
            ctl={<><Press id="alert-try" title="Send an example alert" onPress={() => api("/api/alert-test", {})}>Test</Press>
              <Switch id="alerts-on" on={st.alerts !== false} onChange={toggle("/api/alerts")} /></>} />
          <SettingsRow id="set-background" labelFor="background-on" title="Keep running when closed"
            ctl={<Switch id="background-on" on={!!st.background_mode} onChange={toggle("/api/background-mode")} />} />
        </> : (
          <SettingsRow id="set-web-signout" title="Browser session" desc="Signing out locks this browser until you enter the access token again."
            ctl={<button type="button" class="pill" id="b-web-signout" onClick={async () => { try { await api("/api/web-signout", {}); } catch {} location.replace("/"); }}>Sign out</button>} />
        )}
        <Fold title="Files and notes" id="set-files">
          <div class="sg">
            <SettingsRow id="set-output" title="Output folder" desc={webMode && st.web_work_dir ? `Saved on this server at ${st.web_work_dir}.` : "Models, textures, icons and renders are saved in one folder."}
              ctl={webMode ? null : <button class="pill" id="b-out" onClick={() => api("/api/open", { what: "work" })}>Open folder</button>} />
            <SettingsRow id="set-notes" find="house rules memory corrections" title="Your notes" desc="Agents share notes from your corrections."
              more="House rules are the standing preferences every agent follows. Shared notes stay on this computer. Project notes travel with the project folder. Open the folder to edit or delete any note."
              ctl={webMode ? null : <><button class="pill" id="notes-open" onClick={() => api("/api/notes-open", { scope: "all" })}>Open notes folder</button><button class="pill" id="notes-open-game" hidden={!n.game} onClick={() => api("/api/notes-open", { scope: "game", path: store.get().curProj })}>Project notes</button></>}>
              <p class="sr-status" id="notes-state">{n.line}</p>
            </SettingsRow>
          </div>
        </Fold>
      </Group>
    </>
  );
}
