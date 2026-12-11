/* Settings, About: version, auto-updates, setup wizard, diagnostic report, and quick guide. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { store, useStore } from "../store";
import { host } from "../host";
import { closeSetup } from "../windows";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { More, Press } from "../ui/controls";
import { Arrow } from "../ui/icons";
import { copyText } from "../chat/compose";
import type { Row } from "./guide-data";

declare const __FRIDAE_UI_VERSION__: string | undefined;

const UI_VERSION = typeof __FRIDAE_UI_VERSION__ === "string" ? __FRIDAE_UI_VERSION__.trim() : "";

function cmpVer(a: string, b: string): number {
  const pa = a.split(".").map((n) => parseInt(n, 10) || 0);
  const pb = b.split(".").map((n) => parseInt(n, 10) || 0);
  const len = Math.max(pa.length, pb.length);
  for (let i = 0; i < len; i++) {
    const d = (pa[i] || 0) - (pb[i] || 0);
    if (d !== 0) return d;
  }
  return 0;
}

export function appVersion(status: any): string {
  const hostVer = typeof status?.version === "string" ? status.version.trim() : "";
  if (!UI_VERSION) return hostVer;
  if (!hostVer) return UI_VERSION;
  return cmpVer(UI_VERSION, hostVer) > 0 ? UI_VERSION : hostVer;
}

function Diagnostic() {
  const [said, setSaid] = useState(""), [text, setText] = useState(""), [shown, setShown] = useState(false);
  const copy = async () => {
    let r: any = null, ok = false;
    try { r = await api("/api/diagnostic", {}); if (r?.text) ok = await copyText(r.text); } catch {}
    setText(r?.text || "");
    setSaid(!r?.text ? "Could not make the report. Try again." : ok ? "Copied. Paste it into your bug report or message." : "Could not copy it. Select the report below and copy it yourself.");
    if (r?.text && !ok) setShown(true);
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
  const status = useStore((s) => s.status), u = status.update || {}, sync = status.ui_sync || {}, known = "version" in status || "ai" in status;
  const ver = appVersion(status);
  const ch = u.channel === "dev" ? "dev" : "stable";
  const texts: Record<string, string> = {
    idle: `Version ${ver}`, checking: "Checking for updates...", current: `Version ${ver} is the newest.`,
    available: `Version ${u.latest} is available.${u.can_install ? " Press Check now to download it." : " Download it from the releases page" + (u.page ? ": press Open releases page." : ".")}`,
    unavailable: `Version ${u.latest} is out, but this update isn't available for your system yet. The app keeps checking.`,
    downloading: `Downloading version ${u.latest} (${Math.round((u.progress || 0) * 100)}%)`,
    ready: `Version ${u.latest} is downloaded. It installs the next time the app starts, or now if you press Restart to update.`,
    error: "Could not check for updates: " + (u.error || "no connection"),
  };
  const syncDesc = sync.enabled === false
    ? "Off. Uses only the UI bundled inside this app."
    : sync.status === "syncing" ? "Syncing UI from paired server…"
    : sync.status === "error" ? `Could not sync UI: ${sync.error || "server unreachable"}`
    : sync.active && sync.hash ? `Live-synced UI ${ver ? `v${ver} ` : ""}(${String(sync.hash).slice(0, 8)})${sync.source ? ` from ${sync.source}` : ""}. Style & UI changes apply automatically without reopening.`
    : sync.source ? `UI matches ${sync.source}. Updates live automatically.`
    : "Automatically pulls and live-reloads newer UI builds over LAN from your paired server.";
  return (
    <>
      <Group id="set-about" title="Updates">
        <SettingsRow id="set-version" find="update upgrade release" title={<>Fridae <span class="ab-ver" id="ab-ver">{ver}</span></>} desc={known ? texts[u.status] || texts.idle : ""} descId="upd-state"
          ctl={<>
            {u.status === "ready" && <button class="pill main" id="upd-install" onClick={() => api("/api/update", { action: "install" })}>Restart to update</button>}
            {u.status === "available" && !u.can_install && u.page && <button class="pill" id="upd-page" onClick={() => api("/api/update", { action: "page" })}>Open releases page</button>}
            <button class="pill" id="upd-check" onClick={async () => { await api("/api/update", { action: "check" }); setTimeout(() => host.refresh(), 600); }}>Check now</button>
          </>} />
        <SettingsRow id="set-auto-update" title="Update automatically" desc="New versions are downloaded when they come out. One installs the next time the app starts."
          ctl={<Switch id="upd-auto" label="Update automatically" on={u.auto !== false} onChange={async (on) => { await api("/api/update", { action: "auto", value: on }); await host.refresh(); }} />} />
        <SettingsRow id="set-update-channel" find="channel dev stable nightly sync" title="Update channel"
          desc={ch === "dev" ? "Dev: pulls LAN and rolling dev builds across Windows, macOS, and Linux, auto-restarting when idle." : "Stable: only installs tagged releases."}
          ctl={<div class="seg" role="radiogroup" aria-label="Update channel">
            {(["stable", "dev"] as const).map((v) => (
              <button key={v} type="button" role="radio" class={ch === v ? "on" : ""} aria-checked={ch === v ? "true" : "false"}
                onClick={async () => { if (ch === v) return; await api("/api/update", { action: "channel", value: v }); setTimeout(() => host.refresh(), 500); }}>
                {v === "stable" ? "Stable" : "Dev"}
              </button>
            ))}
          </div>} />
        <SettingsRow id="set-ui-sync" find="ui sync lan server hot update refresh" title="Instant LAN UI sync" desc={syncDesc}
          ctl={<>
            {sync.enabled !== false && <button type="button" class="pill" id="ui-sync-now" onClick={async () => { await api("/api/ui-sync", { action: "sync" }); setTimeout(() => host.refresh(), 600); }}>Sync UI now</button>}
            <Switch id="ui-sync-on" label="Instant LAN UI sync" on={sync.enabled !== false} onChange={async (on) => { await api("/api/ui-sync", { action: "toggle", value: on }); setTimeout(() => host.refresh(), 400); }} />
          </>} />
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

function GuideRow({ row: [name, what, example, more] }: { row: Row }) {
  const Tag = (example ? "button" : "div") as any;
  return <div class="g-item"><Tag class="g-row" onClick={example ? () => host.example(example) : undefined}><b>{name}</b>{example ? Arrow : null}<small>{what}</small></Tag>{more && <More>{more}</More>}</div>;
}
export function Guide() {
  const [data, setData] = useState<{ GUIDE: [string, Row[]][]; CONTROLS: Row[] } | null>(null);
  useEffect(() => { import("./guide-data").then(setData); }, []);
  if (!data) return null;
  return (
    <>
      <Group id="set-guide" title="What it can do" bare>
        <div class="sg"><div class="sg-list" id="gd-list"><div>{data.GUIDE.map(([title, rows]) => [<div class="g-group">{title}</div>, ...rows.map((r) => <GuideRow row={r} />)])}</div></div></div>
      </Group>
      <Group id="set-guide-app" title="How the app works">
        <div class="sg-list" id="gd-controls">{data.CONTROLS.map((r) => <GuideRow row={r} />)}</div>
      </Group>
    </>
  );
}
