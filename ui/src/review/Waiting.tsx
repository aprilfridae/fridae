/* Waiting-for-you review box shown at the end of a Lead's (or source) chat. */
import { useEffect, useRef, useState } from "preact/hooks";
import { useStore } from "../store";
import { things } from "./model";
import { ItemsBox } from "./Card";
import { H } from "../chat/host";

const FEW = 3;

export function Waiting({ path }: { path: string }) {
  const r = useStore((s) => s.review[path]), done = useStore((s) => s.reviewDone), jump = useStore((s) => s.reviewJump);
  const box = useRef<HTMLElement>(null);
  const [flash, setFlash] = useState(""), [all, setAll] = useState(false);
  // placeWaiting keeps the row mounted until its exit finishes.
  const current = things(path, r, done), previous = useRef(current);
  if (current.length) previous.current = current;
  const list = previous.current;

  useEffect(() => {
    if (!jump || jump.path !== path) return;
    const t = (jump.id && list.find((x) => x.id === jump.id)) || list.find((x) => x.media.length) || list[0];
    if (!t) return;
    if (list.indexOf(t) >= FEW) setAll(true);
    setFlash(t.key);
    const go = setTimeout(() => box.current?.querySelector(".rv-card.flash")?.scrollIntoView({ block: "nearest" }), 60);
    const off = setTimeout(() => setFlash(""), 1400);
    return () => { clearTimeout(go); clearTimeout(off); };
  }, [jump?.n]);

  if (!list.length) return null;
  const left = list.filter((t) => t.said === null).length, shown = all ? list : list.slice(0, FEW), more = list.length - shown.length;
  return (
    <section class="waiting" inert={!current.length} ref={box} aria-label="Waiting for you">
      <h3>{left ? "Waiting for you" + (left > 1 ? " · " + left : "") : "Answered"}</h3>
      <ItemsBox things={shown} flash={flash} onAnswered={(id, said) => H.reviewAnswered(id, said)} />
      {more > 0 && <button class="linkish waiting-more" onClick={() => setAll(true)}>Show {more} more</button>}
      {all && list.length > FEW && <button class="linkish waiting-more" onClick={() => setAll(false)}>Show fewer</button>}
    </section>
  );
}
