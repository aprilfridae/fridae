import { api } from "../api";
import { H } from "./host";
import { fresh, partChanged, type Part, type Row } from "./chatStore";
import { OUTCOME } from "./appTools";

export function AppCard({ pt, row, p }: { pt: Part; row: Row; p: any }) {
  if (pt.said || pt.shut) return <span class={"tag appcard-done" + (fresh(pt.born) ? " enter" : "")}>{pt.title + " · " + (OUTCOME[pt.said] || "closed")}</span>;
  const answer = async (allow: boolean) => {
    if (pt.sent) return;
    pt.sent = true; partChanged(row, pt);
    const r = await api("/api/app-card", { agent: p.id, card: pt.card, answer: allow ? "allow" : "decline" }).catch(() => null);
    if (!r) { pt.sent = false; partChanged(row, pt); H.say("Your answer didn't reach the app. Try again."); }
  };
  return (
    <div class={"ask appcard" + (fresh(pt.born) ? " enter" : "")} role="group" aria-label={pt.title}>
      <h4>{pt.title}</h4>
      <p>{pt.text}</p>
      <div class="act">
        <button class="pill main" disabled={pt.sent} onClick={() => answer(true)}>{pt.allow}</button>
        <button class="pill" disabled={pt.sent} onClick={() => answer(false)}>Don't</button>
      </div>
    </div>
  );
}
