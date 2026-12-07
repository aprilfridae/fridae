/* Settings, About: the version, checking for a newer one, and whether updates install by themselves; and a diagnostic
   report to copy into a bug report. */
import { useState } from "preact/hooks";
import { api } from "../api";
import { store, useStore } from "../store";
import { host } from "../host";
import { closeSetup } from "../windows";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { Press } from "../ui/Press";
import { copyText } from "../chat/compose";

/* "Copy diagnostic report": the app writes it (POST /api/diagnostic: the version, the system, each AI's program and
   version, Studio's plugin and recent errors, with keys, emails, home folders and names taken out) and it goes on the
   clipboard. What was copied can be read below the row, growing out of it. */
function Diagnostic() {
  const [said, setSaid] = useState(""), [text, setText] = useState(""), [shown, setShown] = useState(false);
  const copy = async () => {
    let r: any = null, ok = false;
    try { r = await api("/api/diagnostic", {}); if (r && r.text) ok = await copyText(r.text); } catch (e) {}
    setText((r && r.text) || "");
    setSaid(!r || !r.text ? "Could not make the report. Try again." : ok ? "Copied. Paste it into your bug report or message." : "Could not copy it. Select the report below and copy it yourself.");
    if (r && r.text && !ok) setShown(true);
  };
  return (
    <SettingsRow id="set-diagnostic" find="diagnostic report bug problem support logs errors" title="Diagnostic report"
      desc={said || "For a bug report: the app's version, your system, each AI's version, the Studio plugin and recent errors. Keys, emails and folder names are taken out."}
      ctl={<>
        {text && <button class="pill" aria-expanded={shown ? "true" : "false"} aria-controls="diag-text" onClick={() => setShown(!shown)}>{shown ? "Hide the report" : "Show the report"}</button>}
        <Press cls="pill" id="diag-copy" onPress={copy}>Copy diagnostic report</Press>
      </>}
      after={<div class={"wg-grow" + (shown && text ? " open" : "")}><div class="wg-grow-in"><pre class="diag-text" id="diag-text" tabIndex={0}>{text}</pre></div></div>} />
  );
}

export function About() {
  const status = useStore((s) => s.status), u = status.update || {}, known = "version" in status || "ai" in status;
  const texts: Record<string, string> = {
    idle: "Version " + (status.version || ""), checking: "Checking for updates...", current: "Version " + (status.version || "") + " is the newest.",
    available: "Version " + u.latest + " is available." + (u.can_install ? " Press Check now to download it." : " Download it from the releases page" + (u.page ? ": press Open releases page." : ".")),
    /* a newer release with no file for this system (a Mac or Linux copy never takes the Windows one) */
    unavailable: "Version " + u.latest + " is out, but this update isn't available for your system yet. The app keeps checking.",
    downloading: "Downloading version " + u.latest + " (" + Math.round((u.progress || 0) * 100) + "%)",
    ready: "Version " + u.latest + " is downloaded. It installs the next time the app starts, or now if you press Restart to update.",
    error: "Could not check for updates: " + (u.error || "no connection"),
  };
  return (
    <>
    <Group id="set-about" title="Updates">
      <SettingsRow id="set-version" find="update upgrade release" title={<>Fridae <span class="ab-ver" id="ab-ver">{status.version || ""}</span></>} desc={known ? texts[u.status] || texts.idle : ""} descId="upd-state"
        ctl={<>
          {/* a copy that cannot install a new version itself (a Mac): the release's page, to download it there */}
          {u.status === "available" && !u.can_install && u.page && <button class="pill" id="upd-page" onClick={() => api("/api/update", { action: "page" })}>Open releases page</button>}
          <button class="pill" id="upd-check" onClick={async () => { await api("/api/update", { action: "check" }); setTimeout(() => host.refresh(), 600); }}>Check now</button>
        </>} />
      <SettingsRow id="set-auto-update" title="Update automatically" desc="New versions are downloaded when they come out. One installs the next time the app starts."
        ctl={<Switch id="upd-auto" label="Update automatically" on={u.auto !== false} onChange={async (on) => { await api("/api/update", { action: "auto", value: on }); await host.refresh(); }} />} />
    </Group>
    <Group id="set-help" title="Something wrong?">
      <SettingsRow id="set-setup-wizard" find="setup wizard welcome onboarding first run vps homelab" title="First-time setup wizard"
        desc="Preview or revisit the initial setup steps: AI sign-in, optional autonomous agent server, and tools."
        ctl={<button type="button" class="pill" id="b-show-wizard" onClick={() => { closeSetup(); store.set({ wizardPreview: true }); }}>Show setup wizard</button>} />
      <Diagnostic />
    </Group>
    </>
  );
}
