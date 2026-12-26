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
import { askBots, bots, KINDS, kindOf, linkOf, serviceSays, type Bots, type Service } from "./bots";
import "./bot.css";

export function BotSettings() {
  const b = bots.use();
  useEffect(() => { void askBots(); }, []);
  if (!b) return <div class="sg-list"><DotRow dot="" name="Bots"><small>{b === null ? "Checking…" : "Update fridae on this computer to connect them."}</small></DotRow></div>;
  return <All b={b} />;
}

function All({ b }: { b: Bots }) {
  const [address, setAddress] = useState(b.address), [busy, setBusy] = useState(false), [error, setError] = useState(""), [name, setName] = useState<string | null>(null);
  /* the keys made on this page, by service: they are shown once, so a link can only be copied while the page is open */
  const [keys, setKeys] = useState<Record<string, string>>({});
  const [, tick] = useState(0);
  const waits = b.services.some((s) => s.sent > s.heard || !s.ready);
  useEffect(() => { if (!waits) return; const t = setInterval(() => tick((n) => n + 1), 20_000); return () => clearInterval(t); }, [waits]);
  useEffect(() => { setAddress(b.address); }, [b.address]);
  const send = async (body: Record<string, unknown>) => {
    setBusy(true); setError("");
    const r = await askBots(body);
    setBusy(false);
    if (!r.ok) setError(r.error || "That did not work.");
    const id = r.service || body.service;
    if (r.key && id) setKeys((k) => ({ ...k, [id as string]: r.key }));
    return r;
  };
  const good = /^https:\/\/\S+\.\S+/.test(address.trim());
  const add = async (kind: string, called: string) => { const r = await send({ address: address.trim(), add: { kind, name: called } }); if (r.ok) setName(null); };
  const free = KINDS.filter((k) => k.id === "other" || !b.services.some((s) => s.kind === k.id));
  return (
    <div class="gb-all" id="bots-all">
      <p class="gb-lede">Bots have a computer, a browser and your connected accounts of their own. Connect the ones you use, and each project gets a Bot that runs it.</p>
      <div class="gb-line">
        <label for="gb-address">The web address that leads to {b.door} here. The bots come in by it, and nothing else of fridae is behind it.</label>
        <input class="field" id="gb-address" type="url" placeholder="https://" autocomplete="off" spellcheck={false} value={address} onInput={(e) => setAddress(e.currentTarget.value)} onBlur={() => { if (address.trim() !== b.address) void send({ address: address.trim() }); }} />
      </div>
      {b.services.length > 0 && <div class="sg-list gb-services">{b.services.map((s) => <One key={s.id} s={s} b={b} busy={busy} link={keys[s.id] ? linkOf(b.address, keys[s.id]) : ""} send={send} />)}</div>}
      <div class="gb-add" role="group" aria-label="Connect a bot">
        {name === null ? free.map((k) => <button key={k.id} type="button" class="pill sm" id={"gb-add-" + k.id} disabled={busy || !good} title={good ? k.note : "Fill in the web address first."} onClick={() => (k.id === "other" ? setName("") : void add(k.id, k.name))}>{"+ " + k.name}</button>)
          : <form class="gb-two" onSubmit={(e) => { e.preventDefault(); void add("other", name); }}>
            <input class="field" id="gb-name" autofocus maxLength={40} placeholder="What is it called?" value={name} onInput={(e) => setName(e.currentTarget.value)} />
            <button type="submit" class="pill sm" disabled={busy || !name.trim()}>Connect</button><button type="button" class="pill sm" onClick={() => setName(null)}>Cancel</button>
          </form>}
      </div>
      {error && <div class="notice coffee-inline" role="alert">{error}</div>}
      {b.services.some((s) => s.ready) && <>
        <div class="gb-may">
          <label for="gb-each"><span>A Bot for every project</span><small>Also for new ones. It runs the chats of its project, and does what needs a browser, your mail or your accounts itself. You can make more for a project with the + over its chats.</small></label>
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

function One({ s, b, busy, link, send }: { s: Service; b: Bots; busy: boolean; link: string; send(x: Record<string, unknown>): Promise<any> }) {
  const [change, setChange] = useState(false);
  const says = serviceSays(s, Date.now() / 1000), kind = kindOf(s.kind), open = !s.ready || change;
  // the first answer is the proof that both ways work: until then the steps stay
  useEffect(() => { if (s.heard) setChange(false); }, [s.heard]);
  const to = (x: Record<string, unknown>) => send({ service: s.id, ...x });
  return (
    <DotRow dot={says.dot} name={s.name + (s.main && s.main !== s.name ? " · " + s.main : "")}>
      <small role="status">{says.text}</small>
      <div class="act">
        {s.ready && <button type="button" class="pill sm" disabled={busy} onClick={() => void to({ test: true })}>Test</button>}
        {s.ready && <button type="button" class="pill sm" aria-expanded={open} onClick={() => setChange(!change)}>{open ? "Close" : "Change"}</button>}
        <button type="button" class="pill sm" disabled={busy} title="Its link stops working, and your own AIs run the projects it had." onClick={() => void to({ forget: true })}>Disconnect</button>
      </div>
      <div class={"wg-grow gb-grow" + (open ? " open" : "")} inert={!open}><div class="wg-grow-in">
        <p class="gb-note">{kind.note}</p>
        <Steps s={s} b={b} busy={busy} link={link} to={to} />
        {s.ready && <div class="gb-may">
          <label for={"gb-manages-" + s.id}><span>Run fridae from {s.name} itself</span><small>Ask it there, on your phone too: it can start chats, give them work, and change projects and settings. Chats work with full access to this computer.</small></label>
          <Switch id={"gb-manages-" + s.id} on={s.manages} disabled={busy} onChange={(on) => void to({ manages: on })} />
        </div>}
      </div></div>
    </DotRow>
  );
}

function Steps({ s, b, busy, link, to }: { s: Service; b: Bots; busy: boolean; link: string; to(x: Record<string, unknown>): Promise<any> }) {
  const kind = kindOf(s.kind), [hook, setHook] = useState(s.hook), [hookKey, setHookKey] = useState(""), [copied, setCopied] = useState("");
  useEffect(() => { setHook(s.hook); }, [s.hook]);
  const copy = async (what: string, text: string) => { setCopied((await copyText(text)) ? what : ""); setTimeout(() => setCopied(""), 1600); };
  return <>
    {!link && <div class="gb-fresh"><span>For the steps it needs a link of its own, which is only shown when it is made.</span><button type="button" class="pill sm" disabled={busy} title={s.ready ? "The link it has now stops working." : ""} onClick={() => void to({ new_key: true })}>Make a new link</button></div>}
    <ol class={"gb-steps" + (link ? "" : " off")}>
      {kind.steps.map((st, i) => (
        <li key={i}>
          <span>{st.say}</span>
          {st.copy && <div class="act">
            {st.open && <a class="pill sm" role="button" aria-disabled={!link} href={link ? st.open(kind.message(link, b.address)) : undefined}>{"Open in " + kind.name}</a>}
            <button type="button" class="pill sm" disabled={!link} onClick={() => void copy(String(i), st.copy === "link" ? link + "/mcp" : kind.message(link, b.address))}>{copied === String(i) ? "Copied" : st.copy === "link" ? "Copy the link" : "Copy the message"}</button>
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
    {link && <p class="gb-note">Whoever has the link can put chats to work on this computer. Give it to this bot only.</p>}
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
