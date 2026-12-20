import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { DotRow, More } from "../ui/controls";
import { PlatformIcon } from "../promos/platforms";
import { Grow } from "../ui/MorphPane";
import { forMachine } from "../promos/data";
import { PLATFORMS, connectionId, connectionReady, type Connection } from "../promos/model";
import { Switch } from "../ui/Switch";
import { Fold } from "./Fold";
import { useShortsLogin, type Login } from "./shortsLogin";
import { useStore } from "../store";
import { at, nameOf } from "../remote/route";
import { loadVoice, tts, type Tts } from "../promos/voice";

/* How each service takes a scheduled post, said once under its name. */
const SERVICE: Record<string, string> = { youtube: "YouTube", instagram: "Instagram Reels", tiktok: "TikTok" };
const about: Record<string, string> = {
  youtube: "Published by YouTube itself at the time you pick.",
  instagram: "Posted by your fridae server at the time you pick.",
  tiktok: "Posted by your fridae server at the time you pick, or sent to your TikTok inbox as a draft.",
};

function LoginFeedback({login,platform}: {login:Login; platform:string}) {
  if (login.pending?.platform===platform) return <p class="pub-gone" role="status">
    <a class="linkish" href={login.pending.url} target="_blank" rel="noopener noreferrer">Continue with {login.providers[platform]}</a>
    <button class="linkish" onClick={()=>void login.cancel()}>Cancel</button>
  </p>;
  if (login.notice?.platform===platform) return <div class="pub-notice" role="status">
    {login.notice.text}
    {login.status && !login.status.providers[platform] && <More word="Server setup">
      <p>Set the public HTTPS address in the server’s private shorts-login.json file. Route only /shorts/callback and /.well-known/fridae-elevenlabs.json to Fridae.</p>
      {platform!=="elevenlabs" && <p>Register the callback with {login.providers[platform]}. Save the app ID and secret{platform==="instagram" ? " and the Unified Login configuration ID" : ""} in the same file, then reopen Settings.</p>}
    </More>}
  </div>;
  return null;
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
function Account({ platform, c, busy, open, setOpen, removed, login, connections }: {
  login:Login; connections:ReturnType<typeof forMachine>;
  platform: string; c?: Connection; busy: boolean; open: string; setOpen(value: string): void; removed(c: Connection): void;
}) {
  const id = c ? connectionId(c) : platform, name = SERVICE[platform] || c?.name || platform;
  const linked = !!c?.connected, who = c?.handle || c?.account_name || name;
  const mode = linked ? "remove:" + id : "add:" + id;
  const sure = linked && open === mode, editing = linked && open === "edit:" + id;
  const legacy = !!c && !c.id;
  const close = () => setOpen("");
  const remove = async () => {
    if (!c || !sure || busy) return;
    const r = await connections.request({ action: legacy ? "disconnect" : "remove", id, platform });
    if (r?.ok) { if (legacy) close(); else removed(c); }
  };
  const state = c?.expired ? "Sign-in expired" : c && !connectionReady(c) ? "Sign in again" : "";
  const info = linked ? (
    <button type="button" class="pub-handle" aria-label={(state ? "Reconnect " : "Account options for ") + who}
      aria-expanded={editing} disabled={busy} onClick={() => setOpen(editing ? "" : "edit:" + id)}>
      <span>{who === name ? "Connected" : who}{state && <span class="warn"> · {state}</span>}</span>
      <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.4" aria-hidden="true"><path d="M2 3.5 5 6.5 8 3.5" /></svg>
    </button>
  ) : c?.handle ? c.handle + " · Not connected" : "Not connected";
  return (
    <div class="pub-acct" data-acct={id} onKeyDown={e => {
      if (e.key === "Escape" && (sure || editing)) {
        e.stopPropagation();
        close();
        e.currentTarget.querySelector<HTMLButtonElement>(editing ? ".pub-handle" : ".pub-action")?.focus({ preventScroll: true });
      }
    }}>
      <SettingsRow title={<span class="pub-name" title={about[platform]}><PlatformIcon id={platform} />{name}</span>}
        desc={sure ? <span class="pub-ask">Remove {who}?</span> : info}
        ctl={<>
          <AccountAction linked={linked} name={linked ? who : name} busy={busy} open={open === mode}
            toggle={() => { if (linked) setOpen(sure ? "" : mode); else { close(); void login.start(platform); } }} />
          {sure && <button type="button" class="pill sm danger" disabled={busy} onClick={() => void remove()}>Remove</button>}
        </>}
        after={<Grow open={editing}>
          {editing && <div class="pub-edit pub-creds">
            <button type="button" class="pill sm" disabled={busy}
              onClick={()=>{close();void login.start(platform,id);}}>Sign in again</button>
            {!legacy && <button type="button" class="pill sm" disabled={busy}
              aria-label={"Add another " + name + " account"} onClick={()=>{close();void login.start(platform);}}>Add another account</button>}
          </div>}
        </Grow>} />
    </div>
  );
}

function ElevenLabsRow({login,machine}: {login:Login;machine:string}) {
  const local = tts.use();
  const [remote,setRemote] = useState<Tts|null>(null);
  const voiceState = machine ? remote : local;
  const creative = !!login.status?.creative;
  const [confirm,ask] = useState(false);
  const el = voiceState?.elevenlabs;
  const [open, setOpen] = useState(false);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState("");

  const load = async () => {
    if (machine) setRemote(await api(at(machine,"/api/tts")).catch(()=>null));
    else await loadVoice();
  };
  useEffect(() => { if (machine || !tts.get()) void load(); }, []);

  const act = async (body: Record<string, unknown>) => {
    setBusy(true); setErr("");
    try {
      const r = await api(at(machine,"/api/tts/elevenlabs"), body);
      if (r?.ok === false) { setErr(r.error || "Could not update ElevenLabs."); return false; }
      if (r?.tts?.settings) { if (machine) setRemote(r.tts); else tts.set(r.tts); }
      else await load();
      if (body.action==="disconnect" && !creative && login.status)
        await login.change({action:"audio",music:false,sound_effect:false});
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
    <Group title="ElevenLabs" id="set-elevenlabs">
      <SettingsRow title="ElevenCreative" desc={confirm ? "Sign out and turn off both audio options?" :
        creative ? "Signed in" : connected ? "Using the API key for audio" : "Sign in to generate audio for Shorts."}
        ctl={<>
          {confirm && <button class="pill sm danger" disabled={login.busy} onClick={()=>{ask(false);void login.change({action:"disconnect"});}}>Sign out</button>}
          <button class="pill sm" disabled={login.busy} onClick={()=>creative ? ask(!confirm) : void login.start("elevenlabs")}>
            {creative ? (confirm ? "Keep" : "Sign out") : "Sign in"}</button>
        </>}/>
      <LoginFeedback login={login} platform="elevenlabs" />
      {(["music","sound_effect"] as const).map(kind=>{
        const title = kind==="music" ? "Music" : "Sound effects";
        const id = "el-"+kind;
        const on = !!login.status?.audio[kind];
        return <SettingsRow key={kind} title={title} labelFor={id}
          desc={kind==="music" ? "Instrumental backing tracks" : "Timed sounds for individual moments"}
          ctl={<Switch id={id} label={title} disabled={busy || login.busy || !login.status || (!on && !creative && !connected)}
            on={on} onChange={next=>login.change({action:"audio",[kind]:next})}/>}/>;
      })}
      <p class="pub-notice">New audio uses ElevenLabs credits. Reusing saved audio is free.</p>
      <Fold title="Voices and API access" hint={connected ? "Connected" : undefined}>
      <div class="sg-list">
        <DotRow name="ElevenLabs API" dot={connected ? "ok" : ""}>
          <small>{parts}</small>
          <small>Narration and chat voices require an API key. It can also power music and sound effects.</small>
          <div class="act">
            {connected && (
              <button class="pill sm" disabled={busy} onClick={() => void act({ action: "refresh" })}>Refresh voices</button>
            )}
            <button class="pill sm" disabled={busy} aria-label={connected ? "Update ElevenLabs API key" : "Set ElevenLabs API key"}
              onClick={() => { setKey(""); setOpen(!open); setErr(""); }}>
              {open ? "Close" : connected ? "API key" : "Use API key"}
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
                <input class="field" type="password" autocomplete="off" placeholder="ElevenLabs API key" aria-label="ElevenLabs API key"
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
      </Fold>
    </Group>
  );
}

export function PublishingConnections() {
  const machines = useStore(s=>s.machines);
  const [machine, select] = useState("");
  const devices = machines.filter(m=>m.online && m.paired!==false);
  return <>
    {(devices.length>0 || machine) && <Group title="Shorts accounts">
      <SettingsRow title="Manage accounts on" labelFor="pub-machine"
        ctl={<select id="pub-machine" class="r-sel" value={machine} onChange={e=>select(e.currentTarget.value)}>
          <option value="">{nameOf("")} (this device)</option>
          {machine && !devices.some(m=>m.id===machine) && <option value={machine} disabled>Offline</option>}
          {devices.map(m=><option key={m.id} value={m.id}>{m.name}</option>)}
        </select>}/>
    </Group>}
    <AccountList key={machine} machine={machine} />
  </>;
}

function AccountList({machine}:{machine:string}) {
  const connections = useMemo(()=>forMachine(machine),[machine]);
  const login = useShortsLogin(machine,()=>connections.request());
  const { items, busy, error, loading } = connections.use();
  /* Show one account menu or removal confirmation at a time. */
  const [open, setOpen] = useState("");
  const [gone, setGone] = useState<Connection | null>(null);
  const timer = useRef(0);
  useEffect(() => () => clearTimeout(timer.current), []);
  const removed = (c: Connection) => { setOpen(""); setGone(c); clearTimeout(timer.current); timer.current = setTimeout(() => setGone(null), 8000) as unknown as number; };
  const undo = async () => { const c = gone; if (!c) return; clearTimeout(timer.current); await connections.request({ action: "restore", id: connectionId(c), platform: c.platform }); setGone(null); };
  const known = [...PLATFORMS, ...items.map((c) => c.platform).filter((x) => !PLATFORMS.includes(x))].filter((x, i, all) => all.indexOf(x) === i);
  const waiting = loading && !items.length;
  return <>
    <Group title="Publishing accounts" id="set-publishing">
      {!waiting && known.map((platform) => {
        const mine = items.filter(c => c.platform === platform);
        return (
          <div key={platform} class="pub-plat">
            {(mine.length ? mine : [undefined]).map((c, i) =>
              <Account key={i === 0 ? platform : c!.id} platform={platform} c={c} login={login} connections={connections} busy={busy || login.busy} open={open} setOpen={setOpen} removed={removed} />
            )}
            <LoginFeedback login={login} platform={platform} />
            <Grow open={gone?.platform === platform}>
              <p class="pub-gone" role="status">Removed {gone?.handle || gone?.name}<button type="button" class="linkish" disabled={busy} onClick={() => void undo()}>Undo</button></p>
            </Grow>
          </div>
        );
      })}
      {waiting && <SettingsRow title="Checking connections…" />}
      {error && <SettingsRow title={error} ctl={<button class="pill" onClick={() => connections.request()}>Retry</button>} />}
    </Group>
    <ElevenLabsRow login={login} machine={machine} />
  </>;
}
