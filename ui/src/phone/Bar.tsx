/* The bar over every screen that is not a tab: back at its left, what this is, and at most one thing to press at its right. */
import type { ComponentChildren } from "preact";
import { BackIcon } from "./icons";
import { back } from "./nav";

export function Bar({ title, sub, right, onTitle, open, onBack, id }: {
  title?: ComponentChildren; sub?: ComponentChildren; right?: ComponentChildren; onTitle?: () => void; open?: boolean; onBack?: () => void; id?: string;
}) {
  const words = <><b>{title}</b>{sub && <small>{sub}</small>}</>;
  return (
    <header class="ph-bar">
      <button type="button" class="ph-ico ph-back" aria-label="Back" onClick={onBack || back}>{BackIcon}</button>
      {onTitle ? <button type="button" class="ph-title" id={id} aria-haspopup="dialog" aria-expanded={open} onClick={onTitle}>{words}</button> : <div class="ph-title" id={id}>{words}</div>}
      <span class="ph-right">{right}</span>
    </header>
  );
}
