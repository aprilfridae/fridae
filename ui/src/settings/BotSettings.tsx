/* Settings, Tools: the user's bots. The web address they come in by, the services they live on, and the projects' Bots. */
import type { ComponentChildren } from "preact";
import { useEffect, useState } from "preact/hooks";
import { copyText } from "../util";
import { DotRow } from "../ui/controls";
import { Switch } from "../ui/Switch";
import { AI_NAME, AiLogo } from "../ui/AiLogo";
import { useStore } from "../store";
import { BotFaceOf } from "../manager/ProjectBotFace";
import { byBot, countJobs, countWords, managers, type Manager } from "../manager/model";
import { openManager } from "../manager/ProjectManager";
import { closeSetup } from "../windows";
import { onConsole } from "../console/mode";
import { toChat } from "../console/leave";
import { openLink } from "../ai";
import { engines, loadEngines } from "../bots/page";
import { askBots, bots, connectorMessage, serviceSays, type Bots, type Service } from "./bots";
import { CliBots } from "./CliBots";
import { OtherBots } from "./OtherBots";
import "./bot.css";
import { RequestLimits } from "./RequestLimits";

const AIS = ["claude", "chatgpt", "gemini", "opencode", "cursor"];

export function BotSettings() {
  const b = bots.use();
  return <><BotServices><BotStart /></BotServices>{b && <><BotList /><RequestLimits /></>}</>;
}

/** Whether projects start with a Bot, and who runs a new one. */
export function BotStart() { const b = bots.use(); return b ? <Start b={b} /> : null; }

/** The services Bots live on. `children` come first, once they can be asked. */
export function BotServices({ children }: { children?: ComponentChildren }) {
  const b = bots.use();
  useEffect(() => { void askBots(); }, []);
  if (!b) return <div class="sg-list"><DotRow dot="" name="Grok Bot"><small>{b === null ? "Checking…" : "Update fridae on this computer to connect it."}</small></DotRow></div>;
  // (a server has Bots of its own: what else could be one is only shown where it already is)
  const others = !engines.use()[""] || othersToo(b);
  return <>{children}<BotEngine />{others && <><All b={b} />{b.services.every((s) => s.tools !== undefined) && <><OtherBots b={b} /><CliBots b={b} /></>}</>}</>;
}

export const othersToo = (b: Bots | null | false) => !!b && b.services.some((s) => s.kind !== "openmausbot");
/** A server's own Bots: how they stand. Nothing where there are none. */
export function BotEngine() {
  const e = engines.use()[""], c = e?.computers;
  useEffect(() => { void loadEngines(); }, []);
  if (!e) return null;
  return <div class="sg-list">
    <DotRow dot={e.on ? "ok" : e.error ? "bad" : ""} name="Bots"><small role="status">{e.on ? "Running on this server. You pick what each one runs on under its message box." : e.error || e.doing || "Starting"}</small></DotRow>
    {c && e.on && <DotRow dot={c.ready ? "ok" : c.error ? "bad" : ""} name="Their computers"><small role="status">{c.ready ? `Each Bot has a Linux desktop of its own, for up to ${c.most} Bots. It turns itself off when it has nothing to do.` : c.error || "Being set up. This happens once and takes a few minutes."}</small></DotRow>}
  </div>;
}

function Start({ b }: { b: Bots }) {
  const [busy, setBusy] = useState(false), [error, setError] = useState(""), ai: any = useStore("status")?.ai || {};
  const set = async (body: Record<string, unknown>) => { setBusy(true); setError(""); const r = await askBots(body); setBusy(false); if (!r.ok) setError(r.error || "That did not work."); };
  const live = b.services.filter((s) => s.ready), mine = AIS.filter((id) => ai.installed?.[id]);
  const browses = live.find((s) => !s.program);
  const now = b.start || b.lead || (mine.includes(ai.default) ? ai.default : mine[0]) || "";
  return <div class="gb-all gb-start">
    <div class="gb-may">
      <label for="gb-each"><span>Start every project with a Bot</span><small>It runs the project's chats and looks after its routines. You can make more with the + over a project's chats.</small></label>
      <Switch id="gb-each" on={b.each} disabled={busy} onChange={(on) => void set({ each: on })} />
    </div>
    {b.start !== undefined && !engines.get()[""] && <div class="gb-may">
      <label for="gb-start"><span>New Bots run on</span><small>{browses && now !== browses.id ? `${browses.name} still does what needs a browser or your accounts.` : "The Bots you have stay as they are. You can pick another one each time you make a Bot."}</small></label>
      <select class="r-sel" id="gb-start" value={now} disabled={busy} onChange={(e) => void set({ start: e.currentTarget.value })}>
        {live.map((s) => <option key={s.id} value={s.id}>{s.name}</option>)}
        {!browses && <option value="" disabled>Grok Bot (sign in below)</option>}
        {mine.map((id) => <option key={id} value={id}>{AI_NAME[id]}</option>)}
      </select>
    </div>}
    {error && <div class="notice coffee-inline" role="alert">{error}</div>}
  </div>;
}

