/* What a Bot's jobs ask the user, over its jobs: one card at a time, with the job's name. It is the card of the job's own
   chat (Question, AppCard, SecretCard) and goes to that chat, so an answer from either place is the same answer. */
import { useMemo, useState } from "preact/hooks";
import { host } from "../host";
import { AppCard } from "../chat/AppCard";
import { CardFold } from "../chat/CardFold";
import type { Part } from "../chat/chatStore";
import { Question } from "../chat/Question";
import { SecretCard } from "../chat/SecretCard";
import { SignInCard } from "../chat/SignInCard";
import { useStore } from "../store";
import { AiLogo, AI_NAME } from "../ui/AiLogo";
import { Chevron } from "../ui/icons";
import { useExits } from "../ui/useExits";
import { askManager, asksDue, frontAsk, managerByChat, managers, type Ask } from "./model";
import "./manager.css";

function Card({ a, bot, n, of, next }: { a: Ask; /** the Bot that shows it */ bot: string; n: number; of: number; next: () => void }) {
  const ai = useStore((s) => s.chats.find((c) => c.id === a.chat)?.ai || "");
  const pt = useMemo(() => ({ id: 0, k: a.kind, v: 0, born: 0, state: "open", ...a, ...(a.kind === "question" ? { qid: a.card } : { title: a.name }) }) as Part, [a.card]);
  // (a job on another computer: this page need not know that one, the Bot's computer does)
  const by = a.far ? (body: Record<string, unknown>) => askManager(bot, { action: "answer", job: a.job, card: a.card, ...body }) : undefined;
  return (
    <>
      <div class="mg-ask-head">
        <button type="button" class="mg-ask-job" disabled={!a.chat} title={`Open the chat of ${a.title}`} onClick={() => host.openChatById(a.chat)}>
          {ai && <span class="mg-ai" title={AI_NAME[ai] || ai}><AiLogo ai={ai} size={14} /></span>}
          <b>{a.title}</b><span>{a.kind === "allow" ? "needs your yes" : a.private?.site ? "needs you to sign in" : a.kind === "secret" ? "needs a secret" : "asks you"}</span>
        </button>
        {of > 1 && <button type="button" class="mg-ask-next" title="Show the next one. This one stays open." onClick={next}>{n} of {of}{Chevron}</button>}
      </div>
      {a.kind === "allow" ? <AppCard pt={pt} chat={a.chat} by={by} waiting={false} /> : a.private?.site ? <SignInCard pt={pt} chat={a.chat} by={by} waiting={false} /> : a.kind === "secret" ? <SecretCard pt={pt} chat={a.chat} by={by} waiting={false} /> : <Question pt={pt} chat={a.chat} foot="Your answer goes straight to this job" by={by} waiting={false} />}
    </>
  );
}

export function Asks({ chat }: { chat: string }) {
  const m = managerByChat(managers.use(), chat), [was, setWas] = useState("");
  const due = m ? asksDue(m) : [], front = frontAsk(due, was), at = front ? due.indexOf(front) : 0;
  // (the one in front stays there while others come: noted as it is drawn, and drawn again only when it changed)
  if (front && front.card !== was) setWas(front.card);
  const shown = useExits(front ? [front] : [], () => "asks", () => true);
  return (
    <>
      {shown.map(({ item: a, enter, onExit }) => (
        <section key={chat} class="mg-asks" aria-label="What the jobs ask you">
          <CardFold face={a.card} arrive={enter} onExit={onExit}>
            <Card key={a.card} a={a} bot={m?.key || ""} n={at + 1} of={due.length} next={() => setWas(due[(at + 1) % due.length].card)} />
          </CardFold>
        </section>
      ))}
    </>
  );
}
