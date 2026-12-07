/* Settings, Tools: what Fridae works with besides the AIs. GitHub (Fridae keeps the sign-in to itself), Roblox Studio
   with its plugin and Blender (for Roblox projects), the promo engine, and the full check. They were on Connections,
   which is now about the AIs and their accounts alone. */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell, store, useStore } from "../store";
import { shown } from "./state";
import { host } from "../host";
import { ghAct } from "../project/github";
import { engineInstall } from "../promos/engine";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { DotRow } from "../ui/Row";
import { Switch } from "../ui/Switch";

/* GitHub's row, laid out like the AIs' rows. Fridae keeps the sign-in to itself: agents never get it, and nothing is
   sent to GitHub unless you press a button in a project. Connecting is a one-time code entered on GitHub. */
function GitHub() {
  const gh = useStore((s) => s.gh), note = useStore((s) => s.ghNote), busy = useStore((s) => s.ghBusy), [copied, setCopied] = useState("");
  if (!gh) return <div class="sg-list" id="gh-row"><DotRow dot="" name="GitHub"><small>Checking…</small></DotRow></div>;
  const p = gh.pending, act = (label: string, f: () => void, off?: boolean) => <button class="pill sm" disabled={busy || off} onClick={f}>{label}</button>;
  const copy = async () => {
    let ok = false; try { ok = !!(await api("/api/copy", { text: p.user_code })).ok; } catch (e) {}
    setCopied(ok ? "Copied" : "Could not copy"); setTimeout(() => setCopied(""), 1500);
  };
  return (
    <div class="sg-list" id="gh-row">
      <DotRow dot={gh.connected ? "ok" : p ? "live" : ""} name="GitHub">
        {gh.connected ? <small>{gh.avatar_url && /^https:\/\//.test(gh.avatar_url) && <img class="gh-avatar" alt="" src={gh.avatar_url} />}{"Connected as " + (gh.login || "your GitHub account") + ". Fridae only uses it when you press Put on GitHub or Push now in a project."}</small>
          : <small>{p ? "Enter this code on GitHub's page, then press Authorize. Fridae carries on by itself once you have."
            : gh.configured === false ? "GitHub sign-in isn't set up in this copy of Fridae yet."
            : "Not connected. Connect to put your projects on GitHub and send your work there when you press a button. Fridae asks GitHub to let it make and update your repositories (private ones too) and to see your username."}</small>}
        <div class="gh-code" hidden={gh.connected || !p}>{!gh.connected && p ? p.user_code : ""}</div>
        {/* what an AI could do with it, said plainly: in Full auto an AI runs commands as you */}
        <small class="gh-note">{gh.configured !== false ? "In Full auto, an AI runs commands as you and could read this sign-in." : ""}</small>
        <div class="notice">{note || gh.error ? note || gh.error : gh.forgot ? <><span>Fridae forgot your sign-in. To fully remove access, revoke Fridae Studios on GitHub.</span>{act("Open GitHub settings", () => api("/api/github/open", { what: "settings" }))}</> : null}</div>
        <div class="act">
          {gh.connected ? act("Disconnect", () => ghAct("disconnect"))
            : p ? <>{act(copied || "Copy", copy)}{act("Open GitHub", () => api("/api/github/open", { what: "device" }))}{act("Cancel", () => ghAct("cancel"))}</>
            : gh.configured === false ? act("Connect", () => {}, true)
            : act("Connect", () => ghAct("connect"))}
        </div>
      </DotRow>
    </div>
  );
}
/* The Studio plugin, as one line. `note`: what the last press of Install or Remove said, shown until the app's status
   is asked again. */
const plugNote = cell<{ text: string; at: number }>({ text: "", at: -1 });
function pluginLine(pl: any, note: string) {
  if (note) return note;
  if (!pl.listening) return "Another copy of Fridae is already linked to Studio, so this window is not.";
  if (pl.connected) return "Connected" + (pl.place && pl.place.name ? " to " + pl.place.name : "") + "." + (pl.running_version && pl.running_version !== pl.wanted_version ? " Studio runs an older copy: press Update plugin, then restart Studio." : "");
  if (pl.installed) return "Installed" + (pl.current ? "" : " (an older copy: press Update plugin)") + ", not connected. " + (pl.studio_running ? "Restart Studio so it loads the plugin, and allow it to talk to this app." : "It connects when Studio is open.");
  return "Not installed. It tells the agent what you have selected, and lets you undo a turn.";
}
const Need = ({ ok, name, what }: { ok: boolean; name: string; what: string }) => <DotRow dot={ok ? "ok" : ""} name={name}><small>{what}</small></DotRow>;
function Studio() {
  const status = useStore((s) => s.status), polls = useStore((s) => s.polls), note = plugNote.use(), pl = status.plugin || {};
  const known = status.studio !== undefined, said = (text: string) => plugNote.set({ text, at: store.get().polls });
  /* Linux: Roblox makes no Studio for it, so say that once instead of offering what cannot work */
  if (pl.studio_here === false) return (
    <Group id="set-studio" find="plugin roblox blender" title="Roblox">
      <div class="sg-list" id="needs"><Need ok={false} name="Roblox Studio" what={pl.studio_note || "Roblox Studio isn't available on this system."} /></div>
      <Blender />
    </Group>
  );
  return (
    <Group id="set-studio" find="plugin roblox blender" title="Roblox">
      <div class="sg-list" id="needs">
        {known && <Need ok={!!status.studio} name="Roblox Studio" what={status.studio ? "Its MCP server is on, so agents in Roblox projects can work in your place." : "For Roblox projects. In Studio, open Assistant settings and turn on the MCP server."} />}
        {known && <Need ok={!!pl.connected} name="Studio plugin" what={pluginLine(pl, note.at === polls ? note.text : "")} />}
      </div>
      <SettingsRow id="set-plugin" title="Install or remove the plugin" desc="Tells the agent what you have selected in Studio, shows it new errors, and lets you undo a whole turn."
        ctl={<>
          <button class="pill" id="plug-install" title={"ai" in status ? "The plugin tells the agent what you have selected in Studio, shows it new errors, and lets you undo a whole turn. It talks only to this app on this computer." : undefined}
            onClick={async () => { const r = await api("/api/plugin", { action: "install" }); await host.refresh(); if (!r.ok) said(r.error || "Could not install the plugin."); }}>{pl.installed ? (pl.current ? "Reinstall plugin" : "Update plugin") : "Install plugin"}</button>
          <button class="pill" id="plug-remove" hidden={!pl.installed} onClick={async () => { await api("/api/plugin", { action: "remove" }); await host.refresh(); said("Removed. Studio stops using it the next time it starts."); }}>Remove plugin</button>
        </>} />
      <Blender />
    </Group>
  );
}
/* Blender's row, in the Roblox section (Roblox projects use it) */
function Blender() {
  const status = useStore((s) => s.status);
  return (
    <div class="sg-list" id="needs-blender">
      {status.studio !== undefined && <Need ok={!!status.blender} name="Blender" what={status.blender ? "Found. Roblox projects use it for 3D models, icons and animations." : "For Roblox projects. Not found: install Blender, then open Settings again."} />}
    </div>
  );
}
/* The promo engine: the same row the Promos tab shows, shorter, at its top. The old page works out what it says. */
function Engine() {
  const e = useStore((s) => s.engine) || { text: "Checking...", button: "", error: "", bar: -1, ready: false, running: false, title: undefined as string | undefined };
  const bar = useRef(-1); if (e.bar >= 0) bar.current = e.bar;
  return (
    <Group id="set-engine" find="promo video" title="Promo videos">
      <SettingsRow cls={"eng-row" + (e.ready ? " ready" : "")} title="Promo engine" desc={e.text} descCls="eng-state" descTitle={e.title} ctlCls="act"
        ctl={<button class="pill eng-install" hidden={!e.button} disabled={e.running} onClick={() => engineInstall()}>{e.button || "Install"}</button>}>
        <div class="eng-bar" hidden={e.bar < 0}><i style={bar.current >= 0 ? "width: " + bar.current + "%" : undefined}></i></div><pre class="eng-error">{e.error}</pre>
      </SettingsRow>
    </Group>
  );
}
function AgyFast() {
  const _s = useStore((s) => s.settings);
  const open = !!_s && shown("tools");
  const polls = useStore((s) => s.polls);
  const [st, setSt] = useState<any>(null);
  const [note, setNote] = useState("");
  const [busy, setBusy] = useState(false);
  const busyRef = useRef(false);
  const reqRef = useRef(0);

  const load = async () => {
    const req = ++reqRef.current;
    try {
      const r = await api("/api/agy-fast");
      if (req !== reqRef.current || busyRef.current) return;
      if (r && r.ok) setSt(r);
      else setSt({ ok: false, error: true });
    } catch {
      if (req === reqRef.current && !busyRef.current) setSt({ ok: false, error: true });
    }
  };
  useEffect(() => {
    if (open && !busyRef.current) void load();
  }, [open, polls]);

  const act = async (action: string, extra?: Record<string, unknown>) => {
    if (busyRef.current) return;
    busyRef.current = true;
    reqRef.current++;
    setBusy(true);
    setNote("");
    try {
      const r = await api("/api/agy-fast", { action, ...(extra || {}) });
      if (r && "enabled" in r) setSt(r);
      else if (r && r.status) setSt(r.status);
      if (action === "check") {
        setNote(r && r.ok ? `Connected in ${r.latency_ms} ms (${(r.tools || []).length} tools ready).` : (r && r.error) || "Check failed.");
      } else if (r && r.note) {
        setNote(r.note);
      } else if (r && r.ok === false && r.error) {
        setNote(r.error);
      }
    } catch {
      setNote("Could not reach the app.");
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  const ready = !!(st && st.available && st.node_ok);
  const dot = ready && st.enabled ? "ok" : ready ? "live" : "";
  const summary = !st ? "Checking..."
    : st.error ? "Could not read agy-fast status."
    : !st.available ? "Bundled agy-fast runtime was not found."
    : !st.node_ok ? `Requires Node.js >= 20${st.node_version ? ` (found ${st.node_version})` : ""}.`
    : `v${st.version || "0.3.4"} · Node ${st.node_version}${st.has_rg ? " · ripgrep found" : " · pure Node search"}${st.cli_installed ? " · Antigravity CLI plugin installed" : ""}`;

  return (
    <Group id="set-agy-fast" find="agy-fast accelerator mcp batch search speed tokens" title="Accelerator (agy-fast)">
      <div class="sg-list"><DotRow dot={dot} name="agy-fast MCP"><small>{summary}</small></DotRow></div>
      <SettingsRow
        id="set-agy-fast-on"
        labelFor="agy-fast-toggle"
        title="Use agy-fast in Fridae chats"
        desc="Batches multi-query code search, symbol outlines, and slices via Fridae's secret/workspace guard (Full auto also unlocks multi-file edits and concurrent checks)."
        ctl={<Switch id="agy-fast-toggle" on={!!(st && st.enabled)} onChange={(on) => act("toggle", { enabled: on })} />}
      />
      <SettingsRow
        id="set-agy-fast-cli"
        title="Health check & Antigravity CLI"
        desc="Verify the local MCP handshake or install the official agy-fast plugin into Antigravity CLI (~/.gemini/config/plugins/agy-fast)."
        ctl={
          <>
            <button type="button" class="pill" disabled={busy || !ready} onClick={() => void act("check")}>Test connection</button>
            <button type="button" class="pill" disabled={busy || !(st && st.available)} onClick={() => void act(st && st.cli_installed ? "remove_cli" : "install_cli")}>
              {st && st.cli_installed ? "Remove CLI plugin" : "Install CLI plugin"}
            </button>
          </>
        }
        after={<p class="sr-status" role="status" aria-live="polite">{note}</p>}
      />
    </Group>
  );
}

function Check() {
  const out = useStore((s) => s.setupOut);
  return (
    <Group id="set-check" title="Check everything">
      <SettingsRow id="set-full-check" title="Run a full check" desc="Finds every program the tools use and says how to fix what is missing."
        ctl={<button class="pill" id="b-check" onClick={() => { store.set({ setupOut: "Checking..." }); api("/api/setup", {}); }}>Run full check</button>} after={<pre id="setup-out">{out}</pre>} />
      <SettingsRow id="set-other-apps" title="Connect other apps" desc="Adds these tools to Claude Code, Antigravity or Cursor, to use them outside this window."
        ctl={<button class="pill" id="b-agents" title="Adds these tools to Claude Code, Antigravity or Cursor, to use them outside this window." onClick={async () => { const r = await api("/api/connect", {}); store.set({ setupOut: r.text }); }}>Connect other apps</button>} />
    </Group>
  );
}

export function Tools() {
  return (
    <>
      <Group id="set-github" find="github repository push" title="GitHub"><GitHub /></Group>
      <Studio />
      <Engine />
      <AgyFast />
      <Check />
    </>
  );
}