function All({ b }: { b: Bots }) {
  const [offers, setOffers] = useState<{ machine: string; name: string }[]>([]);
  const services = b.services.filter((s) => s.kind === "grok");
  useEffect(() => { if (!services.length) void askBots({ offers: true }).then((r) => setOffers(r.offers || [])); }, [services.length]);
  const [busy, setBusy] = useState(false), [error, setError] = useState(""), [link, setLink] = useState("");
  /* the keys made on this page, by service: they are shown once, so one can only be copied while the page is open */
  const [keys, setKeys] = useState<Record<string, string>>({});
  const web = useStore((s) => !!s.status?.web_mode);
  const send = async (body: Record<string, unknown>) => {
    setBusy(true); setError("");
    const r = await askBots(body);
    setBusy(false);
    if (!r.ok) setError(r.error || "That did not work.");
    const id = r.service || body.service;
    if (r.key && id) setKeys((k) => ({ ...k, [id as string]: r.key }));
    return r;
  };
  const signIn = async () => {
    // (a browser only lets a page open a tab while the press lasts)
    const tab = web ? window.open("about:blank", "_blank") : null;
    const r = await send({ signin: true });
    if (!r.link) { tab?.close(); return; }
    setLink(r.link);
    if (tab) { tab.opener = null; tab.location.href = r.link; } else void openLink(r.link);
  };
  const on = services.some((s) => s.direct && s.ready && !s.error);
  return (
    <div class="gb-all" id="bots-all">
      <p class="gb-lede">{on ? "Each of your projects has a Bot of its own in Grok Bot, and you talk to it here." : "Bots live on a Linux server: install fridae on one, connect it under Computers, and its projects have them. On this computer, a Grok Bot of yours can be the Bot of each project."}</p>
      {services.length > 0 && <div class="sg-list gb-services">{services.map((s) => <One key={s.id} s={s} b={b} busy={busy} secret={keys[s.id] || ""} send={send} />)}</div>}
      {b.signing ? <div class="gb-add gb-wait" role="status">
        <span>Press "Sign in" on the page that opened. This carries on by itself.</span>
        {link && <button type="button" class="pill sm" onClick={() => void openLink(link)}>Open it again</button>}
        <button type="button" class="pill sm" onClick={() => void send({ signin: false })}>Cancel</button>
      </div> : !on && <div class="gb-add">
        <button type="button" class="pill sm main" id="gb-signin" disabled={busy} onClick={() => void signIn()}>Sign in to Grok Bot</button>
        {offers.map((o) => <button key={o.machine} type="button" class="pill sm" disabled={busy} title="It does what needs a browser or your accounts. Your own AIs answer here." onClick={() => void send({ use: o.machine })}>{`Use the one on ${o.name}`}</button>)}
      </div>}
      {(error || b.sign_error) && !b.signing && <div class="notice coffee-inline" role="alert">{error || b.sign_error}</div>}
    </div>
  );
}

function One({ s, b, busy, secret, send }: { s: Service; b: Bots; busy: boolean; secret: string; send(x: Record<string, unknown>): Promise<any> }) {
  const [open, setOpen] = useState(false);
  const says = serviceSays(s, Date.now() / 1000), to = (x: Record<string, unknown>) => send({ service: s.id, ...x });
  return (
    <DotRow dot={says.dot} name={<span class="gb-name"><AiLogo ai="grokbot" size={16} />{s.name}</span>}>
      <small role="status">{says.text}</small>
      <div class="act">
        {s.ready && !s.via && <button type="button" class="pill sm" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? "Close" : "More"}</button>}
        <button type="button" class="pill sm" disabled={busy} title="It is signed out here, and your own AIs go on in the projects it had." onClick={() => void to({ forget: true })}>Disconnect</button>
      </div>
      <div class={"wg-grow gb-grow" + (open ? " open" : "")} inert={!open}><div class="wg-grow-in">
        {s.ready && <Remote s={s} b={b} busy={busy} secret={secret} to={to} send={send} />}
      </div></div>
    </DotRow>
  );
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

/** The projects' Bots, and how each stands. Pressed, one opens its chat. `none`: shown where there are none. */
export function BotList({ none }: { none?: ComponentChildren } = {}) {
  const all = managers.use(), projects = useStore("projects"), chats = useStore("chats"), b = bots.use();
  const mine = projects.flatMap((p) => Object.values(all).filter((m) => m.project === p.path && byBot(m) && !m.twin));
  if (!mine.length) return <>{none}</>;
  const open = (m: Manager) => { if (onConsole) toChat({ chat: m.chat }); else { closeSetup(); void openManager(m.key); } };
  const many = !!b && b.services.length > 1;
  return <ul class="gb-list">{mine.map((m) => {
    const on = many && b ? b.services.find((s) => s.id === m.by)?.name || "" : "", st = m.bot?.state, words = st === "making" ? "Being made" : st === "failed" ? "Could not be made" : countWords(countJobs(m, chats)) || (st === "new" ? "Made when you first write to it" : "Nothing to do");
    return <li key={m.key}><button type="button" onClick={() => open(m)}>
      <BotFaceOf m={m} size={26} /><b>{m.bot?.name}</b><small class={st === "failed" ? "bad" : ""}>{(on ? on + " · " : "") + words}</small>
    </button></li>;
  })}</ul>;
}
