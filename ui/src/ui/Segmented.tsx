/* A few choices side by side, one of them on: backed by the shared sliding-highlight SlideTabs component. */
import type { ComponentChildren } from "preact";
import { SlideTabs } from "./SlideTabs";

type Option<T> = { value: T; label: ComponentChildren; say?: string; data?: Record<string, string> };
type Props<T> = {
  id?: string; cls?: string; label?: string; labelledBy?: string; busy?: boolean; disabled?: boolean;
  options: Option<T>[]; value: T | null; onPick(value: T): void;
  pressed?: boolean;   /* kept for caller compatibility; SlideTabs uses role="tab" + aria-selected */
};

export function Segmented<T>(p: Props<T>) {
  const curIdx = p.value === null ? -1 : p.options.findIndex((o) => o.value === p.value);
  return (
    <SlideTabs<string>
      id={p.id}
      cls={"compact" + (p.cls ? " " + p.cls : "")}
      label={p.label}
      labelledBy={p.labelledBy}
      busy={p.busy}
      disabled={p.disabled}
      value={curIdx >= 0 ? String(curIdx) : null}
      onChange={(k) => {
        const opt = p.options[Number(k)];
        if (opt) p.onPick(opt.value);
      }}
      items={p.options.map((o, i) => ({
        id: String(i),
        label: o.label,
        say: o.say,
        data: o.data,
      }))}
    />
  );
}
