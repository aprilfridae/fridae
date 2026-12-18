import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { DotRow } from "../ui/controls";
import { Grow } from "../ui/MorphPane";
import { connections } from "../promos/data";
import { connectionReady, type Connection } from "../promos/model";
import { loadVoice, tts } from "../promos/voice";

const behavior = {
  youtube: "YouTube publishes at the scheduled time using its native publishAt API.",
  instagram: "Fridae Server schedules Reels through the Instagram Graph API.",
  tiktok: "Schedule a Direct Post with Fridae Server or send a Mobile Inbox Draft immediately.",
};

function TokenForm({ c, busy, done }: { c: Connection; busy: boolean; done: () => void }) {
  const [handle, setHandle] = useState(c.handle || "");
  const [token, setToken] = useState("");
  const [igUserId, setIgUserId] = useState("");
  const save = async () => {
    const r = await connections.request({
      action: "update",
      platform: c.platform,
      handle: handle.trim() || undefined,
      access_token: token.trim() || undefined,
      ig_user_id: c.platform === "instagram" ? igUserId.trim() || undefined : undefined,
    });
    if (r?.ok) { setToken(""); done(); }
  };
  return (
    <div class="pub-creds">
      <input class="field" type="text" autocomplete="off" placeholder="Handle (e.g. @channel)" aria-label={c.name + " handle"}
        value={handle} onInput={(e) => setHandle((e.target as HTMLInputElement).value)} />
      <input class="field" type="password" autocomplete="off" placeholder="OAuth access token" aria-label={c.name + " access token"}
        value={token} onInput={(e) => setToken((e.target as HTMLInputElement).value)} />
      {c.platform === "instagram" && (
        <input class="field" type="text" autocomplete="off" placeholder="Instagram Business User ID" aria-label="Instagram Business User ID"
          value={igUserId} onInput={(e) => setIgUserId((e.target as HTMLInputElement).value)} />
      )}
      <button class="pill sm main" disabled={busy || (!token.trim() && !handle.trim())} onClick={() => void save()}>Save</button>
      <button class="pill sm" disabled={busy} onClick={done}>Cancel</button>
    </div>
  );
}

