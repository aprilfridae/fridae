import type { ComponentChildren } from "preact";
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { still } from "../util";

// `face`: which of its looks a card has (open, wait, done), or which card stands in this place.
// Keep only the previous face during a swap. Both faces lay out at the real
// column width, so wrapping, custom answers and media need no height estimates.
export function CardFold({ face, arrive, onExit, children }: { face: string; onExit?: (e: AnimationEvent) => void; arrive?: boolean; children: ComponentChildren }) {
  const box = useRef<HTMLDivElement>(null);
  const last = useRef({ face, children });
  const [settled, setSettled] = useState(face);
  const entering = useRef(arrive);
  const swapping = !onExit && settled !== face && !still();
  if (face !== settled) entering.current = false;
  if (!swapping) last.current = { face, children };

  useLayoutEffect(() => {
    if (!swapping) {
      if (face !== settled) setSettled(face);
      return;
    }
    const el = box.current!, old = el.firstElementChild!, next = el.lastElementChild!;
    const run = el.animate([
      { height: old.getBoundingClientRect().height + "px" },
      { height: next.getBoundingClientRect().height + "px" },
    ], { duration: 180, easing: "ease-in", fill: "both" });
    run.onfinish = () => setSettled(face);
    return () => run.cancel();
  }, [face, swapping]);

  return (
    <div inert={!!onExit} onAnimationEnd={onExit} class={"card-fold" + (onExit ? " leaving" : swapping ? " swapping" : entering.current ? " enter" : "")} ref={box}>
      {swapping && <div key={last.current.face} class="card-out" inert aria-hidden="true">{last.current.children}</div>}
      <div key={face} class={swapping ? "card-in" : ""}>{children}</div>
    </div>
  );
}

export function CardWaits({ title }: { title: string }) {
  return <div class="q-wait" role="note"><span>Waiting its turn · <b>{title}</b></span></div>;
}
