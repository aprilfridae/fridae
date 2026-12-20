import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { DotRow } from "../ui/controls";
import { PlatformIcon } from "../promos/platforms";
import { Grow } from "../ui/MorphPane";
import { connections } from "../promos/data";
import { PLATFORMS, connectionId, connectionReady, type Connection } from "../promos/model";
import { loadVoice, tts } from "../promos/voice";

/* How each service takes a scheduled post, said once under its name. */
const SERVICE: Record<string, string> = { youtube: "YouTube", instagram: "Instagram Reels", tiktok: "TikTok" };
const about: Record<string, string> = {
  youtube: "Published by YouTube itself at the time you pick.",
  instagram: "Posted by your fridae server at the time you pick.",
  tiktok: "Posted by your fridae server at the time you pick, or sent to your TikTok inbox as a draft.",
};

/* The handle and access token of one account: a new one for a service, or one already listed. */
function TokenForm({ platform, id, handle: was = "", add, focus, busy, done }: { platform: string; id?: string; handle?: string; add?: boolean; focus?: boolean; busy: boolean; done: () => void }) {
  const [handle, setHandle] = useState(was);
  const [token, setToken] = useState("");
  const [igUserId, setIgUserId] = useState("");
  const first = useRef<HTMLInputElement>(null);
  useEffect(() => { if (focus) first.current?.focus({ preventScroll: true }); }, []);
  const name = SERVICE[platform] || platform;
  const can = add ? !!handle.trim() && !!token.trim() : !!token.trim() || (platform === "instagram" && !!igUserId.trim()) || (!!handle.trim() && handle.trim() !== was);
  const save = async () => {
    if (!can || busy) return;
    const r = await connections.request({
      action: add ? (id ? "connect" : "add") : "update",
      id, platform,
      handle: handle.trim() || undefined,
      access_token: token.trim() || undefined,
      ig_user_id: platform === "instagram" ? igUserId.trim() || undefined : undefined,
    });
    if (r?.ok) { setToken(""); done(); }
  };
  return (
    <form class="pub-creds" onSubmit={(e) => { e.preventDefault(); void save(); }} onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); done(); } }}>
      <input class="field" ref={first} type="text" autocomplete="off" placeholder="Handle (e.g. @channel)" aria-label={name + " handle"}
        value={handle} onInput={(e) => setHandle((e.target as HTMLInputElement).value)} />
      <input class="field" type="password" autocomplete="off" placeholder="OAuth access token" aria-label={name + " access token"}
        value={token} onInput={(e) => setToken((e.target as HTMLInputElement).value)} />
      {platform === "instagram" && (
        <input class="field" type="text" autocomplete="off" placeholder="Instagram Business User ID" aria-label="Instagram Business User ID"
          value={igUserId} onInput={(e) => setIgUserId((e.target as HTMLInputElement).value)} />
      )}
      <button type="submit" class="pill sm main" disabled={busy || !can}>{add ? "Add" : "Save"}</button>
      <button type="button" class="pill sm" disabled={busy} onClick={done}>Cancel</button>
    </form>
  );
}

/* The same pill stays anchored at the end of the row across account changes. */
function AccountAction({ linked, name, busy, open, toggle }: {
  linked: boolean; name: string; busy: boolean; open: boolean; toggle(): void;
}) {
  const label = linked ? (open ? "Keep" : "Remove") : "Add account";
  const ref = useRef<HTMLButtonElement>(null), width = useRef(0);
  useLayoutEffect(() => {
    const button = ref.current!;
    const from = width.current, to = width.current = button.offsetWidth;
    if (!from || from === to || matchMedia("(prefers-reduced-motion: reduce)").matches) return;
    const motion = { duration: 220, easing: "cubic-bezier(.2,.8,.2,1)" };
    const resize = button.animate([{ width: from + "px" }, { width: to + "px" }], motion);
    const reveal = button.firstElementChild!.animate([{ opacity: 0, transform: "translateY(3px)" }, { opacity: 1, transform: "none" }], motion);
    return () => { resize.cancel(); reveal.cancel(); };
  }, [label]);
  return <button type="button" ref={ref} class="pill sm pub-action" disabled={busy} aria-expanded={open}
    aria-label={linked ? label + " " + name : "Add " + name + " account"} onClick={toggle}>
    <span>{label}</span>
  </button>;
}

/* An older desktop returns a slot without an ID for every service, even when empty.
   Its connect/disconnect actions manage that one slot. New servers can also add
   separate accounts and undo a removal by ID. */