function ElevenLabsRow() {
  const voiceState = tts.use();
  const el = voiceState?.elevenlabs;
  const [open, setOpen] = useState(false);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");

  useEffect(() => { if (!tts.get()) void loadVoice(); }, []);

  const act = async (body: Record<string, unknown>) => {
    setBusy(true); setErr("");
    try {
      const r = await api("/api/tts/elevenlabs", body);
      if (r?.ok === false) { setErr(r.error || "Could not update ElevenLabs."); return false; }
      if (r?.tts?.settings) tts.set(r.tts);
      else await loadVoice();
      return true;
    } catch { setErr("Could not reach Fridae."); return false; }
    finally { setBusy(false); }
  };

  const connected = !!el?.connected;
  const parts = connected
    ? [
        el?.source === "env" ? "Connected via ELEVENLABS_API_KEY" : "Connected" + (el?.key_hint ? " (" + el.key_hint + ")" : ""),
        el?.voice_count ? `${el.voice_count} ${el.voice_count === 1 ? "voice" : "voices"}` : "",
        el?.tier ? el.tier.charAt(0).toUpperCase() + el.tier.slice(1) : "",
      ].filter(Boolean).join(" · ")
    : "Not connected";

  return (
    <Group title="Voice" id="set-elevenlabs">
      <div class="sg-list">
        <DotRow name="ElevenLabs" dot={connected ? "ok" : ""}>
          <small>{parts}</small>
          <small>Cloud voices for Shorts, voiceovers, chat replies, and AI agents. Exports ELEVENLABS_API_KEY into every agent automatically.</small>
          <div class="act">
            {connected && (
              <button class="pill sm" disabled={busy} onClick={() => void act({ action: "refresh" })}>Refresh voices</button>
            )}
            <button class="pill sm" disabled={busy} aria-label={connected ? "Update ElevenLabs API key" : "Connect ElevenLabs"}
              onClick={() => { setOpen(!open); setErr(""); }}>
              {open ? "Close" : connected ? "API key" : "Connect"}
            </button>
            {connected && el?.source !== "env" && (
              <button class="pill sm" disabled={busy} aria-label="Disconnect ElevenLabs"
                onClick={async () => { if (await act({ action: "disconnect" })) { setOpen(false); setKey(""); } }}>
                Disconnect
              </button>
            )}
          </div>
          {err && <small class="warn" role="alert">{err}</small>}
          <Grow open={open}>
            {open ? (
              <div class="pub-creds">
                <input class="field" type="password" autocomplete="off" placeholder="xi-api-key (sk_...)" aria-label="ElevenLabs API key"
                  value={key} onInput={(e) => setKey((e.target as HTMLInputElement).value)}
                  onKeyDown={(e) => { if (e.key === "Enter" && key.trim()) void act({ action: "connect", api_key: key.trim() }).then(ok => { if (ok) { setKey(""); setOpen(false); } }); }} />
                <button class="pill sm main" disabled={busy || !key.trim()}
                  onClick={async () => { if (await act({ action: "connect", api_key: key.trim() })) { setKey(""); setOpen(false); } }}>
                  {busy ? "Verifying…" : "Save"}
                </button>
                <button class="pill sm" disabled={busy} onClick={() => { setOpen(false); setErr(""); }}>Cancel</button>
              </div>
            ) : null}
          </Grow>
        </DotRow>
      </div>
      {connected && el?.models?.length ? (
        <SettingsRow title="Default model" labelFor="el-model-conn"
          ctl={
            <select id="el-model-conn" class="r-sel" disabled={busy} value={el.model_id}
              onChange={(e) => void act({ action: "model", model_id: (e.target as HTMLSelectElement).value })}>
              {el.models.map((m) => <option key={m.id} value={m.id}>{m.label}</option>)}
            </select>
          } />
      ) : null}
    </Group>
  );
}

export function PublishingConnections() {
  const { items, busy, error, loading } = connections.use();
  const [editing, setEditing] = useState<string>("");
  return <>
    <Group title="Publishing accounts" id="set-publishing">
      <div class="sg-list">
        {items.map(c => {
          const ready = connectionReady(c);
          const showForm = editing === c.platform || (c.connected && !ready);
          return (
            <DotRow key={c.platform} name={c.name} dot={ready ? "ok" : ""}>
              <small>{ready ? "Connected" + (c.handle ? " as " + c.handle : "") : c.connected ? "Add an access token to enable publishing" : "Not connected"}</small>
              <small>{behavior[c.platform]}</small>
              <div class="act">
                {c.connected && ready && (
                  <button class="pill sm" disabled={busy} onClick={() => setEditing(editing === c.platform ? "" : c.platform)}>
                    {editing === c.platform ? "Close" : "Credentials"}
                  </button>
                )}
                <button class="pill sm" disabled={busy} aria-label={(c.connected ? "Disconnect " : "Connect ") + c.name}
                  onClick={async () => {
                    const next = c.connected ? "disconnect" : "connect";
                    await connections.request({ action: next, platform: c.platform });
                    if (next === "disconnect" && editing === c.platform) setEditing("");
                  }}>
                  {c.connected ? "Disconnect" : "Connect"}
                </button>
              </div>
              <Grow open={showForm}>{showForm ? <TokenForm c={c} busy={busy} done={() => setEditing("")} /> : null}</Grow>
            </DotRow>
          );
        })}
      </div>
      {loading && !items.length && <SettingsRow title="Checking connections…" />}
      {error && <SettingsRow title={error} ctl={<button class="pill" onClick={() => connections.request()}>Retry</button>} />}
    </Group>
    <ElevenLabsRow />
    <Group title="Account access">
      <SettingsRow title="Shared across all chats and agents" desc="Connect once to authenticate every chat and agent automatically. Keys and access tokens stay on the server." />
    </Group>
  </>;
}
