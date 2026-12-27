/* Settings, Tools: the user's bots. The web address they come in by, the services they live on, and the projects' Bots. */
import { useEffect, useState } from "preact/hooks";
import { copyText } from "../util";
import { DotRow } from "../ui/controls";
import { Switch } from "../ui/Switch";
import { useStore } from "../store";
import { BotFaceOf } from "../manager/ProjectBotFace";
import { byBot, countJobs, countWords, managers } from "../manager/model";
import { openManager } from "../manager/ProjectManager";
import { closeSetup } from "../windows";
import { askBots, bots, connectorMessage, KINDS, kindOf, serviceSays, type Bots, type Service } from "./bots";
import "./bot.css";

export function BotSettings() {
  const b = bots.use();
  useEffect(() => { void askBots(); }, []);
  if (!b) return <div class="sg-list"><DotRow dot="" name="Grok Bot"><small>{b === null ? "Checking…" : "Update fridae on this computer to connect it."}</small></DotRow></div>;
  return <All b={b} />;
}

function All({ b }: { b: Bots }) {
  const [offers, setOffers] = useState<{ machine: string; name: string }[]>([]);
  useEffect(() => { if (!b.services.length) void askBots({ offers: true }).then((r) => setOffers(r.offers || [])); }, [b.services.length]);
  const [busy, setBusy] = useState(false), [error, setError] = useState("");
  /* the keys made on this page, by service: they are shown once, so one can only be copied while the page is open */
  const [keys, setKeys] = useState<Record<string, string>>({});
  const [, tick] = useState(0);
  const waits = b.services.some((s) => s.sent > s.heard || !s.ready);
  useEffect(() => { if (!waits) return; const t = setInterval(() => tick((n) => n + 1), 20_000); return () => clearInterval(t); }, [waits]);
  const send = async (body: Record<string, unknown>) => {
    setBusy(true); setError("");
    const r = await askBots(body);
    setBusy(false);
    if (!r.ok) setError(r.error || "That did not work.");
    const id = r.service || body.service;
    if (r.key && id) setKeys((k) => ({ ...k, [id as string]: r.key }));
    return r;
  };
  const free = KINDS.filter((k) => !b.services.some((s) => s.kind === k.id));
  return (
    <div class="gb-all" id="bots-all">
      <p class="gb-lede">Grok Bot has a computer, a browser and your connected accounts of its own. Connect it, and your projects' Bots have it do what needs those.</p>
      {b.services.length > 0 && <div class="sg-list gb-services">{b.services.map((s) => <One key={s.id} s={s} b={b} busy={busy} secret={keys[s.id] || ""} send={send} />)}</div>}
      {free.length > 0 && <div class="gb-add">
        {offers.map((o) => <button key={o.machine} type="button" class="pill sm main" disabled={busy} onClick={() => void send({ use: o.machine })}>{`Use the one on ${o.name}`}</button>)}
        {free.map((k) => <button key={k.id} type="button" class="pill sm" id={"gb-add-" + k.id} disabled={busy} title={k.note} onClick={() => void send({ add: { kind: k.id, name: k.name } })}>{offers.length ? "Connect another" : "Connect " + k.name}</button>)}
      </div>}
      {error && <div class="notice coffee-inline" role="alert">{error}</div>}
      {b.services.some((s) => s.ready) && <>
        <div class="gb-may">
          <label for="gb-each"><span>A Bot for every project</span><small>Also for new ones. It answers at once, runs the chats of its project, and has Grok Bot do what needs a browser, your mail or your accounts. You can make more for a project with the + over its chats.</small></label>
          <Switch id="gb-each" on={b.each} disabled={busy} onChange={(on) => void send({ each: on })} />
        </div>
        {b.services.filter((s) => s.ready).length > 1 && <div class="gb-may">
          <label for="gb-lead"><span>New Bots live on</span></label>
          <select class="r-sel" id="gb-lead" value={b.lead} disabled={busy} onChange={(e) => void send({ lead: e.currentTarget.value })}>{b.services.filter((s) => s.ready).map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}</select>
        </div>}
        <List />
      </>}
    </div>
  );
}

function One({ s, b, busy, secret, send }: { s: Service; b: Bots; busy: boolean; secret: string; send(x: Record<string, unknown>): Promise<any> }) {
  const [change, setChange] = useState(false);
  const says = serviceSays(s, Date.now() / 1000), kind = kindOf(s.kind), open = !s.via && (!s.ready || change);
  // the first answer is the proof that both ways work: until then the steps stay
  useEffect(() => { if (s.heard) setChange(false); }, [s.heard]);
  const to = (x: Record<string, unknown>) => send({ service: s.id, ...x });
  return (
    <DotRow dot={says.dot} name={s.name + (s.main && s.main !== s.name ? " · " + s.main : "")}>
      <small role="status">{says.text}</small>
      <div class="act">
        {s.ready && <button type="button" class="pill sm" disabled={busy} onClick={() => void to({ test: true })}>Test</button>}
        {s.ready && !s.via && <button type="button" class="pill sm" aria-expanded={open} onClick={() => setChange(!change)}>{open ? "Close" : "Change"}</button>}
        <button type="button" class="pill sm" disabled={busy} title="Its key stops working, and your own AIs run the projects it had." onClick={() => void to({ forget: true })}>{s.ready ? "Disconnect" : "Cancel"}</button>
      </div>
      <div class={"wg-grow gb-grow" + (open ? " open" : "")} inert={!open}><div class="wg-grow-in">
        <p class="gb-note">{kind.note}</p>
        <Steps s={s} b={b} busy={busy} secret={secret} to={to} />
        {s.ready && <Remote s={s} b={b} busy={busy} secret={secret} to={to} send={send} />}
      </div></div>
    </DotRow>
  );
}

