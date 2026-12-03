/* An AI's question to the user (the toolbox's ask_user, app-rs/src/app_mcp/tools/ask.rs): one question as a compact card
   in its turn. The options are rows, the AI's pick first; "Or say it your way…" when the AI allows a typed answer; a
   quiet Not right now last. Every button sends a normal message as the user ("Answer: <label>", "Not right now:
   <question>") through POST /api/chat/answer, and the app folds the card to one line in its place: "You answered: …",
   "Answered in the chat" (the user typed instead), or "Skipped · Answer now" (re-opens it while the chat is idle).
   Only one card shows in a chat at a time (chatStore frontCard): an older one waits as a line. */
import { useRef, useState } from "preact/hooks";
import { api } from "../api";
import { H } from "./host";
import { fresh, useChatStatusTick, type Part, type Row } from "./chatStore";
import "./cards.css";

type Opt = { label: string; description?: string };

export function Question({ pt, p }: { pt: Part; row: Row; p: any }) {
  const [busy, setBusy] = useState(false), [err, setErr] = useState(""), [again, setAgain] = useState(false), [text, setText] = useState("");
  const box = useRef<HTMLInputElement>(null);
  useChatStatusTick(p);   /* Answer now waits for the chat to be idle */
  const en = fresh(pt.born) ? " enter" : "";
  const open = pt.state === "open" || (again && pt.state === "skipped");

  const send = async (body: Record<string, unknown>) => {
    if (busy) return;
    setBusy(true); setErr("");
    let r: any = null;
    try { r = await api("/api/chat/answer", { chat: p.id, card: pt.qid, ...body }); } catch (e) { r = null; }
    setBusy(false);
    if (!r || !r.ok) { setErr((r && r.error) || "Your answer didn't reach the app. Try again."); return; }
    setAgain(false); setText("");
  };
  const typed = () => {
    const t = text.trim();
    if (!t) { box.current?.focus(); return; }
    send({ text: t });
  };

  if (!open) {
    if (pt.state === "skipped") {
      const idle = !p.busy;
      return (
        <div class={"q-done" + en} role="note">
          <span>Skipped · <b>{pt.question}</b></span>
          <button class="linkish" disabled={!idle} title={idle ? "Answer it now. Your answer goes as a new message." : "You can answer once this chat has finished its turn."}
            onClick={() => { setAgain(true); setErr(""); }}>Answer now</button>
        </div>
      );
    }
    return (
      <div class={"q-done" + en} role="note" title={pt.question}>
        <span>{pt.inChat ? <>Answered in the chat · <b>{pt.question}</b></> : <>You answered: <b>{pt.answer}</b></>}</span>
      </div>
    );
  }

  const opts: Opt[] = pt.options || [];
  const hid = "q-h-" + pt.id;
  return (
    <div class={"ask q-card" + en} role="group" aria-labelledby={hid}>
      <h4 id={hid}>{pt.question}</h4>
      {pt.why && <p class="why">{pt.why}</p>}
      <div class="q-body">
        <div class="q-opts">
          {opts.map((o, i) => (
            <button type="button" class="q-opt" disabled={busy} title={o.description || undefined} onClick={() => send({ choice: o.label, text: text.trim() || undefined })}>
              <b><span class="q-l">{o.label}</span>{i === 0 && <span class="pickd">My pick</span>}</b>
              {o.description && <small>{o.description}</small>}
            </button>
          ))}
        </div>
        {pt.other && (
          <form class="q-other" onSubmit={(e) => { e.preventDefault(); typed(); }}>
            <input ref={box} type="text" maxLength={4000} placeholder="Or say it your way…" aria-label="Your own answer" value={text}
              onInput={(e) => setText((e.target as HTMLInputElement).value)} disabled={busy} />
            <button class="pill sm" type="submit" disabled={busy || !text.trim()}>Send</button>
          </form>
        )}
      </div>
      {err && <p class="q-err" role="alert">{err}</p>}
      <div class="q-foot">
        <span>{H.aiName(H.chatAi(p))} asks one question at a time</span>
        {pt.state === "open"
          ? <button type="button" class="linkish" disabled={busy} title="It carries on with its best judgement and says what it assumed" onClick={() => send({ skip: true })}>Not right now</button>
          : <button type="button" class="linkish" disabled={busy} onClick={() => setAgain(false)}>Keep it skipped</button>}
      </div>
    </div>
  );
}

/* a card that waits behind the newer one shown in the same chat */
export function CardWaits({ title }: { title: string }) {
  return <div class="q-wait" role="note"><span>Waiting its turn · <b>{title}</b></span></div>;
}
