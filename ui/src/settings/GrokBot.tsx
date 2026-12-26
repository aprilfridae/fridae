/* Settings, Tools: the user's Grok Bot. Connected once: the way in (an address and a key) and the way out (a webhook). */
import { useEffect, useState } from "preact/hooks";
import { copyText } from "../util";
import { DotRow } from "../ui/controls";
import { Switch } from "../ui/Switch";
import { useStore } from "../store";
import { BotFace } from "../ui/BotFace";
import { projectBadgeFor } from "../sidebar/ProjectBar";
import { countJobs, countWords, managers, moodOf } from "../manager/model";
import { openManager } from "../manager/ProjectManager";
import { closeSetup } from "../windows";
import { askBot, botLink, botSays, grokBot, setupMessage, type Bot } from "./botLink";
import "./bot.css";

export function GrokBot() {
  const bot = grokBot.use();
  useEffect(() => { void askBot(); }, []);
  if (!bot) return <div class="sg-list"><DotRow dot="" name="Grok Bot"><small>{bot === null ? "Checking…" : "Update fridae on this computer to connect it."}</small></DotRow></div>;
  return <Row bot={bot} />;
}

function Row({ bot }: { bot: Bot }) {
  const [change, setChange] = useState(false), [busy, setBusy] = useState(false), [error, setError] = useState("");
  const [, tick] = useState(0);
  const waits = bot.ready && bot.sent > bot.heard;
  useEffect(() => { if (!waits) return; const t = setInterval(() => tick((n) => n + 1), 20_000); return () => clearInterval(t); }, [waits]);
  // the first answer is the proof that both ways work: until then the steps stay
  const proven = bot.ready && bot.heard > 0, open = !proven || change;
  useEffect(() => { if (bot.heard) setChange(false); }, [bot.heard]);
  const send = async (body: Record<string, unknown>) => {
    setBusy(true); setError("");
    const r = await askBot(body);
    setBusy(false);
    if (!r.ok) setError(r.error || "That did not work.");
    return r;
  };
  const says = botSays(bot, Date.now() / 1000);
  return (
    <div class="sg-list" id="grok-bot-row">
      <DotRow dot={bot.error ? "warn" : waits ? "live" : bot.ready && bot.heard ? "ok" : ""} name="Grok Bot">
        <small role="status">{says.text}</small>
        <div class="act" hidden={!bot.ready}>
          {bot.ready && <button type="button" class="pill sm" id="gb-test" disabled={busy} onClick={() => void send({ test: true })}>Test</button>}
          {proven && <button type="button" class="pill sm" id="gb-open" aria-expanded={open} onClick={() => setChange(!change)}>{open ? "Close" : "Change"}</button>}
          {bot.ready && <button type="button" class="pill sm" id="gb-forget" disabled={busy} title="Its key stops working, and your own AIs run the managers it had." onClick={() => { setChange(false); void send({ forget: true }); }}>Disconnect</button>}
        </div>
        <div class={"wg-grow gb-grow" + (open ? " open" : "")} inert={!open}><div class="wg-grow-in"><Steps bot={bot} busy={busy} send={send} /></div></div>
        {bot.ready && <>
          <div class="gb-may">
            <label for="gb-each"><span>A Bot for every project</span><small>{(bot.main || "Your main Bot") + " makes them in Grok Bot, also for new projects. Each runs the chats of its project, and does what needs a browser, your mail or your accounts itself."}</small></label>
            <Switch id="gb-each" on={bot.each !== false} disabled={busy} onChange={(on) => void send({ each: on })} />
          </div>
          <Bots />
          <div class="gb-may">
            <label for="gb-manages"><span>Run fridae from Grok Bot's own app</span><small>Ask any of your Bots there, on your phone too: it can start chats, give them work, and change projects and settings. Chats work with full access to this computer.</small></label>
            <Switch id="gb-manages" on={bot.manages} disabled={busy} onChange={(on) => void send({ manages: on })} />
          </div>
        </>}
        {error && <div class="notice coffee-inline" role="alert">{error}</div>}
      </DotRow>
    </div>
  );
}