function Steps({ s, b, busy, secret, to }: { s: Service; b: Bots; busy: boolean; secret: string; to(x: Record<string, unknown>): Promise<any> }) {
  const kind = kindOf(s.kind), [hook, setHook] = useState(s.hook), [hookKey, setHookKey] = useState(""), [copied, setCopied] = useState("");
  useEffect(() => { setHook(s.hook); }, [s.hook]);
  const copy = async (what: string, text: string) => { setCopied((await copyText(text)) ? what : ""); setTimeout(() => setCopied(""), 1600); };
  const message = kind.message("");
  return <>
    <ol class="gb-steps">
      {kind.steps.map((st, i) => (
        <li key={i}>
          <span>{st.say}</span>
          {st.copy && <div class="act">
            {st.open && <a class="pill sm" role="button" href={st.open(message)}>{"Open in " + kind.name}</a>}
            <button type="button" class="pill sm" onClick={() => void copy("message", message)}>{copied === "message" ? "Copied" : "Copy the message"}</button>
          </div>}
          {st.hook && <div class="gb-two">
            <input class="field" type="url" aria-label="Webhook URL" placeholder="Webhook URL" autocomplete="off" spellcheck={false} value={hook} onInput={(e) => setHook(e.currentTarget.value)} />
            <input class="field" type="password" aria-label="Webhook key" placeholder={s.hook_key ? "Key saved" : "Webhook key"} autocomplete="new-password" value={hookKey} onInput={(e) => setHookKey(e.currentTarget.value)} />
            <button type="button" class="pill sm" disabled={busy || (hook.trim() ? !(hookKey.trim() || s.hook_key) : !s.hook)}
              onClick={async () => { const on = !!hook.trim(), r = await to({ hook: hook.trim(), ...(on && hookKey.trim() ? { hook_key: hookKey.trim() } : {}), ...(on ? { test: true } : {}) }); if (r.ok) setHookKey(""); }}>{!hook.trim() && s.hook ? "Take it out" : "Connect"}</button>
          </div>}
        </li>
      ))}
    </ol>
  </>;
}

/** Running fridae from Grok Bot's own app takes a way in that stays: the user's own web address, and a key. */
function Remote({ s, b, busy, secret, to, send }: { s: Service; b: Bots; busy: boolean; secret: string; to(x: Record<string, unknown>): Promise<any>; send(x: Record<string, unknown>): Promise<any> }) {
  const [address, setAddress] = useState(b.address), [on, setOn] = useState(!!b.address && s.manages), [copied, setCopied] = useState("");
  useEffect(() => { setAddress(b.address); }, [b.address]);
  const copy = async (what: string, text: string) => { setCopied((await copyText(text)) ? what : ""); setTimeout(() => setCopied(""), 1600); };
  return <>
    <div class="gb-may">
      <label for={"gb-manages-" + s.id}><span>Run fridae from {s.name} itself</span><small>Ask it there, on your phone too, to start chats, give them work, and change projects and settings. This takes a web address of your own that leads here.</small></label>
      <Switch id={"gb-manages-" + s.id} on={on} disabled={busy} onChange={(x) => { setOn(x); void to({ manages: x }); }} />
    </div>
    <div class={"wg-grow gb-grow" + (on ? " open" : "")} inert={!on}><div class="wg-grow-in">
      <div class="gb-line">
        <label for="gb-address">The web address that leads to {b.door} here. Nothing else of fridae is behind it.</label>
        <input class="field" id="gb-address" type="url" placeholder="https://" autocomplete="off" spellcheck={false} value={address} onInput={(e) => setAddress(e.currentTarget.value)} onBlur={() => { if (address.trim() !== b.address) void send({ address: address.trim() }); }} />
      </div>
      {b.address && <div class="act gb-act">
        <button type="button" class="pill sm" onClick={() => void copy("message", connectorMessage(b.address))}>{copied === "message" ? "Copied" : "Copy the message for it"}</button>
        {secret ? <button type="button" class="pill sm" onClick={() => void copy("key", secret)}>{copied === "key" ? "Copied" : "Copy the key"}</button>
          : <button type="button" class="pill sm" disabled={busy} title="It is only shown when it is made. The one it has now stops working." onClick={async () => { const r = await to({ new_key: true }); if (r.key) await copy("key", r.key); }}>{copied === "key" ? "Copied" : "Copy a new key"}</button>}
      </div>}
      <p class="gb-note">Whoever has the key can put chats to work on this computer. Give it to Grok Bot only.</p>
    </div></div>
  </>;
}

/** The projects' Bots, and how each stands. */
function List() {
  const all = managers.use(), projects = useStore("projects"), chats = useStore("chats"), b = bots.use();
  const mine = projects.flatMap((p) => Object.values(all).filter((m) => m.project === p.path && byBot(m)));
  if (!mine.length) return null;
  const many = !!b && b.services.length > 1;
  return <ul class="gb-list">{mine.map((m) => {
    const st = m.bot?.state, words = st === "making" ? "Being made" : st === "failed" ? "Could not be made" : countWords(countJobs(m, chats)) || (st === "new" ? "Made when you first write to it" : "Nothing to do");
    return <li key={m.key}><button type="button" onClick={() => { closeSetup(); void openManager(m.key); }}>
      <BotFaceOf m={m} size={26} /><b>{m.bot?.name}</b><small class={st === "failed" ? "bad" : ""}>{(many && b ? (b.services.find((s) => s.id === m.by)?.name || "") + " · " : "") + words}</small>
    </button></li>;
  })}</ul>;
}
