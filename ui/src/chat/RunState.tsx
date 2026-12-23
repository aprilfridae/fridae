/* At the right of the bar over the chat: how long the chat has been working, or that it waits for the user. It is seen
   wherever the conversation is scrolled to, and goes to what it is about when pressed. */
import { useEffect, useState } from "preact/hooks";
import { frontCard, tlOf, toLatest, useChatStatusTick } from "./chatStore";
import { followScrollBottom, revealRow } from "./Timeline";
import { Stars, useTook } from "./Twinkle";

const LEAVE_MS = 160, MAIN = "scroll";

export function RunState({ p }: { p: any }) {
  useChatStatusTick(p);
  const card = p ? frontCard(p) : null, busy = !!p?.busy, on = !!card || busy;
  const clock = useTook(busy && !card, p?.since || 0);
  const [was, setWas] = useState<"" | "run" | "ask">("");
  useEffect(() => {
    if (on) { setWas(card ? "ask" : "run"); return; }
    const t = setTimeout(() => setWas(""), LEAVE_MS);
    return () => clearTimeout(t);
  }, [on, !!card, p]);
  const kind = card ? "ask" : busy ? "run" : was;
  if (!kind) return null;
  const go = () => {
    if (card?.row) revealRow(MAIN, card.row);
    else if (p) { toLatest(tlOf(p)); followScrollBottom(document.getElementById(MAIN)); }
  };
  const title = kind === "ask" ? "This chat is waiting for your answer. Go to it" : clock ? `Working for ${clock}. Go to the latest` : "Working. Go to the latest";
  return (
    <button type="button" class={"run-state rs-" + kind + (on ? "" : " leaving")} title={title} aria-label={title} disabled={!on} onClick={go}>
      {kind === "ask" ? <span class="rs-dot" aria-hidden="true" /> : <Stars variant="mini" size={16} run={on} />}
      <span class="rs-w">{kind === "ask" ? "Needs you" : "Working"}</span>
      {kind === "run" && clock && <span class="rs-t">{clock}</span>}
    </button>
  );
}
