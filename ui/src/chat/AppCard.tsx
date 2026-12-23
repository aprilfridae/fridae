import { CardFold, CardWaits } from "./CardFold";
import { api } from "../api";
import { H } from "./host";
import { fresh, partChanged, type Part, type Row } from "./chatStore";
import { OUTCOME } from "./appTools";
import { quiet } from "../util";

export function AppCard({ pt, row, p, waiting }: { waiting: boolean; pt: Part; row: Row; p: any }) {
  const done = pt.said || pt.shut;
  const answer = async (allow: boolean) => {
    if (pt.sent) return;
    pt.sent = true; partChanged(row, pt);
    const r = await quiet("/api/app-card", { agent: p.id, card: pt.card, answer: allow ? "allow" : "decline" });
    if (!r) { pt.sent = false; partChanged(row, pt); H.say("Your answer didn't reach the app. Try again."); }
  };
  return (
    <CardFold face={done ? "done" : waiting ? "wait" : "open"} arrive={fresh(pt.born)}>
      {done ? <span class="tag appcard-done">{pt.title + " · " + (OUTCOME[pt.said] || "closed")}</span>
        : waiting ? <CardWaits title={pt.title} />
        : <div class="ask appcard" role="group" aria-label={pt.title}>
            <h4>{pt.title}</h4>
            <p>{pt.text}</p>
            <div class="act">
              <button class="pill main" disabled={pt.sent} onClick={() => answer(true)}>{pt.allow}</button>
              <button class="pill" disabled={pt.sent} onClick={() => answer(false)}>Don't</button>
            </div>
          </div>}
    </CardFold>
  );
}
