/* Settings, Tools, Bots: bots that live with another service and use fridae by a private link of their own: ChatGPT dots, and any
   other that can open a link. What each has to be told, step by step, and which steps are done. */
import { useEffect, useState } from "preact/hooks";
import { copyText } from "../util";
import { DotRow } from "../ui/controls";
import { AiLogo } from "../ui/AiLogo";
import { stroke } from "../ui/icons";
import { openPage } from "../chat/appTools";
import { askBots, kindOf, linkOf, serviceSays, type Bots, type Service } from "./bots";
import "./bot.css";

const Done = stroke(14, 14, 1.8, <path d="M2.5 7.5l3 3 6-7" />, "gb-done");
const Link = stroke(16, 16, 1.5, <><path d="M6.8 9.2a2.6 2.6 0 0 0 3.7 0l2.2-2.2a2.6 2.6 0 0 0-3.7-3.7l-.9.9" /><path d="M9.2 6.8a2.6 2.6 0 0 0-3.7 0L3.3 9a2.6 2.6 0 0 0 3.7 3.7l.9-.9" /></>);
export const OtherMark = ({ kind, size = 16 }: { kind: string; size?: number }) => kind === "dots" ? <AiLogo ai="chatgpt" size={size} /> : <span class="gb-mark" style={{ width: size + "px", height: size + "px" }} aria-hidden="true">{Link}</span>;

type To = (x: Record<string, unknown>) => Promise<any>;

export function OtherBots({ b }: { b: Bots }) {
  const mine = b.services.filter((s) => s.kind === "dots" || s.kind === "other");
  /* the keys made on this page, by service: they are shown once, so a link can only be copied while the page is open */
  const [keys, setKeys] = useState<Record<string, string>>({}), [name, setName] = useState<string | null>(null), [busy, setBusy] = useState(false), [error, setError] = useState("");
  const send: To = async (body) => {
    setBusy(true); setError("");
    const r = await askBots(body);
    setBusy(false);
    if (!r.ok) setError(r.error || "That did not work.");
    const id = r.service || body.service;
    if (r.key && id) setKeys((k) => ({ ...k, [id as string]: r.key }));
    return r;
  };
  const free = (base: string) => { for (let n = 1; ; n++) { const x = n > 1 ? `${base} ${n}` : base; if (!b.services.some((s) => s.name.toLowerCase() === x.toLowerCase())) return x; } };
  const add = async (kind: string, called: string) => { const r = await send({ add: { kind, name: called } }); if (r.ok) setName(null); };
  return <div class="gb-all gb-others" id="bots-other">
    <div class="gb-may">
      <div class="gb-what"><span>Dots and other bots</span><small>A ChatGPT dot can run your projects like Grok Bot does. So can any other bot that opens links.</small></div>
      <div class="gb-adds">
        <button type="button" class="pill sm" id="gb-add-dots" disabled={busy} onClick={() => void add("dots", free("ChatGPT dot"))}>Add a dot</button>
        <button type="button" class="pill sm" id="gb-add-other" aria-expanded={name !== null} onClick={() => setName(name === null ? "" : null)}>{name === null ? "Add another" : "Cancel"}</button>
      </div>
    </div>
    <div class={"wg-grow gb-grow" + (name !== null ? " open" : "")} inert={name === null}><div class="wg-grow-in"><form class="gb-form gb-named" onSubmit={(e) => { e.preventDefault(); if (name?.trim()) void add("other", name.trim()); }}>
      <label class="wide"><span>What is it called?</span><input class="field" maxLength={40} autocomplete="off" placeholder="Claude Duet" value={name || ""} onInput={(e) => setName(e.currentTarget.value)} /></label>
      <button type="submit" class="pill sm" disabled={busy || !name?.trim()}>Add</button>
    </form></div></div>
    {error && <div class="notice coffee-inline" role="alert">{error}</div>}
    {mine.length > 0 && <div class="sg-list gb-services">{mine.map((s) => <One key={s.id} s={s} b={b} busy={busy} secret={keys[s.id] || ""} send={send} />)}</div>}
  </div>;
}

