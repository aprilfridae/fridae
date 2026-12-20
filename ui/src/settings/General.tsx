/* Settings, General: default AI, follow-up mode, desktop alerts, background tray, web session, files and notes. */
import { useState } from "preact/hooks";
import { api } from "../api";
import { cell, store, useStore } from "../store";
import { host } from "../host";
import { defaultAi } from "../ai";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Fold } from "./Fold";
import { Segmented } from "../ui/Segmented";
import { Press } from "../ui/controls";
import { Switch } from "../ui/Switch";
import { setFollowUp } from "../chat/compose";
import { whenOpened } from "./state";

const notes = cell<{ line: string; game: boolean }>({ line: "", game: false });
const count = (c: any, what: string) => `${what}: ${c.notes} ${c.notes === 1 ? "note" : "notes"}, ${c.rules} ${c.rules === 1 ? "house rule" : "house rules"}`;
async function loadNotes() {
  let r; try { r = await api("/api/notes?path=" + encodeURIComponent(store.get().curProj)); } catch { return; }
  if (!r?.all) return;
  const lines = [count(r.all, "For everything"), ...(r.game ? [count(r.game, "For this project")] : [])];
  notes.set({ line: lines.join(". ") + ".", game: !!r.game });
}
whenOpened(loadNotes);

export function General() {
  const ais = useStore((s) => s.ais), n = notes.use(), st = useStore((s) => s.status) || {}, webMode = !!st.web_mode, followUp = useStore((s) => s.followUp);
  const [pendingAi, setPendingAi] = useState<string | null>(null);
  const pickAi = async (id: string) => { setPendingAi(id); try { await api("/api/ai", { choice: id }); await host.refresh(); } finally { setPendingAi(null); } };
  const toggle = (path: string) => async (on: boolean) => { await api(path, { on }); await host.refresh(); };
  return (
    <>
      <Group id="set-chats-start" title="New chats">
        <SettingsRow id="set-default-ai" title="Default AI"
          ctl={<Segmented id="ai-default" label="Default AI" disabled={pendingAi !== null}
            value={pendingAi ?? defaultAi()} onPick={pickAi}
            options={ais.map(([id, name]) => ({ value: id, label: name }))} />} />
        <SettingsRow id="set-followup" title="When a chat is busy"
          ctl={<Segmented id="followup-seg" label="Follow-up behavior" pressed value={followUp} onPick={setFollowUp}
            options={[{ value: "queue", label: "Queue", title: "Wait until the current turn finishes" }, { value: "steer", label: "Steer", title: "Change direction during the current turn" }]} />} />
        <SettingsRow id="set-suggest" labelFor="suggest-on" title={<span title="Suggestions may use a small extra request on your plan. Tab accepts and Escape dismisses.">Suggest the next message</span>}
          ctl={<Switch id="suggest-on" on={st.prompt_suggestions !== false} onChange={toggle("/api/prompt-suggestions")} />} />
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

export function ShortsPanel() {
  const st = useStore(s => s.status) || {};
  const [saving, setSaving] = useState(false), [error, setError] = useState("");
  return (
      <Group id="set-panels" title="Library">
        <SettingsRow title="Shorts panel" labelFor="shorts-panel" desc="Show Shorts in the dock for every chat. Projects can also turn it on individually."
          ctl={<Switch id="shorts-panel" on={!!st.shorts_panel} disabled={saving} onChange={async on => {
            setSaving(true); setError("");
            try {
              const r = await api("/api/shorts-panel", { on });
              if (!r.ok) setError(r.error || "Could not update Shorts.");
              else await host.refresh();
            } catch { setError("Could not update Shorts."); }
            finally { setSaving(false); }
          }} />}>{error && <p role="alert">{error}</p>}</SettingsRow>
      </Group>
  );
}
