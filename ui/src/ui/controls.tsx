/* Shared settings/list controls: DotRow, ListRow, Press, More, and Field. */
import type { ComponentChildren, Ref } from "preact";
import { useState } from "preact/hooks";
import { api } from "../api";

export function CopyBtn({ text, label = "Copy", disabled }: { text: string; label?: string; disabled?: boolean }) {
  const [copied, setCopied] = useState("");
  const copy = async () => {
    let ok = false;
    try {
      if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
        await navigator.clipboard.writeText(text);
        ok = true;
      }
    } catch {}
    if (!ok) {
      try {
        const ta = document.createElement("textarea");
        ta.value = text;
        ta.setAttribute("readonly", "");
        ta.style.cssText = "position:fixed;left:-9999px;top:0;opacity:0;";
        document.body.appendChild(ta);
        ta.select();
        ok = document.execCommand("copy");
        document.body.removeChild(ta);
      } catch {}
    }
    if (!ok) {
      try { ok = !!(await api("/api/copy", { text })).ok; } catch {}
    }
    setCopied(ok ? "Copied" : "Could not copy");
    setTimeout(() => setCopied(""), 1500);
  };
  return <button type="button" class="pill sm" disabled={disabled} onClick={copy}>{copied || label}</button>;
}

export function DotRow(p: { dot?: string; name: ComponentChildren; children?: ComponentChildren; tag?: "div" | "li"; ai?: string }) {
  const Tag = (p.tag || "div") as any;
  return <Tag class="c-row" data-ai={p.ai}><span class={"dot" + (p.dot ? " " + p.dot : "")}></span><div><b>{p.name}</b>{p.children}</div></Tag>;
}

export function ListRow(p: { name: ComponentChildren; line: ComponentChildren; cls?: string; children?: ComponentChildren }) {
  return <div class={"g-row" + (p.cls ? " " + p.cls : "")}><b>{p.name}</b><small>{p.line}</small>{p.children}</div>;
}

export function Press(p: { cls?: string; id?: string; title?: string; say?: string; disabled?: boolean; hidden?: boolean; pressed?: boolean; style?: string; onPress(): unknown; children: ComponentChildren }) {
  const [busy, setBusy] = useState(false);
  const press = async () => { setBusy(true); try { await p.onPress(); } finally { setBusy(false); } };
  return <button class={p.cls || "pill sm"} id={p.id} title={p.title} aria-label={p.say} aria-pressed={p.pressed === undefined ? undefined : p.pressed ? "true" : "false"} style={p.style} hidden={p.hidden} disabled={busy || p.disabled} onClick={press}>{p.children}</button>;
}

export function More(p: { children: ComponentChildren; word?: string; id?: string; hidden?: boolean; cls?: string }) {
  return <details class={"moreinfo" + (p.cls ? " " + p.cls : "")} id={p.id} hidden={p.hidden}><summary>{p.word || "More"}</summary>{typeof p.children === "string" ? <p>{p.children}</p> : p.children}</details>;
}

export function Field(p: {
  id?: string; type?: string; placeholder?: string; label?: string; value?: string; maxlength?: number; spellcheck?: boolean;
  onInput?(value: string): void; onEnter?(): void; inputRef?: Ref<HTMLInputElement>; children?: ComponentChildren;
}) {
  return (
    <div class="keyrow">
      <input type={(p.type || "text") as any} id={p.id} ref={p.inputRef} value={p.value} maxlength={p.maxlength} placeholder={p.placeholder} autocomplete="off" spellcheck={p.spellcheck === undefined ? false : undefined} aria-label={p.label}
        onInput={p.onInput && ((e) => p.onInput!((e.target as HTMLInputElement).value))}
        onKeyDown={p.onEnter && ((e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); p.onEnter!(); } })} />
      {p.children}
    </div>
  );
}
