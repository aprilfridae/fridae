/* Settings, General: default AI, follow-up mode, desktop alerts, background tray, web session, files and notes. */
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
        <SettingsRow id="set-default-ai" title="New chats start on" desc="A chat's AI can be changed at any time from its message box."
          ctl={<SlideTabs id="ai-default" cls="compact" label="New chats start on" busy={pendingAi !== null} value={pendingAi ?? defaultAi()} onChange={(id) => void pickAi(id)} items={ais.map(([id, name]) => ({ id, label: name }))} />} />
        <SettingsRow id="set-followup" find="steer queue follow-up busy interrupt" title="When sending while a chat works"
          desc="Queue waits for the current turn to finish; Steer injects at the next step (or interrupts if the AI has no steering hook). Press Cmd/Ctrl+Enter for the opposite."
          ctl={<Segmented id="followup-seg" label="Follow-up behavior" pressed value={followUp} onPick={setFollowUp} options={[{ value: "queue", label: "Queue" }, { value: "steer", label: "Steer" }]} />} />
        <SettingsRow id="set-suggest" find="suggest next prompt predict autocomplete tab ghost" title="Suggest my next message"
          desc="After a turn, the empty message box shows what you might say next. Tab takes it, Esc hides it."
          more="The chat's own AI writes the suggestion once its turn is done, as one small extra request on your plan. Claude chats have it today; turning this off takes effect from a chat's next start."
          ctl={<Switch id="suggest-on" on={st.prompt_suggestions !== false} onChange={toggle("/api/prompt-suggestions")} />} />
      </Group>
      {!webMode ? (
        <Group id="set-alerts" title="Alerts">
          <SettingsRow id="set-alert" find="notifications notify finished needs you badge" title="Tell me when a chat finishes or needs me"
            desc="While Fridae is in the background, your computer shows an alert. Press it to go to that chat."
            more="Only for a chat's last turn: a run that carries on by itself doesn't alert after every step. The first time, your Mac asks whether Fridae may send alerts; if you said no, turn them on for Fridae in System Settings, Notifications. When a chat needs you, Fridae's icon also bounces in the Dock (the taskbar button flashes on Windows)."
            ctl={<><button class="pill" id="alert-try" title="Sends one alert now, even with Fridae in front" onClick={() => api("/api/alert-test", {})}>Show an example alert</button>
              <Switch id="alerts-on" on={st.alerts !== false} onChange={toggle("/api/alerts")} /></>} />
          <SettingsRow id="set-background" find="tray menu bar hide close background quit" title="Keep running in the tray when closed"
            desc="Closing the window hides Fridae to your tray or menu bar instead of quitting active chats or Studio connections."
            ctl={<Switch id="background-on" on={!!st.background_mode} onChange={toggle("/api/background-mode")} />} />
        </Group>
      ) : (
        <Group id="set-web" title="Local web UI">
          <SettingsRow id="set-web-signout" find="web session sign out lock token headless server" title="Browser session"
            desc="You are connected to Fridae's headless Linux web server using an HttpOnly session cookie. Sign out to lock this browser until the access token is entered again."
            ctl={<button type="button" class="pill" id="b-web-signout" onClick={async () => { try { await api("/api/web-signout", {}); } catch {} location.replace("/"); }}>Sign out</button>} />
        </Group>
      )}
      <Group id="set-files" title="Files and notes">
        <SettingsRow id="set-output" title="Output folder" desc={webMode && st.web_work_dir ? `Models, textures, icons and renders are saved on this server at ${st.web_work_dir}.` : "Models, textures, icons and renders are saved in one folder."}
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
