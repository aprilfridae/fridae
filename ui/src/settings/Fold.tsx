import type { ComponentChildren } from "preact";
import { Chevron } from "../ui/icons";

// Native disclosures keep edited forms mounted. Search can open the exact
// ancestor chain before focusing the requested setting.
export function Fold({ id, title, hint, cls, onOpenChange, children }: {
  id?: string; cls?: string; title: ComponentChildren; hint?: ComponentChildren; onOpenChange?: (open: boolean) => void; children: ComponentChildren;
}) {
  return <details id={id} class={"sf-fold" + (cls ? " " + cls : "")} onToggle={onOpenChange && (e => onOpenChange(e.currentTarget.open))}>
    <summary><span>{title}</span>{hint && <small>{hint}</small>}{Chevron}</summary>
    <div class="sf-fold-in">{children}</div>
  </details>;
}
