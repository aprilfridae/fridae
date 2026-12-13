import type { ComponentChildren } from "preact";
import { Grow } from "../ui/MorphPane";
import { Chevron } from "../ui/icons";

// Keep the plan's switch independent from the disclosure button. Expanding
// a row must never change its schedule.
export function AgentWorkRow(p: {
  title: string;
  icon: ComponentChildren;
  hint: string;
  open: boolean;
  toggle: () => void;
  control?: ComponentChildren;
  children: ComponentChildren;
}) {
  return (
    <article class={"aw-item" + (p.open ? " open" : "")}>
      <div class="aw-head">
        <button type="button" class="aw-row" onClick={p.toggle} aria-expanded={p.open}>
          <span class="aw-icon" aria-hidden="true">{p.icon}</span>
          <span class="aw-copy"><strong>{p.title}</strong><small>{p.hint}</small></span>
          {Chevron}
        </button>
        {p.control}
      </div>
      <div inert={!p.open}>
        <Grow open={p.open}>{p.open && <div class="aw-detail">{p.children}</div>}</Grow>
      </div>
    </article>
  );
}
