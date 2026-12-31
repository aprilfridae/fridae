import { Fold } from "./Fold";
/* Settings, Other computers: autonomous agent server toggle, pairing, and remote host settings. */
import { useEffect, useState } from "preact/hooks";
import { api } from "../api";
import { cell, useStore } from "../store";
import { shown } from "./state";
import { ago, halt, valOf } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { Switch } from "../ui/Switch";
import { CopyBtn, ListRow, Press } from "../ui/controls";
import { PairGroup, pairShown } from "../remote/Pair";
import { loadMachines } from "../remote/remote";
import { thisComputer } from "../console/mode";

type Device = { id: string; name: string; paired_at: number; last_seen: number };
type Host = { on: boolean; port: number | null; name: string; system_name?: string; devices: Device[]; code: { text: string; expires: number } | null; error: string | null };

const it = thisComputer.toLowerCase();
const host = cell<Host | null>(null);
const FIREWALL = "If another computer can’t find this one, check that both are on the same network and that your firewall allows Fridae connections.";

const load = async (body?: unknown) => { try { host.set(await api("/api/remote/host", body)); } catch {} };
const day = (ts: number) => new Date(ts * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
const left = (expires: number) => { const s = Math.max(0, Math.round(expires - Date.now() / 1000)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`; };

function Code({ code }: { code: { text: string; expires: number } }) {
  const [, tick] = useState(0);
  useEffect(() => { const t = setInterval(() => { if (!document.hidden) tick((n) => n + 1); }, 1000); return () => clearInterval(t); }, []);
  return (
    <div class="rm-pair">
      <div class="rm-code" aria-label={"Pairing code " + code.text.split("").join(" ")}>{code.text}</div>
      <p class="sub">Type this on your other computer. It works once, for <span class="rm-left">{left(code.expires)}</span> more.</p>
      <div class="act"><CopyBtn text={code.text} label="Copy code" /><Press onPress={() => load({ action: "cancel-code" })}>Cancel</Press></div>
    </div>
  );
}

function DeviceRow({ d }: { d: Device }) {
  const [asking, setAsking] = useState(false);
  const used = d.last_seen > d.paired_at ? " · last used " + ago(d.last_seen) : "";
  if (asking) return (
    <ListRow name={d.name} line={`Remove ${d.name}? It can connect again only after you pair it with a new code.`}>
      <div class="act"><Press cls="pill sm main" onPress={() => load({ action: "revoke", device: d.id })}>Remove</Press><button class="pill sm" onClick={() => setAsking(false)}>Cancel</button></div>
    </ListRow>
  );
  return <ListRow name={d.name} line={`Paired ${day(d.paired_at)}${used}`}><button class="pill sm" aria-label={"Remove " + d.name} onClick={() => setAsking(true)}>Remove</button></ListRow>;
}

function NameRow({ h }: { h: Host }) {
  const sys = h.system_name || "", given = h.name && h.name !== sys ? h.name : "";
  const [text, setText] = useState(given), [typing, setTyping] = useState(false);
  useEffect(() => { if (!typing) setText(given); }, [given, typing]);
  const save = async () => { setTyping(false); if (text.trim() === given) return; await load({ action: "rename", name: text }); await loadMachines(); };
  return (
    <SettingsRow id="set-remote-name" title="Name" labelFor="remote-name"
      desc={sys ? `How ${it} shows here and on your other computers. Leave it empty to use its own name, ${sys}.` : `How ${it} shows here and on your other computers.`}
      ctl={<input class="field" id="remote-name" type="text" autocomplete="off" spellcheck={false} maxLength={60} placeholder={sys || "Name"} value={text}
        onInput={(e) => { setTyping(true); setText(valOf(e)); }}
        onKeyDown={(e) => { if (e.key === "Enter") (e.target as HTMLInputElement).blur(); if (e.key === "Escape") { halt(e); setText(given); setTyping(false); } }}
        onBlur={save} />} />
  );
}

/** How this computer is reached, asked again while the page about it is in front. */
function useHost() {
  const _s = useStore("settings"), h = host.use();
  const here = !!_s && shown("remote");
  useEffect(() => { if (!here) return; load(); const t = setInterval(() => { if (!document.hidden) load(); }, 4000); return () => clearInterval(t); }, [here]);
  return { h, here };
}
const PairFold = ({ here }: { here: boolean }) => {
  const [pairing, setPairing] = useState(false);
  useEffect(() => {
    if (here && pairing) pairShown(true);
    return () => pairShown(false);
  }, [here, pairing]);
  return <Fold title="Pair another computer" onOpenChange={setPairing}><PairGroup /></Fold>;
};
const PairRow = ({ h }: { h: Host }) => (
  <SettingsRow id="set-remote-pair" title="Pairing" desc={`Your other computers reach ${it} on port ${h.port}.`}
    ctl={h.code ? undefined : <Press cls="pill" onPress={() => load({ action: "code" })}>Show a pairing code</Press>}
    after={h.code ? <Code code={h.code} /> : undefined} />
);

export function Remote() {
  const { h, here } = useHost(), on = !!h?.on, devices = h?.devices || [];
  return (
    <Group id="set-computers" title="Computers">
      <PairFold here={here} />
      <Fold title="This computer" hint={h?.name}><Group id="set-remote-host" find="network tailscale pair remote laptop devices name rename" title="This computer">
        {h && <NameRow h={h} />}
        <SettingsRow id="set-remote-on" title="Let my other computers connect" labelFor="remote-on"
          desc="Your other computers on this network, or on Tailscale, can run chats here after you pair them."
          ctl={<Switch id="remote-on" on={on} onChange={(v) => load({ action: v ? "on" : "off" })} />}>
          {on && <p class="sr-status">{FIREWALL}</p>}
          {h?.error && <p class="sr-status rm-error">{h.error}</p>}
        </SettingsRow>
        {on && h && h.port !== null && <PairRow h={h} />}
        {on && <div class="sg-list" id="remote-devices">{devices.map((d) => <DeviceRow d={d} />)}</div>}
      </Group></Fold>
    </Group>
  );
}

/** The same on a server's own page, where it is always on: who is paired comes first. */
export function ServerComputers({ onReady }: { onReady?: () => void }) {
  const { h, here } = useHost();
  useEffect(() => { if (h) onReady?.(); }, [!h]);
  if (!h) return null;
  return <>
    <Group id="set-computers" title="Paired computers">
      {h.devices.length > 0 ? <div class="sg-list" id="remote-devices">{h.devices.map((d) => <DeviceRow key={d.id} d={d} />)}</div>
        : <SettingsRow title="No computer is paired yet" desc="On your computer, open fridae, then Settings, Computers & Tools, Pair another computer. Pick this server there and type a pairing code from here." />}
      {h.port !== null && <PairRow h={h} />}
      {h.error && <p class="sr-status rm-error">{h.error}</p>}
    </Group>
    <Group id="set-remote-host" title={thisComputer}><NameRow h={h} /></Group>
    <Group title="Other fridae computers"><PairFold here={here} /></Group>
  </>;
}
