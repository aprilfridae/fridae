/* At the right of the bar over the chat: that the chat waits for the user. It is seen wherever the conversation is
   scrolled to, and goes to the question when pressed. How long a chat has been working is on its row in the sidebar. */
import { useEffect, useState } from "preact/hooks";
import { frontCard, useChatStatusTick } from "./chatStore";
import { revealRow } from "./Timeline";

const LEAVE_MS = 160, MAIN = "scroll", TITLE = "This chat is waiting for your answer. Go to it";

export function RunState({ p }: { p: any }) {
  useChatStatusTick(p);
  const card = p ? frontCard(p) : null, on = !!card;
  const [was, setWas] = useState(false);
  useEffect(() => {
    if (on) { setWas(true); return; }
    const t = setTimeout(() => setWas(false), LEAVE_MS);
    return () => clearTimeout(t);
  }, [on, p]);
  if (!on && !was) return null;
  return (
    <button type="button" class={"pill run-state" + (on ? "" : " leaving")} title={TITLE} aria-label={TITLE} disabled={!on} onClick={() => { if (card?.row) revealRow(MAIN, card.row); }}>
      <span class="rs-dot" aria-hidden="true" /><span>Needs you</span>
    </button>
  );
}
