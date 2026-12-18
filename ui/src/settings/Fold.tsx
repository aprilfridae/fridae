import type { ComponentChildren } from "preact";
import { useEffect, useRef, useState } from "preact/hooks";
import { Chevron } from "../ui/icons";

// Smoothly collapsible disclosure that keeps edited forms mounted inside .wg-grow.
// Settings search dispatches `sf-open` to expand ancestor folds before focusing a target.
export function Fold({ id, title, hint, cls, onOpenChange, children }: {
  id?: string; cls?: string; title: ComponentChildren; hint?: ComponentChildren; onOpenChange?: (open: boolean) => void; children: ComponentChildren;
}) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const toggle = (next: boolean) => {
    setOpen((cur) => {
      if (cur !== next) onOpenChange?.(next);
      return next;
    });
  };
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const onReveal = () => toggle(true);
    el.addEventListener("sf-open", onReveal);
    return () => el.removeEventListener("sf-open", onReveal);
  }, [onOpenChange]);
  return (
    <div id={id} ref={ref} class={"sf-fold" + (open ? " open" : "") + (cls ? " " + cls : "")} data-open={open ? "true" : undefined}>
      <button type="button" class="sf-fold-head" aria-expanded={open ? "true" : "false"} onClick={() => toggle(!open)}>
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