function Account({ platform, c, busy, open, setOpen, removed }: {
  platform: string; c?: Connection; busy: boolean; open: string; setOpen(value: string): void; removed(c: Connection): void;
}) {
  const id = c ? connectionId(c) : platform, name = SERVICE[platform] || c?.name || platform;
  const linked = !!c?.connected, who = c?.handle || c?.account_name || name;
  const mode = linked ? "remove:" + id : "add:" + id;
  const sure = linked && open === mode, editing = linked && open === "edit:" + id;
  const adding = open === "add:" + id, legacy = !!c && !c.id;
  const close = () => setOpen("");
  const existing = adding && linked ? undefined : c;
  const remove = async () => {
    if (!c || !sure || busy) return;
    const r = await connections.request({ action: legacy ? "disconnect" : "remove", id, platform });
    if (r?.ok) { if (legacy) close(); else removed(c); }
  };
  const state = c?.expired ? "Sign-in expired" : c && !connectionReady(c) ? "Needs an access token" : "";
  const info = linked ? (
    <button type="button" class="pub-handle" aria-label={(state ? "Reconnect " : "Credentials for ") + who}
      aria-expanded={editing} disabled={busy} onClick={() => setOpen(editing ? "" : "edit:" + id)}>
      <span>{who === name ? "Connected" : who}{state && <span class="warn"> · {state}</span>}</span>
      <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true"><path d="M2 3.5 5 6.5 8 3.5" /></svg>
    </button>
  ) : c?.handle ? c.handle + " · Not connected" : "Not connected";
  return (
    <div class="pub-acct" data-acct={id} onKeyDown={e => {
      if (e.key === "Escape" && (sure || adding || editing)) {
        e.stopPropagation();
        close();
        e.currentTarget.querySelector<HTMLButtonElement>(editing ? ".pub-handle" : ".pub-action")?.focus({ preventScroll: true });
      }
    }}>
      <SettingsRow title={<span class="pub-name" title={about[platform]}><PlatformIcon id={platform} />{name}</span>}
        desc={sure ? <span class="pub-ask">Remove {who}?</span> : info}
        ctl={<>
          <AccountAction linked={linked} name={linked ? who : name} busy={busy} open={open === mode}
            toggle={() => setOpen(open === mode ? "" : mode)} />
          {sure && <button type="button" class="pill sm danger" disabled={busy} onClick={() => void remove()}>Remove</button>}
        </>}
        after={<Grow open={adding || editing}>
            {(adding || editing) && <div key={open} class="pub-edit">
              <TokenForm platform={platform} id={existing ? id : undefined}
                handle={existing?.handle} add={adding} focus busy={busy} done={close} />
              {editing && !legacy && <button type="button" class="linkish" disabled={busy}
                aria-label={"Add another " + name + " account"} onClick={() => setOpen("add:" + id)}>Add another account</button>}
            </div>}
        </Grow>} />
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
        el?.source === "env" ? "Connected through the host" : "Connected" + (el?.key_hint ? " (" + el.key_hint + ")" : ""),
        el?.voice_count ? `${el.voice_count} ${el.voice_count === 1 ? "voice" : "voices"}` : "",
        el?.tier ? el.tier.charAt(0).toUpperCase() + el.tier.slice(1) : "",
      ].filter(Boolean).join(" · ")
    : "Not connected";

  return (
    <Group title="Voice" id="set-elevenlabs">
      <div class="sg-list">
        <DotRow name="ElevenLabs" dot={connected ? "ok" : ""}>
          <small>{parts}</small>
          <small>Cloud voices shared with chat replies and agents.</small>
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
  /* A single add, edit or confirmation panel may be open. */
  const [open, setOpen] = useState("");
  const [gone, setGone] = useState<Connection | null>(null);
  const timer = useRef(0);
  useEffect(() => () => clearTimeout(timer.current), []);
  const removed = (c: Connection) => { setOpen(""); setGone(c); clearTimeout(timer.current); timer.current = setTimeout(() => setGone(null), 8000) as unknown as number; };
  const undo = async () => { const c = gone; if (!c) return; clearTimeout(timer.current); const r = await connections.request({ action: "restore", id: connectionId(c), platform: c.platform }); if (r?.ok) setGone(null); };
  const known = [...PLATFORMS, ...items.map((c) => c.platform).filter((x) => !PLATFORMS.includes(x))].filter((x, i, all) => all.indexOf(x) === i);
  const waiting = loading && !items.length;
  return <>
    <Group title="Publishing accounts" id="set-publishing">
      {!waiting && known.map((platform) => {
        const mine = items.filter(c => c.platform === platform);
        return (
          <div key={platform} class="pub-plat">
            {(mine.length ? mine : [undefined]).map((c, i) =>
              <Account key={i === 0 ? platform : c!.id} platform={platform} c={c} busy={busy} open={open} setOpen={setOpen} removed={removed} />
            )}
            <Grow open={gone?.platform === platform}>
              <p class="pub-gone" role="status">Removed {gone?.handle || gone?.name}<button type="button" class="linkish" disabled={busy} onClick={() => void undo()}>Undo</button></p>
            </Grow>
          </div>
        );
      })}
      {waiting && <SettingsRow title="Checking connections…" />}
      {error && <SettingsRow title={error} ctl={<button class="pill" onClick={() => connections.request()}>Retry</button>} />}
    </Group>
    <ElevenLabsRow />
    <Group title="Account access">
      <SettingsRow title="Shared across all chats and agents" desc="Connect once to authenticate every chat and agent automatically. Keys and access tokens stay on the server." />
    </Group>
  </>;
}