/** The projects' Bots, and how each stands. */
function Bots() {
  const all = managers.use(), projects = useStore("projects"), chats = useStore("chats");
  const mine = projects.filter((p) => all[p.path]?.by === "grok");
  if (!mine.length) return null;
  return <ul class="gb-list">{mine.map((p) => {
    const m = all[p.path], n = countJobs(m, chats), st = m.bot?.state;
    return <li key={p.path}><button type="button" disabled={st === "making"} onClick={() => { closeSetup(); void openManager(p.path); }}>
      <BotFace name={p.name || ""} color={projectBadgeFor(projects, p.path, p.name || "").bg} size={26} mood={moodOf(m, n)} /><b>{m.bot?.name || p.name}</b>
      <small class={st === "failed" ? "bad" : ""}>{st === "making" ? "Being made" : st === "failed" ? "Could not be made" : countWords(n) || "Nothing to do"}</small>
    </button></li>;
  })}</ul>;
}

function Steps({ bot, busy, send }: { bot: Bot; busy: boolean; send(b: Record<string, unknown>): Promise<any> }) {
  const [address, setAddress] = useState(bot.address), [hook, setHook] = useState(bot.hook), [hookKey, setHookKey] = useState(""), [copied, setCopied] = useState("");
  useEffect(() => { setAddress(bot.address); }, [bot.address]);
  useEffect(() => { setHook(bot.hook); }, [bot.hook]);
  const good = /^https:\/\/\S+\.\S+/.test(address.trim()), message = setupMessage(address.trim());
  const copy = async (what: string, text: string) => { setCopied((await copyText(text)) ? what : ""); setTimeout(() => setCopied(""), 1600); };
  const save = async () => { if (address.trim() !== bot.address) await send({ address: address.trim() }); };
  return (
    <ol class="gb-steps">
      <li>
        <label for="gb-address">The web address that leads to {bot.door} here. Grok Bot runs in the cloud and comes in through it. Nothing else of fridae is behind it.</label>
        <input class="field" id="gb-address" type="url" placeholder="https://" autocomplete="off" spellcheck={false} value={address} onInput={(e) => setAddress(e.currentTarget.value)} onBlur={() => void save()} />
      </li>
      <li>
        <span>Send your Bot this message. It adds fridae and makes the routine itself, and asks you for the key.</span>
        <div class="act">
          <a class="pill sm" id="gb-ask" role="button" aria-disabled={!good} href={good ? botLink(message) : undefined} onClick={() => void save()}>Open in Grok Bot</a>
          <button type="button" class="pill sm" id="gb-copy" disabled={!good} onClick={() => { void save(); void copy("ask", message); }}>{copied === "ask" ? "Copied" : "Copy the message"}</button>
          <button type="button" class="pill sm" id="gb-key" disabled={busy} title={bot.key ? "The key it has now stops working." : "Whoever has it can put chats to work here. Give it to your Bot only."}
            onClick={async () => { const r = await send({ new_key: true }); if (r.key) await copy("key", r.key); }}>{copied === "key" ? "Copied" : bot.key ? "Copy a new key" : "Copy the key"}</button>
        </div>
      </li>
      <li>
        <label for="gb-hook">Open the routine it made and copy its webhook here.</label>
        <div class="gb-two">
          <input class="field" id="gb-hook" type="url" placeholder="Webhook URL" autocomplete="off" spellcheck={false} value={hook} onInput={(e) => setHook(e.currentTarget.value)} />
          <input class="field" id="gb-hook-key" type="password" aria-label="Webhook key" placeholder={bot.hook_key ? "Key saved" : "Webhook key"} autocomplete="new-password" value={hookKey} onInput={(e) => setHookKey(e.currentTarget.value)} />
          <button type="button" class="pill sm" id="gb-connect" disabled={busy || !hook.trim() || !(hookKey.trim() || bot.hook_key)}
            onClick={async () => { const r = await send({ hook: hook.trim(), ...(hookKey.trim() ? { hook_key: hookKey.trim() } : {}), test: true }); if (r.ok) setHookKey(""); }}>Connect</button>
        </div>
      </li>
    </ol>
  );
}
