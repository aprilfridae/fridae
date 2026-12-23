import { clamp } from "../util";
/* Long composer pastes: text pasted into the message box is attached as a .txt file when it is at least
   32 KiB, or when inserting it would take the outgoing message past the app's 120,000-character message
   limit (the same ceiling as chat_relay::check_msg_len and app_mcp's MAX_MESSAGE). Ctrl/Cmd+Shift+V always
   keeps the paste inline. Kept free of UI imports so the rules can be unit tested. */

export const PASTE_ATTACH_BYTES = 32 * 1024;
export const MESSAGE_LIMIT_CHARS = 120_000;
export const PASTED_TEXT_TYPE = "text/plain;charset=utf-8";

export type PasteReason = "large" | "limit";
export type PastePlan = { attach: false } | { attach: true; reason: PasteReason };

export type TextPasteInput = {
  text: string;
  currentValue?: string;
  selectionStart?: number;
  selectionEnd?: number;
  /** True when the paste came from Ctrl/Cmd+Shift+V, which keeps even huge text in the box. */
  inlineOverride?: boolean;
  /** Side questions (`/btw`) have no attachments, so their box always pastes inline. */
  sideChat?: boolean;
  /** Characters the outgoing message adds around the box text, such as formatted reply quotes. */
  extraChars?: number;
};

/** Counts Unicode code points, matching the Rust `chars().count()` used by the message limit check. */
export function codePointCount(text: string): number {
  let count = 0;
  for (let i = 0; i < text.length; i++) {
    count++;
    const code = text.charCodeAt(i);
    if (code >= 0xd800 && code <= 0xdbff && i + 1 < text.length) {
      const next = text.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) i++;
    }
  }
  return count;
}

/** UTF-8 byte length: the size the attached .txt file will have. */
export function utf8ByteLength(text: string): number {
  return new TextEncoder().encode(text).length;
}

export function isInlinePasteShortcut(e: {
  key?: string;
  code?: string;
  ctrlKey?: boolean;
  metaKey?: boolean;
  shiftKey?: boolean;
  altKey?: boolean;
}): boolean {
  const keyV = e.key === "v" || e.key === "V" || e.code === "KeyV";
  return keyV && !!(e.ctrlKey || e.metaKey) && !!e.shiftKey && !e.altKey;
}

/** Whether this draft belongs to a side question (`/btw`) rather than the main composer. */
export function isSideChatDraft(value: string, btwOpen: boolean): boolean {
  return !!btwOpen || /^\/btw(?:\s|$)/i.test(String(value || "").trimStart());
}

/** Decides whether pasted text stays in the box or becomes an attached .txt file. */
export function planTextPaste(input: TextPasteInput): PastePlan {
  const text = String(input.text ?? "");
  if (!text || input.inlineOverride || input.sideChat) return { attach: false };
  if (utf8ByteLength(text) >= PASTE_ATTACH_BYTES) return { attach: true, reason: "large" };
  const value = String(input.currentValue ?? "");
  const rawStart = input.selectionStart ?? value.length;
  const rawEnd = input.selectionEnd ?? rawStart;
  const start = clamp(Math.min(rawStart, rawEnd), 0, value.length);
  const end = clamp(Math.max(rawStart, rawEnd), start, value.length);
  const next = value.slice(0, start) + text + value.slice(end);
  const extra = Math.max(0, input.extraChars ?? 0);
  if (codePointCount(next) + extra > MESSAGE_LIMIT_CHARS) return { attach: true, reason: "limit" };
  return { attach: false };
}

/** A unique, readable .txt name for a pasted draft; later pastes are numbered. */
export function pastedTextName(used: Iterable<string> = []): string {
  const taken = new Set<string>();
  for (const name of used) taken.add(String(name || "").toLowerCase());
  if (!taken.has("pasted-text.txt")) return "pasted-text.txt";
  for (let n = 2; ; n++) {
    const name = `pasted-text-${n}.txt`;
    if (!taken.has(name)) return name;
  }
}

export function pastedTextFile(text: string, used?: Iterable<string>, name?: string): File {
  return new File([text], name || pastedTextName(used), { type: PASTED_TEXT_TYPE });
}

export function pastedTextNotice(name: string, reason: PasteReason, mac = false): string {
  const shortcut = mac ? "⌘⇧V" : "Ctrl+Shift+V";
  return reason === "limit"
    ? `That would go over the message limit, so it was attached as ${name}. ${shortcut} pastes it inline.`
    : `Long text attached as ${name}. ${shortcut} pastes it inline.`;
}
