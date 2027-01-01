import { openView } from "../computer/state";
import { useRef, useState } from "preact/hooks";
import { H } from "./host";
import { fresh, useChatStatusTick, type Part } from "./chatStore";
import type { ComponentChildren } from "preact";
import { CardFold, CardWaits } from "./CardFold";
import "./cards.css";
import { quiet, valOf } from "../util";

type Opt = { label: string; description?: string };

/** `chat`: the one that asks. `p`: its pane, where it is shown in that; elsewhere `foot` says who asks. `by`: another way the answer goes. */
export function Question({ pt, p, chat = p?.id, foot, by, waiting }: { waiting: boolean; pt: Part; p?: any; chat?: string; foot?: string; by?: (body: Record<string, unknown>) => Promise<any> }) {
  const [busy, setBusy] = useState(false), [err, setErr] = useState(""), [again, setAgain] = useState(false), [text, setText] = useState("");
  const box = useRef<HTMLInputElement>(null);
  useChatStatusTick(p);
  const open = pt.state === "open" || (again && pt.state === "skipped");

  const send = async (body: Record<string, unknown>) => {
    if (busy) return;
    setBusy(true); setErr("");
    const r = await (by ? by(body) : quiet("/api/chat/answer", { chat, card: pt.qid, ...body }));
    setBusy(false);
    if (!r?.ok) { setErr(r?.error || "Your answer didn't reach the app. Try again."); return; }
    setAgain(false); setText("");
  };

  const face = waiting ? "wait" : open ? "open" : "done";
  const fold = (content: ComponentChildren) => <CardFold face={face} arrive={fresh(pt.born)}>{content}</CardFold>;
  if (waiting) return fold(<CardWaits title={pt.question} />);

  if (!open) {
    if (pt.state === "skipped") {
      const idle = !p?.busy;
      return fold(
        <div class="q-done" role="note">
          <span>Skipped · <b>{pt.question}</b></span>
          <button class="linkish" disabled={!idle} title={idle ? "Answer it now. Your answer goes as a new message." : "You can answer once this chat has finished its turn."}
            onClick={() => { setAgain(true); setErr(""); }}>Answer now</button>
        </div>
      );
    }
    return fold(
      <div class="q-done" role="note" title={pt.question}>
        <span>{pt.inChat ? <>Answered in the chat · <b>{pt.question}</b></> : <>{pt.by || "You"} answered: <b>{pt.answer}</b></>}</span>
      </div>
    );
  }

  const opts: Opt[] = pt.options || [], hid = "q-h-" + pt.id;
  return fold(
    <div class="ask q-card" role="group" aria-labelledby={hid}>
      <h4 id={hid}>{pt.question}</h4>
      {pt.why && <p class="why">{pt.why}</p>}
      <div class="q-body">
        <div class="q-opts">
          {opts.map((o, i) => (
            <button type="button" class="q-opt" disabled={busy} title={o.description || undefined} onClick={() => send({ choice: o.label, text: text.trim() || undefined })}>
              <b><span class="q-l">{o.label}</span>{i === 0 && !pt.plain && <span class="pickd">My pick</span>}</b>
              {o.description && <small>{o.description}</small>}
            </button>
          ))}
        </div>
        {pt.other && (
          <form class="q-other" onSubmit={(e) => { e.preventDefault(); const t = text.trim(); t ? send({ text: t }) : box.current?.focus(); }}>
            <input ref={box} type="text" maxLength={4000} placeholder="Or say it your way…" aria-label="Your own answer" value={text}
              onInput={(e) => setText(valOf(e))} disabled={busy} />
            <button class="pill sm" type="submit" disabled={busy || !text.trim()}>Send</button>
          </form>
        )}
      </div>
      {err && <p class="q-err" role="alert">{err}</p>}
      {(pt.hand || !pt.plain || pt.state !== "open") && <div class="q-foot">
        {/* (something to do on a Bot's screen: the way there) */}
        {pt.hand && chat ? <button type="button" class="linkish" onClick={() => openView(chat)}>Open its screen</button> : <span>{foot || (pt.plain ? "" : H.aiName(H.chatAi(p)) + " asks one question at a time")}</span>}
        {pt.state === "open"
          ? !pt.plain && <button type="button" class="linkish" disabled={busy} title="It carries on with its best judgement and says what it assumed" onClick={() => send({ skip: true })}>Not right now</button>
          : <button type="button" class="linkish" disabled={busy} onClick={() => setAgain(false)}>Keep it skipped</button>}
      </div>}
    </div>
  );
}
