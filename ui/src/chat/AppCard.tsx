import { useState } from "preact/hooks";
import { CardFold, CardWaits } from "./CardFold";
import { H } from "./host";
import { fresh, type Part } from "./chatStore";
import { OUTCOME } from "./appTools";
import { quiet } from "../util";

/** `chat`: the one whose card it is, which need not be the one it is shown in. */
export function AppCard({ pt, chat, waiting }: { waiting: boolean; pt: Part; chat: string }) {
  const done = pt.said || pt.shut, [sent, setSent] = useState(!!pt.sent);
  const answer = async (allow: boolean) => {
    if (pt.sent) return;
    setSent(pt.sent = true);
    const r = await quiet("/api/app-card", { agent: chat, card: pt.card, answer: allow ? "allow" : "decline" });
    if (!r) { setSent(pt.sent = false); H.say("Your answer didn't reach the app. Try again."); }
  };
  return (
    <CardFold face={done ? "done" : waiting ? "wait" : "open"} arrive={fresh(pt.born)}>
      {done ? <span class="tag appcard-done">{pt.title + " · " + (OUTCOME[pt.said] || "closed")}</span>
        : waiting ? <CardWaits title={pt.title} />
        : <div class="ask appcard" role="group" aria-label={pt.title}>
            <h4>{pt.title}</h4>
            <p>{pt.text}</p>
            <div class="act">
              <button class="pill main" disabled={sent} onClick={() => answer(true)}>{pt.allow}</button>
              <button class="pill" disabled={sent} onClick={() => answer(false)}>Don't</button>
            </div>
          </div>}
    </CardFold>
  );
}
