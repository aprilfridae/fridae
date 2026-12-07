/* Settings, Other computers: pairing this computer with others (`PairGroup`, remote/Pair.tsx), then this computer
   letting the user's other computers connect. The switch (a guarded setting:
   only this page turns it on), the pairing code with its countdown, this computer's name (which the user can change) and port, and the computers
   paired with it, each with Remove. While the page is in front it asks the app every 2 seconds, so a computer that
   just paired, or a code that ran out, shows without a press. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { cell, useStore } from "../store";
import { shown } from "./state";
import { ago } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { Press } from "../ui/Press";
import { ListRow } from "../ui/Row";
import { PairGroup, pairShown } from "../remote/Pair";
import { loadMachines } from "../remote/remote";
import { useAutonomousAgentsEnabled } from "../agents/servers";
import { host as appHost } from "../host";
import { closeRoutines } from "../windows";

type Device = { id: string; name: string; paired_at: number; last_seen: number };
type Host = { on: boolean; port: number | null; name: string; system_name?: string; devices: Device[]; code: { text: string; expires: number } | null; error: string | null };

const host = cell<Host | null>(null);
/* what to check when the other computers can't find this one: the system's own words for its firewall */
const FIREWALL = /Mac/.test(navigator.userAgent)
  ? "If your other computers can't find this one, your Mac may be blocking Fridae. Allow Fridae when your Mac asks about incoming connections or devices on your local network. To check later: System Settings › Network › Firewall, and Privacy & Security › Local Network."
  : "If your other computers can't find this one, Windows may be blocking Fridae. In Windows Settings › Network, set this network to Private, and allow Fridae when Windows asks.";
async function load(body?: unknown) {
  try { host.set(await api("/api/remote/host", body)); } catch (e) {}
}

const day = (ts: number) => new Date(ts * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
/* what is left of a code, as m:ss */
function left(expires: number) {
  const s = Math.max(0, Math.round(expires - Date.now() / 1000));
  return Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0");
}

function Code({ code }: { code: { text: string; expires: number } }) {
  const [, tick] = useState(0);
  useEffect(() => { const t = setInterval(() => tick((n) => n + 1), 1000); return () => clearInterval(t); }, []);
  return (
    <div class="rm-pair">
      <div class="rm-code" aria-label={"Pairing code " + code.text.split("").join(" ")}>{code.text}</div>
      <p class="sub">Type this on your other computer. It works once, for <span class="rm-left">{left(code.expires)}</span> more.</p>
      <div class="act"><Press onPress={() => load({ action: "cancel-code" })}>Cancel</Press></div>
    </div>
  );
}

function DeviceRow({ d }: { d: Device }) {
  const [asking, setAsking] = useState(false);
  const used = d.last_seen > d.paired_at ? " · last used " + ago(d.last_seen) : "";
  if (asking) return (
    <ListRow name={d.name} line={"Remove " + d.name + "? It can connect again only after you pair it with a new code."}>
      <div class="act"><Press cls="pill sm main" onPress={() => load({ action: "revoke", device: d.id })}>Remove</Press><button class="pill sm" onClick={() => setAsking(false)}>Cancel</button></div>
    </ListRow>
  );
  return <ListRow name={d.name} line={"Paired " + day(d.paired_at) + used}><button class="pill sm" aria-label={"Remove " + d.name} onClick={() => setAsking(true)}>Remove</button></ListRow>;
}

/* This computer's name, as it shows here and on the user's other computers. Saved on Enter or on leaving the box;
   left empty, the system's own name comes back. */
function NameRow({ h }: { h: Host }) {
  const sys = h.system_name || "", given = h.name && h.name !== sys ? h.name : "";
  const [text, setText] = useState(given), [typing, setTyping] = useState(false);
  useEffect(() => { if (!typing) setText(given); }, [given, typing]);
  const save = async () => {
    setTyping(false);
    if (text.trim() === given) return;
    await load({ action: "rename", name: text });
    await loadMachines();
  };
  return (
    <SettingsRow id="set-remote-name" title="Name" labelFor="remote-name"
      desc={sys ? "How this computer shows here and on your other computers. Leave it empty to use its own name, " + sys + "." : "How this computer shows here and on your other computers."}
      ctl={<input class="field" id="remote-name" type="text" autocomplete="off" spellcheck={false} maxLength={60} placeholder={sys || "Name"} value={text}
        onInput={(e) => { setTyping(true); setText((e.target as HTMLInputElement).value); }}
        onKeyDown={(e) => { if (e.key === "Enter") (e.target as HTMLInputElement).blur(); if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); setText(given); setTyping(false); } }}
        onBlur={save} />} />
  );
}

export function Remote() {
  const _s = useStore((st) => st.settings), h = host.use();
  const autonomous = useAutonomousAgentsEnabled();
  const headlessHost = useStore((st) => !!st.status?.web_mode || !!st.status?.always_on_capable);
  const here = !!_s && shown("remote");
  /* finding computers on the network runs while this page is in front */
  useEffect(() => { pairShown(here); return () => pairShown(false); }, [here]);
  useEffect(() => {
    if (!here) return;
    load();
    const t = setInterval(load, 2000);
    return () => clearInterval(t);
  }, [here]);
  const on = !!(h && h.on), devices = (h && h.devices) || [];
  return (<>
    {!headlessHost && (
      <Group id="set-autonomous" find="autonomous agents server vps homelab director 24/7 always-on" title="Autonomous agent server">
        <SettingsRow
          id="set-autonomous-on"
          title="Always-on autonomous agents (VPS / homelab)"
          labelFor="autonomous-on"
          desc="Include the Agents panel, Director, scheduled plans, and background jobs for a 24/7 Linux server or homelab. Keep this off if you only use Fridae on this computer."
          ctl={
            <Switch
              id="autonomous-on"
              on={autonomous}
              onChange={async (v) => {
                await api("/api/autonomous-agents", { on: v });
                await appHost.refresh();
                if (!v) closeRoutines();
              }}
            />
          }
        />
      </Group>
    )}
    <PairGroup />
    <Group id="set-remote-host" find="network tailscale pair remote laptop devices name rename" title="This computer">
      {h && <NameRow h={h} />}
      <SettingsRow id="set-remote-on" title="Let my other computers connect" labelFor="remote-on"
        desc="Your other computers on this network, or on Tailscale, can run chats here after you pair them."
        ctl={<Switch id="remote-on" on={on} onChange={(v) => load({ action: v ? "on" : "off" })} />}>
        {on && <p class="sr-status">{FIREWALL}</p>}
        {h && h.error && <p class="sr-status rm-error">{h.error}</p>}
      </SettingsRow>
      {on && h && h.port !== null && (
        <SettingsRow id="set-remote-pair" title="Pairing" desc={"Your other computers reach this one on port " + h.port + "."}
          ctl={h.code ? undefined : <Press cls="pill" onPress={() => load({ action: "code" })}>Show a pairing code</Press>}
          after={h.code ? <Code code={h.code} /> : undefined} />
      )}
      {on && <div class="sg-list" id="remote-devices">{devices.map((d) => <DeviceRow d={d} />)}</div>}
    </Group>
  </>);
}
