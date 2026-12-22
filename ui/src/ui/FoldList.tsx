/* A list that shows its first rows, and a line under it that opens the rest in place: it grows up to a few rows' height
   and then scrolls as one, with no box or scrollbar of its own, and an edge it carries on past fades softly. `k` names
   what it lists: another list starts folded, also when it was open before. `flow` is what narrows it down, such as the
   words in a search: it stays open for that and shows its first rows. A row is a keyed `li`, so only new ones rise in. */
import type { ComponentChildren } from "preact";
import { useCallback, useLayoutEffect, useRef, useState } from "preact/hooks";
import { foldHeight, morphHeight } from "./MorphPane";

const FIRST = 2, DRAWN = 80, NEAR = 800; // rows shown while folded; rows drawn when it opens; more are added this many px before the end comes into view

export function FoldList<T>({ k, flow, items, cls, row, end, onKeyDown }: {
  k: string; flow?: string; items: T[]; cls?: string; row(item: T, i: number): ComponentChildren;
  end?: ComponentChildren; onKeyDown?(e: KeyboardEvent): void;
}) {
  /* `folding` keeps the extra rows on the list while it glides shut, then they go. */
  const folded = { k, more: false, folding: false, drawn: DRAWN };
  const [state, setState] = useState(folded), now = state.k === k ? state : folded, { more, folding } = now, open = more || folding;
  const list = useRef<HTMLUListElement>(null), from = useRef(0);
  useLayoutEffect(() => { setState((s) => (s.k === k ? s : folded)); }, [k]);
  useLayoutEffect(() => { if (list.current) list.current.scrollTop = 0; }, [flow]);
  /* (data-up / data-down; Preact leaves those attributes alone) */
  const edges = useCallback(() => {
    const l = list.current;
    if (!l) return;
    const open = l.classList.contains("open");
    const flag = (name: "up" | "down", on: boolean) => { if (on) l.dataset[name] = ""; else delete l.dataset[name]; };
    flag("up", open && l.scrollTop > 1);
    flag("down", open && l.scrollTop + l.clientHeight < l.scrollHeight - 1);
  }, []);
  // a window resized, zoomed or narrowed changes what the list carries on past
  const sized = useRef<ResizeObserver | null>(null);
  const listRef = useCallback((el: HTMLUListElement | null) => {
    list.current = el;
    sized.current?.disconnect();
    sized.current = el && typeof ResizeObserver === "function" ? new ResizeObserver(edges) : null;
    if (el) sized.current?.observe(el);
  }, [edges]);
  useLayoutEffect(() => {
    const l = list.current, was = from.current;
    from.current = 0;
    if (!l) return;
    if (was) morphHeight(l, was);
    else if (!open) { l.style.height = ""; l.classList.remove("is-morphing"); }
    edges();
  }, [more, folding, items]);
  const openMore = () => {
    const l = list.current;
    if (l) {
      from.current = l.offsetHeight;
      // opened, it never stands shorter than its first rows did (two long notes can be taller than the cap)
      if (!open) l.style.setProperty("--mem-folded", l.offsetHeight + "px");
    }
    setState({ ...now, more: true, folding: false });
  };
  const foldMore = () => {
    const l = list.current, last = l?.children[FIRST - 1] as HTMLElement | undefined;
    if (!l || !last) { setState(folded); return; }
    // back to the first rows: the list goes to its top at once (a smooth scroll from deep down outlasts the glide and
    // ends in a jump), then its height glides down to where they end
    setState({ ...now, more: false, folding: true });
    l.scrollTop = 0;
    foldHeight(l, last.offsetTop + last.offsetHeight, () => setState((s) => (s.k === k && s.folding ? folded : s)));
  };
  const scrolled = () => {
    edges();
    const l = list.current;
    if (l && more && now.drawn < items.length && l.scrollTop + l.clientHeight > l.scrollHeight - NEAR) setState({ ...now, drawn: now.drawn * 2 });
  };
  return <>
    <ul class={"mem-list" + (cls ? " " + cls : "") + (open ? " open" : "")} ref={listRef} onScroll={scrolled} onTransitionEnd={edges} onKeyDown={onKeyDown}>
      {items.slice(0, open ? now.drawn : FIRST).map((item, i) => row(item, i < FIRST ? i : i - FIRST))}
    </ul>
    {(items.length > FIRST || end) && (
      <div class="mem-more">
        {items.length > FIRST && <button type="button" class="linkish mem-more-btn" aria-expanded={more ? "true" : "false"} onClick={more ? foldMore : openMore}>
          {more ? "Show fewer" : `Show ${(items.length - FIRST).toLocaleString("en-US")} more`}
        </button>}
        {end}
      </div>
    )}
  </>;
}
