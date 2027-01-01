import { Earlier } from "./Earlier";
import { VoiceEngine } from "./VoiceEngine";
import { Fold } from "./Fold";
/* Settings, Tools: GitHub, Roblox Studio + plugin + Blender, promo engine, agy-fast, and full check. */
import { useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { cell, store, useStore } from "../store";
import { host } from "../host";
import { ghAct } from "../project/github";
import { engineInstall } from "../promos/engine";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { CopyBtn, DotRow } from "../ui/controls";
import { Switch } from "../ui/Switch";
import { BotSettings } from "./BotSettings";
import { openPage } from "../chat/appTools";

/* (on a server's page the browser opens it: the server has none) */
const openGithub = async (what: string) => { const r = await api("/api/github/open", { what }); if (r?.url) openPage(r.url); };

function GitHub() {
  const gh = useStore("gh"), note = useStore("ghNote"), busy = useStore("ghBusy");
  if (!gh) return <div class="sg-list" id="gh-row"><DotRow dot="" name="GitHub"><small>Checking…</small></DotRow></div>;
  const p = gh.pending, act = (label: string, f: () => void, off?: boolean) => <button class="pill sm" disabled={busy || off} onClick={f}>{label}</button>;
  return (
    <div class="sg-list" id="gh-row">
      <DotRow dot={gh.connected ? "ok" : p ? "live" : ""} name="GitHub">
        {gh.connected ? <small>{gh.avatar_url && /^https:\/\//.test(gh.avatar_url) && <img class="gh-avatar" alt="" src={gh.avatar_url} />}{"Connected as " + (gh.login || "your GitHub account") + ". fridae uses it for your chats' pull requests, and when you press Put on GitHub or Push in a project."}</small>
          : <small>{p ? "Enter this code on GitHub's page, then press Authorize. fridae carries on by itself once you have."
            : gh.configured === false ? "GitHub sign-in isn't set up in this copy of fridae yet."
            : "Not connected. Connect to put your projects on GitHub and to have your chats open their pull requests there. fridae asks GitHub to let it make and update your repositories (private ones too) and to see your username."}</small>}
        <div class="gh-code" hidden={gh.connected || !p}>{!gh.connected && p ? p.user_code : ""}</div>
        <small class="gh-note">{gh.configured !== false ? "An AI runs commands as you and could read this sign-in." : ""}</small>
        <div class={gh.error ? "notice coffee-inline" : "notice"}>{note || gh.error ? note || gh.error : gh.forgot ? <><span>fridae forgot your sign-in. To fully remove access, revoke Fridae Studios on GitHub.</span>{act("Open GitHub settings", () => void openGithub("settings"))}</> : null}</div>
        <div class="act">
          {gh.connected ? act("Disconnect", () => ghAct("disconnect"))
            : p ? <><CopyBtn text={p.user_code} disabled={busy} />{act("Open GitHub", () => void openGithub("device"))}{act("Cancel", () => ghAct("cancel"))}</>
            : act("Connect", () => ghAct("connect"), gh.configured === false)}
        </div>
      </DotRow>
    </div>
  );
}

const plugNote = cell<{ text: string; at: number }>({ text: "", at: -1 });
function pluginLine(pl: any, note: string) {
  if (note) return note;
  if (!pl.listening) return "Another copy of fridae is already linked to Studio, so this window is not.";
  if (pl.connected) return "Connected" + (pl.place?.name ? " to " + pl.place.name : "") + "." + (pl.running_version && pl.running_version !== pl.wanted_version ? " Studio runs an older copy: press Update plugin, then restart Studio." : "");
  if (pl.installed) return "Installed" + (pl.current ? "" : " (an older copy: press Update plugin)") + ", not connected. " + (pl.studio_running ? "Restart Studio so it loads the plugin, and allow it to talk to this app." : "It connects when Studio is open.");
  return "Share selections and errors with agents and undo a turn in Studio.";
}
const Need = ({ ok, name, what }: { ok: boolean; name: string; what: string }) => <DotRow dot={ok ? "ok" : ""} name={name}><small>{what}</small></DotRow>;

export function Studio() {
  const status = useStore("status"), polls = useStore("polls"), note = plugNote.use(), pl = status.plugin || {};
  const known = status.studio !== undefined, said = (text: string) => plugNote.set({ text, at: store.get().polls });
  const blender = <div class="sg-list" id="needs-blender">{known && <Need ok={!!status.blender} name="Blender" what={status.blender ? "Found. Roblox projects use it for 3D models, icons and animations." : "For Roblox projects. Not found: install Blender, then open Settings again."} />}</div>;
  if (pl.studio_here === false) return (
    <Group id="set-studio" find="plugin roblox blender" title="Studio and Blender">
      <div class="sg-list" id="needs"><Need ok={false} name="Roblox Studio" what={pl.studio_note || "Roblox Studio isn't available on this system."} /></div>
      {blender}
    </Group>
  );
  return (
    <Group id="set-studio" find="plugin roblox blender" title="Studio and Blender">
      <div class="sg-list" id="needs">
        {known && <Need ok={!!status.studio} name="Roblox Studio" what={status.studio ? "Its MCP server is on, so agents in Roblox projects can work in your place." : "For Roblox projects. In Studio, open Assistant settings and turn on the MCP server."} />}

      </div>
      <SettingsRow id="set-plugin" title="Studio bridge" desc={pluginLine(pl, note.at === polls ? note.text : "")}
        ctl={<>
          <button class="pill" id="plug-install" hidden={pl.installed && pl.current} title={"ai" in status ? "The plugin tells the agent what you have selected in Studio, shows it new errors, and lets you undo a whole turn. It talks only to this app on this computer." : undefined}
            onClick={async () => { const r = await api("/api/plugin", { action: "install" }); await host.refresh(); if (!r.ok) said(r.error || "Could not install the plugin."); }}>{pl.installed ? (pl.current ? "Reinstall bridge" : "Update bridge") : "Install bridge"}</button>
          <button class="pill" id="plug-remove" hidden={!pl.installed} onClick={async () => { await api("/api/plugin", { action: "remove" }); await host.refresh(); said("Removed. Studio stops using it the next time it starts."); }}>Remove bridge</button>
        </>} />
      {blender}
    </Group>
  );
}

export function Engine() {
  const e = useStore("engine") || { text: "Checking...", button: "", error: "", bar: -1, ready: false, running: false, title: undefined as string | undefined };
  const bar = useRef(-1); if (e.bar >= 0) bar.current = e.bar;
  return (
    <Group id="set-engine" find="shorts voice supertonic onnx caramel" title="Local engines">
      <SettingsRow cls={"eng-row" + (e.ready ? " ready" : "")} title="Shorts renderer" desc={e.text} descCls="eng-state" descTitle={e.title} ctlCls="act"
        ctl={<button class="pill eng-install" hidden={!e.button} disabled={e.running} onClick={() => engineInstall()}>{e.button || "Install"}</button>}>
        <div class="eng-bar" hidden={e.bar < 0}><i style={bar.current >= 0 ? `width: ${bar.current}%` : undefined}></i></div><pre class="eng-error">{e.error}</pre>
      </SettingsRow>
      <VoiceEngine />
    </Group>
  );
}

function AgyFast({ open }: { open: boolean }) {
  const polls = useStore("polls");
  const [st, setSt] = useState<any>(null), [note, setNote] = useState(""), [busy, setBusy] = useState(false);
  const busyRef = useRef(false), reqRef = useRef(0);

  useEffect(() => {
    if (!open || busyRef.current) return;
    const req = ++reqRef.current;
    const set = (v: any) => { if (req === reqRef.current && !busyRef.current) setSt(v); };
    api("/api/agy-fast").then((r) => set(r?.ok ? r : { ok: false, error: true }), () => set({ ok: false, error: true }));
  }, [open, polls]);

  const act = async (action: string, extra?: Record<string, unknown>) => {
    if (busyRef.current) return;
    busyRef.current = true; reqRef.current++; setBusy(true); setNote("");
    try {
      const r = await api("/api/agy-fast", { action, ...(extra || {}) });
      if (r && ("enabled" in r || r.status)) setSt("enabled" in r ? r : r.status);
      if (action === "check") setNote(r?.ok ? `Connected in ${r.latency_ms} ms (${(r.tools || []).length} tools ready).` : r?.error || "Check failed.");
      else if (r?.note || (r?.ok === false && r.error)) setNote(r.note || r.error);
    } catch { setNote("Could not reach the app."); }
    finally { busyRef.current = false; setBusy(false); }
  };

  const ready = !!(st?.available && st.node_ok);
  const summary = !st ? "Checking..." : st.error ? "Could not read agy-fast status."
    : !st.available ? "Bundled agy-fast runtime was not found."
    : !st.node_ok ? `Requires Node.js >= 20${st.node_version ? ` (found ${st.node_version})` : ""}.`
    : `v${st.version || "0.3.4"} · Node ${st.node_version}${st.has_rg ? " · ripgrep found" : " · pure Node search"}${st.cli_installed ? " · Antigravity CLI plugin installed" : ""}`;

  return (
    <Group id="set-agy-fast" find="agy-fast accelerator mcp batch search speed tokens" title="Accelerator (agy-fast)">
      <div class="sg-list"><DotRow dot={ready && st.enabled ? "ok" : ready ? "live" : ""} name="agy-fast MCP"><small>{summary}</small></DotRow></div>
      <SettingsRow id="set-agy-fast-on" labelFor="agy-fast-toggle" title="Use agy-fast in fridae chats"
        desc="Batches multi-query code search, symbol outlines, and slices via fridae's secret/workspace guard, and runs multi-file edits and concurrent checks."
        ctl={<Switch id="agy-fast-toggle" on={!!st?.enabled} onChange={(on) => act("toggle", { enabled: on })} />} />
      <SettingsRow id="set-agy-fast-cli" title="Health check & Antigravity CLI"
        desc="Verify the local MCP handshake or install the official agy-fast plugin into Antigravity CLI (~/.gemini/config/plugins/agy-fast)."
        ctl={<>
          <button type="button" class="pill" disabled={busy || !ready} onClick={() => void act("check")}>Test connection</button>
          <button type="button" class="pill" disabled={busy || !st?.available} onClick={() => void act(st?.cli_installed ? "remove_cli" : "install_cli")}>{st?.cli_installed ? "Remove CLI plugin" : "Install CLI plugin"}</button>
        </>}
        after={<p class="sr-status" role="status" aria-live="polite">{note}</p>} />
    </Group>
  );
}

function Check() {
  const out = useStore("setupOut");
  return (
    <Group id="set-check" title="Check everything">
      <SettingsRow id="set-full-check" title="Run a full check" desc="Finds every program the tools use and says how to fix what is missing."
        ctl={<button class="pill" id="b-check" onClick={() => { store.set({ setupOut: "Checking..." }); api("/api/setup", {}); }}>Run full check</button>} after={<pre id="setup-out">{out}</pre>} />
      <SettingsRow id="set-other-apps" title="Connect other apps" desc="Adds these tools to Claude Code, Antigravity or Cursor, to use them outside this window."
        ctl={<button class="pill" id="b-agents" title="Adds these tools to Claude Code, Antigravity or Cursor, to use them outside this window." onClick={async () => { const r = await api("/api/connect", {}); store.set({ setupOut: r.text }); }}>Connect other apps</button>} />
    </Group>
  );
}

/** `bots`: off where they have a page of their own (a server's). */
/** The same on a server's own page, where the Bots have a page of their own. */
export const ServerTools = () => <Tools bots={false} />;
export function Tools({ bots = true }: { bots?: boolean }) {
  const [checkFast, setCheckFast] = useState(false);
  return <Group title="Tools">
    <Fold title="GitHub"><div class="sg" id="set-github"><GitHub /></div></Fold>
    {bots && <Fold title="Bots"><div class="sg" id="set-bots"><BotSettings /></div></Fold>}
    <Fold title="Antigravity accelerator" onOpenChange={setCheckFast}><AgyFast open={checkFast} /></Fold>
    <Fold title="Check tools"><Check /></Fold>
    <Earlier />
  </Group>;
}
