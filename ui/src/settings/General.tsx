/* Settings, General: default AI, follow-up mode, desktop alerts, background tray, web session, files and notes. */
import { useState } from "preact/hooks";
import { api } from "../api";
import { useStore } from "../store";
import { host } from "../host";
import { defaultAi } from "../ai";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Fold } from "./Fold";
import { Segmented } from "../ui/Segmented";
import { Press } from "../ui/controls";
import { Switch } from "../ui/Switch";
import { setFollowUp } from "../chat/compose";

export function General() {
  const ais = useStore("ais"), project = useStore("curProj"), st = useStore("status") || {}, webMode = !!st.web_mode, followUp = useStore("followUp");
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
        </> : <>
          <SettingsRow id="set-console" title="Server page" desc="Status, updates, log, sign-ins and restarting this server."
            ctl={<a class="pill" id="b-console" href="/console">Open</a>} />
          <SettingsRow id="set-web-signout" title="Browser session" desc="Signing out locks this browser until you enter the access token again."
            ctl={<button type="button" class="pill" id="b-web-signout" onClick={async () => { try { await api("/api/web-signout", {}); } catch {} location.replace("/"); }}>Sign out</button>} />
        </>}
        <Fold title="Files and notes" id="set-files">
          <div class="sg">
            <SettingsRow id="set-output" title="Output folder" desc={webMode && st.web_work_dir ? `Saved on this server at ${st.web_work_dir}.` : "Models, textures, icons and renders are saved in one folder."}
              ctl={webMode ? null : <button class="pill" id="b-out" onClick={() => api("/api/open", { what: "work" })}>Open folder</button>} />
            {!webMode && <SettingsRow id="set-notes" find="house rules memory corrections" title="Original notes"
              desc="Open the folders where earlier versions saved notes and house rules."
              ctl={<><button class="pill" id="notes-open" onClick={() => api("/api/notes-open", { scope: "all" })}>Open notes folder</button>
                {project && <button class="pill" id="notes-open-game" onClick={() => api("/api/notes-open", { scope: "game", path: project })}>Project notes</button>}</>} />}
          </div>
        </Fold>
      </Group>
    </>
  );
}

export function ShortsPanel() {
  const st = useStore("status") || {};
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
