/* Settings, General: the AI new chats start on, desktop alerts, the output folder, and your notes. */
import { useState } from "preact/hooks";
import { api } from "../api";
import { cell, store, useStore } from "../store";
import { host } from "../host";
import { defaultAi } from "../ai";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { SlideTabs } from "../ui/SlideTabs";
import { Segmented } from "../ui/Segmented";
import { Switch } from "../ui/Switch";
import { setFollowUp } from "../chat/compose";
import { whenOpened } from "./state";

/* Your notes: counts for everything and for the project in front */
const notes = cell<{ line: string; game: boolean }>({ line: "", game: false });
const count = (c: any, what: string) => what + ": " + c.notes + (c.notes === 1 ? " note" : " notes") + ", " + c.rules + (c.rules === 1 ? " house rule" : " house rules");
async function loadNotes() {
  let r; try { r = await api("/api/notes?path=" + encodeURIComponent(store.get().curProj)); } catch (e) { return; }
  /* (an answer without the counts, such as an error, leaves the line as it was) */
  if (!r || !r.all) return;
  const lines = [count(r.all, "For everything")];
  if (r.game) lines.push(count(r.game, "For this project"));
  notes.set({ line: lines.join(". ") + ".", game: !!r.game });
}
whenOpened(loadNotes);

export function General() {
  const ais = useStore((s) => s.ais), n = notes.use();
  const st = useStore((s) => s.status) || {};
  const webMode = !!st.web_mode;
  const followUp = useStore((s) => s.followUp);
  const start = defaultAi();
  const [pendingAi, setPendingAi] = useState<string | null>(null);
  const activeAi = pendingAi ?? start;
  const pickAi = async (id: string) => {
    setPendingAi(id);
    try {
      await api("/api/ai", { choice: id });
      await host.refresh();
    } finally {
      setPendingAi(null);
    }
  };
  const signOutWeb = async () => {
    try { await api("/api/web-signout", {}); } catch {}
    location.replace("/");
  };
  return (
    <>
      <Group id="set-chats-start" title="New chats">
        <SettingsRow id="set-default-ai" title="New chats start on" desc="A chat's AI can be changed at any time from its message box."
          ctl={
            <SlideTabs
              id="ai-default"
              cls="compact"
              label="New chats start on"
              busy={pendingAi !== null}
              value={activeAi}
              onChange={(id) => void pickAi(id)}
              items={ais.map(([id, name]) => ({ id, label: name }))}
            />
          } />
        <SettingsRow id="set-followup" find="steer queue follow-up busy interrupt" title="When sending while a chat works"
          desc="Queue waits for the current turn to finish; Steer injects at the next step (or interrupts if the AI has no steering hook). Press Cmd/Ctrl+Enter for the opposite."
          ctl={<Segmented id="followup-seg" label="Follow-up behavior" pressed value={followUp} onPick={setFollowUp}
            options={[{ value: "queue", label: "Queue" }, { value: "steer", label: "Steer" }]} />} />
      </Group>
      {!webMode && (
        <Group id="set-alerts" title="Alerts">
          <SettingsRow id="set-alert" find="notifications notify finished needs you badge" title="Tell me when a chat finishes or needs me"
            desc="While Fridae is in the background, your computer shows an alert. Press it to go to that chat."
            more="Only for a chat's last turn: a run that carries on by itself doesn't alert after every step. The first time, your Mac asks whether Fridae may send alerts; if you said no, turn them on for Fridae in System Settings, Notifications. When a chat needs you, Fridae's icon also bounces in the Dock (the taskbar button flashes on Windows)."
            ctl={<><button class="pill" id="alert-try" title="Sends one alert now, even with Fridae in front" onClick={() => api("/api/alert-test", {})}>Show an example alert</button>
              <Switch id="alerts-on" on={st.alerts !== false} onChange={async (on) => { await api("/api/alerts", { on }); await host.refresh(); }} /></>} />
          <SettingsRow id="set-background" find="tray menu bar hide close background quit" title="Keep running in the tray when closed"
            desc="Closing the window hides Fridae to your tray or menu bar instead of quitting active chats or Studio connections."
            ctl={<Switch id="background-on" on={!!st.background_mode} onChange={async (on) => { await api("/api/background-mode", { on }); await host.refresh(); }} />} />
        </Group>
      )}
      {webMode && (
        <Group id="set-web" title="Local web UI">
          <SettingsRow id="set-web-signout" find="web session sign out lock token headless server" title="Browser session"
            desc="You are connected to Fridae's headless Linux web server using an HttpOnly session cookie. Sign out to lock this browser until the access token is entered again."
            ctl={<button type="button" class="pill" id="b-web-signout" onClick={signOutWeb}>Sign out</button>} />
        </Group>
      )}
      <Group id="set-files" title="Files and notes">
        <SettingsRow id="set-output" title="Output folder" desc={webMode && st.web_work_dir ? "Models, textures, icons and renders are saved on this server at " + st.web_work_dir + "." : "Models, textures, icons and renders are saved in one folder."}
          ctl={webMode ? null : <button class="pill" id="b-out" onClick={() => api("/api/open", { what: "work" })}>Open the output folder</button>} />
        <SettingsRow id="set-notes" find="house rules memory corrections" title="Your notes" desc="When you correct an agent it saves a short note, and later agents read it first."
          more="House rules are the standing preferences every agent follows. Notes for everything stay on this computer; a project's notes live in its folder and travel with it. Open the folder to edit or delete any note."
          ctl={webMode ? null : <><button class="pill" id="notes-open" onClick={() => api("/api/notes-open", { scope: "all" })}>Open notes folder</button><button class="pill" id="notes-open-game" hidden={!n.game} onClick={() => api("/api/notes-open", { scope: "game", path: store.get().curProj })}>Open this project's notes</button></>}>
          <p class="sr-status" id="notes-state">{n.line}</p>
        </SettingsRow>
      </Group>
    </>
  );
}
