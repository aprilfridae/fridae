/* What waits for the user on a project, as one box at the end of its Lead's chat (with no Lead, the chat it came
   from: ui/src/chat/chatStore.ts placeWaiting): finished work to Approve or Ask for changes on, and to-dos only the
   user can do. Something answered stays as one line until the next refresh; with nothing left the box goes. Past
   the first few (what stops the run comes first) the rest wait behind one button, so the chat is not buried. */
import { useEffect, useRef, useState } from "preact/hooks";
import { useStore } from "../store";
import { things } from "./model";
import { ItemsBox } from "./ItemsBox";
import { H } from "../chat/host";

const FEW = 3;

export function Waiting({ path }: { path: string }) {
  const r = useStore((s) => s.review[path]), done = useStore((s) => s.reviewDone), jump = useStore((s) => s.reviewJump);
  const box = useRef<HTMLElement>(null);
  const [flash, setFlash] = useState(""), [all, setAll] = useState(false);
  const list = things(path, r, done);

  /* sent here (the sidebar's count, a line in a chat): to the thing asked for, or the first, marked for a moment */
  useEffect(() => {
    if (!jump || jump.path !== path) return;
    const t = (jump.id && list.find((x) => x.id === jump.id)) || list.find((x) => x.media.length) || list[0];
    if (!t) return;
    if (list.indexOf(t) >= FEW) setAll(true);
    setFlash(t.key);
    const go = setTimeout(() => {
      const el = box.current && box.current.querySelector(".rv-card.flash");
      if (el) el.scrollIntoView({ block: "nearest" });
    }, 60);
    const off = setTimeout(() => setFlash(""), 1400);
    return () => { clearTimeout(go); clearTimeout(off); };
  }, [jump && jump.n]);

  if (!list.length) return null;
  const left = list.filter((t) => t.said === null).length, shown = all ? list : list.slice(0, FEW), more = list.length - shown.length;
  return (
    <section class="waiting" ref={box} aria-label="Waiting for you">
      <h3>{left ? "Waiting for you" + (left > 1 ? " · " + left : "") : "Answered"}</h3>
      <ItemsBox things={shown} flash={flash} onAnswered={(id, said) => H.reviewAnswered(id, said)} />
      {more > 0 && <button class="linkish waiting-more" onClick={() => setAll(true)}>Show {more} more</button>}
      {all && list.length > FEW && <button class="linkish waiting-more" onClick={() => setAll(false)}>Show fewer</button>}
    </section>
  );
}