function One({ s, b, busy, secret, send }: { s: Service; b: Bots; busy: boolean; secret: string; send: To }) {
  const [open, setOpen] = useState(false), now = Date.now() / 1000, says = serviceSays(s, now), to: To = (x) => send({ service: s.id, ...x });
  const show = open || !s.ready;
  /* its link is shown once: one that never came needs a new link when this page was closed since */
  const lost = !secret && !s.ready && !s.tools && !!b.address;
  return <DotRow dot={says.dot} name={<span class="gb-name"><OtherMark kind={s.kind} />{s.name}</span>}>
    <small role="status">{lost ? "It never connected. Its link is only shown when it is made, so make a new one." : says.text}</small>
    {s.ready && <div class="act"><button type="button" class="pill sm" aria-expanded={open} onClick={() => setOpen(!open)}>{open ? "Close" : "More"}</button></div>}
    <div class={"wg-grow gb-grow" + (show ? " open" : "")} inert={!show}><div class="wg-grow-in">
      {!lost && <Steps s={s} b={b} busy={busy} secret={secret} to={to} send={send} />}
      <div class={"act" + (lost ? "" : " gb-end")}>
        {(lost || (s.kind === "other" && !secret && !s.ready)) && <button type="button" class="pill sm" disabled={busy} onClick={() => void to({ new_key: true })}>Make a new link</button>}
        {s.ready && <button type="button" class="pill sm" disabled={busy} onClick={() => void to({ test: true })}>Send it a test</button>}
        <button type="button" class="pill sm" disabled={busy} title="Its link stops working, and your own AIs go on in the projects it had." onClick={() => void to({ forget: true })}>Disconnect</button>
      </div>
    </div></div>
  </DotRow>;
}

function Steps({ s, b, busy, secret, to, send }: { s: Service; b: Bots; busy: boolean; secret: string; to: To; send: To }) {
  const kind = kindOf(s.kind), link = secret && b.address ? linkOf(b.address, secret) : "";
  const [copied, setCopied] = useState(""), [address, setAddress] = useState(b.address), [hook, setHook] = useState(s.hook), [hookKey, setHookKey] = useState("");
  useEffect(() => { setAddress(b.address); }, [b.address]);
  useEffect(() => { setHook(s.hook); }, [s.hook]);
  const copy = async (what: string, text: string) => { setCopied((await copyText(text)) ? what : ""); setTimeout(() => setCopied(""), 1600); };
  /* (a web address is asked for once, by whichever bot is first to need one) */
  if (!b.address) return <form class="gb-form gb-named" onSubmit={(e) => { e.preventDefault(); void send({ address: address.trim() }); }}>
    <label class="wide"><span>It comes in by a web address of yours that leads to {b.door} on this computer. Nothing else of fridae is behind it.</span>
      <input class="field" type="url" placeholder="https://" autocomplete="off" spellcheck={false} value={address} onInput={(e) => setAddress(e.currentTarget.value)} /></label>
    <button type="submit" class="pill sm" disabled={busy || !/^https:\/\/\S+\.\S+/.test(address.trim())}>Save</button>
  </form>;
  /* (what a dot is told second has no link in it, so it can still be copied after the page was closed) */
  const steps = !!link || (s.kind === "dots" && !!s.tools), at = kind.steps.findIndex((st) => !st.done(s));
  if (!steps && !s.ready) return null;
  return <>
    {steps && <ol class="gb-steps">
      {kind.steps.map((st, i) => {
        const done = st.done(s);
        return <li key={i} class={done ? "done" : ""}>
          <i aria-label={done ? "Done" : undefined}>{done ? Done : i + 1}</i>
          <div><span>{st.say}</span>
            {st.copy && (link || st.copy === "message") && <div class="act">
              <button type="button" class={"pill sm" + (i === at ? " main" : "")} onClick={() => void copy(String(i), st.copy === "link" ? link + "/mcp" : kind.message(link))}>{copied === String(i) ? "Copied" : st.copy === "link" ? "Copy the link" : "Copy the message"}</button>
              {st.page && <button type="button" class="pill sm" onClick={() => openPage(st.page!.url)}>{st.page.name}</button>}
            </div>}
          </div>
        </li>;
      })}
    </ol>}
    {link && <p class="gb-note">Whoever has this link can put chats to work on this computer. Give it to {s.name} only.</p>}
    {!link && s.ready && <div class="act"><button type="button" class="pill sm" disabled={busy} title="The link it has now stops working." onClick={() => void to({ new_key: true })}>Make a new link</button></div>}
    {s.kind === "other" && <form class="gb-form gb-named" onSubmit={async (e) => { e.preventDefault(); const on = !!hook.trim(), r = await to({ hook: hook.trim(), ...(on && hookKey.trim() ? { hook_key: hookKey.trim() } : {}), ...(on ? { test: true } : {}) }); if (r.ok) setHookKey(""); }}>
      <label class="wide"><span>Can a webhook start it? Then it hears of a message at once.</span><input class="field" type="url" placeholder="Webhook address" autocomplete="off" spellcheck={false} value={hook} onInput={(e) => setHook(e.currentTarget.value)} /></label>
      <label><span>Its key</span><input class="field" type="password" placeholder={s.hook_key ? "Saved" : ""} autocomplete="new-password" value={hookKey} onInput={(e) => setHookKey(e.currentTarget.value)} /></label>
      <button type="submit" class="pill sm" disabled={busy || (hook.trim() ? !(hookKey.trim() || s.hook_key) : !s.hook)}>{!hook.trim() && s.hook ? "Take it out" : "Save"}</button>
    </form>}
  </>;
}
