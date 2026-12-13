import type { ComponentChildren } from "preact";
import { useRef } from "preact/hooks";

const SearchIcon = <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><circle cx="7" cy="7" r="4.6" /><path d="M10.5 10.5 14 14" /></svg>;

type Props = {
  id?: string; label: string; placeholder?: string; clearLabel?: string;
  inputRef?: { current: HTMLInputElement | null };
  value: string; onValue(value: string): void; onKeyDown?(event: KeyboardEvent): void;
  children?: ComponentChildren;
};

// Keep toolbar actions outside the input and keep focus in the field after clearing it.
export function SearchBar(p: Props) {
  const local = useRef<HTMLInputElement>(null);
  const input = p.inputRef || local;
  const keyDown = (event: KeyboardEvent) => {
    p.onKeyDown?.(event);
    if (event.key === "Escape" && p.value && !event.isComposing && !event.defaultPrevented && !event.cancelBubble) {
      event.preventDefault();
      event.stopPropagation();
      p.onValue("");
    }
  };
  return <div class="sb-bar">
    <div class="sb-search" onClick={e => { if (!(e.target as Element).closest("button")) input.current?.focus(); }}>
      <span class="sb-search-ico">{SearchIcon}</span>
      <input ref={input} id={p.id} type="text" aria-label={p.label} placeholder={p.placeholder || "Search"}
        value={p.value} autoComplete="off" spellcheck={false}
        onInput={e => p.onValue(e.currentTarget.value)} onKeyDown={keyDown} />
      {p.value && <button type="button" class="sb-search-clear" title={p.clearLabel || "Clear search"}
        aria-label={p.clearLabel || "Clear search"} onClick={() => { p.onValue(""); input.current?.focus(); }}>×</button>}
    </div>
    {p.children}
  </div>;
}
