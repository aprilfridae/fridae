import { useState } from "preact/hooks";
import { canvasLinks, grokAgent, questionSteps, replyText } from "./grok";
import "./grok.css";

export function Pages({ text, open }: { text: string; open: (url: string) => void }) {
  return <>{canvasLinks(text).map(({ title, url }) =>
    <div class="ask q-card grok-card grok-page" key={url}>
      <div><h4>{title}</h4><span class="why">Page · Browser sign-in</span></div>
      <button type="button" class="pill" onClick={() => open(url)}>Open Page ↗</button>
    </div>)}</>;
}

type Props = {
  card: any; text: string;
  send?: (answer: string) => Promise<boolean>;
  open: (url: string) => void;
};

/** This is a normal message, never an approval or a Grok form submission. */
export function GrokCard({ card, text, send, open }: Props) {
  const steps = questionSteps(card);
  const [picks, pick] = useState<number[][]>(() => steps.map(() => []));
  const [custom, write] = useState<string[]>(() => steps.map(() => ""));
  const [busy, sending] = useState(false), [error, failed] = useState(false);
  const [reply, sent] = useState(card.reply || "");
  const answer = replyText(steps, picks, custom);
  const link = grokAgent(card.agent) && <button type="button" class="linkish" onClick={() => open("grokbot://app/v1/agent?id=" + card.agent)}>Open in Grok Bot ↗</button>;
  if (!steps.length || !send || !grokAgent(card.agent) || card.state || reply) return (
    <div class="ask q-card grok-card">
      <div class="grok-copy">{reply ? "Sent to chat · " + reply : text}</div>
      {link}
    </div>
  );
  async function submit() {
    if (!answer || busy || !send) return;
    sending(true);
    failed(false);
    try {
      if (await send(answer)) {
        card.reply = answer;
        sent(answer);
      } else failed(true);
    } catch { failed(true); }
    finally { sending(false); }
  }
  return <div class="ask q-card grok-card">
    {typeof card.title === "string" && <h4>{card.title}</h4>}
    <div class="q-body">{steps.map((s, i) =>
      <div class="grok-step" key={i} role="group" aria-label={s.prompt}>
        <h4>{s.prompt}</h4>
        {s.multi && <div class="why">Choose one or more</div>}
        <div class="q-opts">{s.options.map((label, n) => {
          const on = picks[i].includes(n);
          return <button type="button" class="q-opt" key={n} aria-pressed={on} disabled={busy} onClick={() => {
            pick(picks.map((a, j) => i !== j ? a : on ? a.filter(k => k !== n) : s.multi ? [...a, n] : [n]));
            if (!s.multi) write(custom.map((v, j) => i === j ? "" : v));
          }}><b>{label}</b>{on && <span aria-hidden="true">✓</span>}</button>;
        })}</div>
        {s.custom && <div class="q-other"><input disabled={busy} placeholder="Write your own answer…" aria-label={"Custom answer for " + s.prompt} value={custom[i]} maxLength={2000}
          onInput={e => {
            write(custom.map((v, j) => i === j ? e.currentTarget.value : v));
            if (!s.multi) pick(picks.map((a, j) => i === j ? [] : a));
          }} /></div>}
      </div>)}</div>
    <div class="grok-actions">{link}<button type="button" class="pill main" disabled={!answer || busy} onClick={submit}>{busy ? "Sending…" : "Reply in chat"}</button></div>
    <div class="why" role="status">{error ? "Couldn’t confirm delivery. Check the chat before retrying." : "Sends a text message. The original question may stay open in Grok Bot."}</div>
  </div>;
}

/** Old placeholders have no entry IDs. Show the recent list explicitly rather
 * than guessing which historical message a card belongs to. */
export function RecentCards({ load, open }: { load: () => Promise<any>; open: Props["open"] }) {
  const [busy, loading] = useState(false), [result, show] = useState<any>(null);
  async function toggle() {
    if (result) { show(null); return; }
    loading(true);
    try { show(await load() || {}); }
    catch { show({}); }
    finally { loading(false); }
  }
  return <div>
    <button type="button" class="pill" onClick={toggle} aria-expanded={!!result} disabled={busy}>
      {busy ? "Loading…" : result ? "Hide recent cards" : "Show recent Grok cards"}
    </button>
    {result && <div role="status">
      {grokAgent(result.agent) && <button type="button" class="linkish" onClick={() => open("grokbot://app/v1/agent?id=" + result.agent)}>Open in Grok Bot ↗</button>}
      {!result.ok ? <p>Recent cards are unavailable. Check your Grok Bot connection.</p>
        : result.cards?.length ? <><p>Recent cards from this Bot, newest first</p>
          {result.cards.map((e, i) => <GrokCard key={i} card={e.grok} text={e.text} open={open} />)}</>
        : <p>No cards in the last 30 entries.</p>}
    </div>}
  </div>;
}
