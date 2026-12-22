/* Shared settings/list controls: DotRow, ListRow, Press, More, and Field. */
import type { ComponentChildren, Ref } from "preact";
import { useState } from "preact/hooks";
import { copyText } from "../util";

export function CopyBtn({ text, label = "Copy", disabled }: { text: string; label?: string; disabled?: boolean }) {
  const [copied, setCopied] = useState("");
  const copy = async () => {
    setCopied((await copyText(text)) ? "Copied" : "Could not copy");
    setTimeout(() => setCopied(""), 1500);
  };
  return <button type="button" class="pill sm" disabled={disabled} onClick={copy}>{copied || label}</button>;
}

export function DotRow(p: { dot?: string; name: ComponentChildren; children?: ComponentChildren; tag?: "div" | "li" }) {
  const Tag = (p.tag || "div") as any;
  return <Tag class="c-row"><span class={"dot" + (p.dot ? " " + p.dot : "")}></span><div><b>{p.name}</b>{p.children}</div></Tag>;
}

export function ListRow(p: { name: ComponentChildren; line: ComponentChildren; children?: ComponentChildren }) {
  return <div class="g-row"><b>{p.name}</b><small>{p.line}</small>{p.children}</div>;
}

export function Press(p: { cls?: string; id?: string; title?: string; say?: string; disabled?: boolean; onPress(): unknown; children: ComponentChildren }) {
  const [busy, setBusy] = useState(false);
  const press = async () => { setBusy(true); try { await p.onPress(); } finally { setBusy(false); } };
  return <button class={p.cls || "pill sm"} id={p.id} title={p.title} aria-label={p.say} disabled={busy || p.disabled} onClick={press}>{p.children}</button>;
}

export function More(p: { children: ComponentChildren; word?: string }) {
  return <details class="moreinfo"><summary>{p.word || "More"}</summary>{typeof p.children === "string" ? <p>{p.children}</p> : p.children}</details>;
}

export function Field(p: {
  id?: string; type?: string; placeholder?: string; label?: string; value?: string;
  onInput?(value: string): void; onEnter?(): void; inputRef?: Ref<HTMLInputElement>; children?: ComponentChildren;
}) {
  return (
    <div class="keyrow">
      <input type={(p.type || "text") as any} id={p.id} ref={p.inputRef} value={p.value} placeholder={p.placeholder} autocomplete="off" spellcheck={false} aria-label={p.label}
        onInput={p.onInput && ((e) => p.onInput!((e.target as HTMLInputElement).value))}
        onKeyDown={p.onEnter && ((e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); p.onEnter!(); } })} />
      {p.children}
    </div>
  );
}
