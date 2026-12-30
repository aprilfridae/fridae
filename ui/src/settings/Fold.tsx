import type { ComponentChildren } from "preact";
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { Chevron } from "../ui/icons";
import { listen } from "../util";

// Smoothly collapsible disclosure that keeps edited forms mounted inside .wg-grow.
// Settings search dispatches `sf-open` to expand ancestor folds before focusing a target.
// `still`: there is nothing in it now, so it folds away and stays shut.
export function Fold({ id, title, hint, cls, still, onOpenChange, children }: {
  id?: string; cls?: string; title: ComponentChildren; hint?: ComponentChildren; still?: boolean; onOpenChange?: (open: boolean) => void; children: ComponentChildren;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const toggle = (next: boolean) => {
    setOpen((cur) => {
      if (cur !== next) onOpenChange?.(next);
      return next;
    });
  };
  // (before the page says it is there: a link to a section in here opens it at once)
  useLayoutEffect(() => {
    const el = ref.current;
    if (still) toggle(false);
    if (!el || still) return;
    return listen(el, "sf-open", () => toggle(true));
  }, [onOpenChange, still]);
  return (
    <div id={id} ref={ref} class={"sf-fold" + (open ? " open" : "") + (cls ? " " + cls : "")} data-open={open ? "true" : undefined}>
      <button type="button" class="sf-fold-head" aria-expanded={open} disabled={still} onClick={() => toggle(!open)}>
        <span>{title}</span>{hint && <small>{hint}</small>}{Chevron}
      </button>
      <div class={"wg-grow sf-fold-grow" + (open ? " open" : "")} {...({ inert: !open } as any)}>
        <div class="wg-grow-in">
          <div class="sf-fold-in">{children}</div>
        </div>
      </div>
    </div>
  );
}
