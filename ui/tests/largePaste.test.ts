import { test } from "node:test";
import assert from "node:assert/strict";
import {
  MESSAGE_LIMIT_CHARS,
  PASTE_ATTACH_BYTES,
  PASTED_TEXT_TYPE,
  codePointCount,
  isInlinePasteShortcut,
  isSideChatDraft,
  pastedTextFile,
  pastedTextName,
  pastedTextNotice,
  planTextPaste,
  utf8ByteLength,
} from "../src/chat/largePaste.ts";

test("short pastes stay inline in the composer", () => {
  assert.deepEqual(planTextPaste({ text: "hello", currentValue: "draft ", selectionStart: 6, selectionEnd: 6 }), { attach: false });
  assert.deepEqual(planTextPaste({ text: "", currentValue: "draft", selectionStart: 5, selectionEnd: 5 }), { attach: false });
});

test("a paste of 32 KiB or more becomes a .txt attachment, counting UTF-8 bytes", () => {
  const justUnder = "a".repeat(PASTE_ATTACH_BYTES - 1);
  const exact = "a".repeat(PASTE_ATTACH_BYTES);
  const over = "a".repeat(PASTE_ATTACH_BYTES + 1);
  assert.equal(utf8ByteLength(justUnder), PASTE_ATTACH_BYTES - 1);
  assert.deepEqual(planTextPaste({ text: justUnder }), { attach: false });
  assert.deepEqual(planTextPaste({ text: exact }), { attach: true, reason: "large" });
  assert.deepEqual(planTextPaste({ text: over }), { attach: true, reason: "large" });
  // 16,384 two-byte characters are 32,768 bytes even though there are fewer code points.
  const wide = "é".repeat(PASTE_ATTACH_BYTES / 2);
  assert.equal(utf8ByteLength(wide), PASTE_ATTACH_BYTES);
  assert.deepEqual(planTextPaste({ text: wide }), { attach: true, reason: "large" });
  assert.deepEqual(planTextPaste({ text: "é".repeat(PASTE_ATTACH_BYTES / 2 - 1) }), { attach: false });
});

test("a paste that would exceed the 120,000-character message limit attaches instead", () => {
  const nearLimit = "x".repeat(MESSAGE_LIMIT_CHARS - 5);
  // Replacing the selected 5 characters with 5 keeps the message exactly at the limit.
  assert.deepEqual(planTextPaste({ text: "12345", currentValue: nearLimit, selectionStart: 0, selectionEnd: 5 }), { attach: false });
  // Pasting one more character after the draft would be 120,001.
  assert.deepEqual(planTextPaste({ text: "123456", currentValue: nearLimit, selectionEnd: nearLimit.length }), { attach: true, reason: "limit" });
  // Exact limit is allowed, and replacing a selection only counts the resulting text.
  const exact = "x".repeat(MESSAGE_LIMIT_CHARS - 5);
  assert.deepEqual(planTextPaste({ text: "1234567890", currentValue: exact, selectionStart: 2, selectionEnd: 7 }), { attach: false });
  assert.deepEqual(planTextPaste({ text: "12345678901", currentValue: exact, selectionStart: 2, selectionEnd: 7 }), { attach: true, reason: "limit" });
});

test("message length counts code points like the server, not UTF-16 units", () => {
  assert.equal(codePointCount("a😀b"), 3);
  assert.equal(codePointCount("😀".repeat(60000)), 60000);
  const current = "😀".repeat(59999) + "a".repeat(60000); // 119,999 code points, 179,998 JS units
  assert.equal(current.length, 179_998);
  assert.deepEqual(planTextPaste({ text: "x", currentValue: current, selectionEnd: current.length }), { attach: false });
  assert.deepEqual(planTextPaste({ text: "xy", currentValue: current, selectionEnd: current.length }), { attach: true, reason: "limit" });
});

test("reply quotes count toward the outgoing message limit", () => {
  const current = "x".repeat(MESSAGE_LIMIT_CHARS - 10);
  assert.deepEqual(planTextPaste({ text: "1234567890", currentValue: current, selectionEnd: current.length }), { attach: false });
  assert.deepEqual(planTextPaste({ text: "1234567890", currentValue: current, selectionEnd: current.length, extraChars: 20 }), { attach: true, reason: "limit" });
});

test("Ctrl/Cmd+Shift+V and side chats always keep the paste inline", () => {
  const huge = "x".repeat(PASTE_ATTACH_BYTES * 2);
  assert.deepEqual(planTextPaste({ text: huge, inlineOverride: true }), { attach: false });
  assert.deepEqual(planTextPaste({ text: huge, sideChat: true }), { attach: false });
  const almostFull = "x".repeat(MESSAGE_LIMIT_CHARS);
  assert.deepEqual(planTextPaste({ text: "y", currentValue: almostFull, selectionEnd: almostFull.length, inlineOverride: true }), { attach: false });
  assert.deepEqual(planTextPaste({ text: "y", currentValue: almostFull, selectionEnd: almostFull.length, sideChat: true }), { attach: false });
});

test("the inline paste shortcut is detected across Ctrl and Cmd without Alt", () => {
  assert.equal(isInlinePasteShortcut({ key: "v", ctrlKey: true, shiftKey: true }), true);
  assert.equal(isInlinePasteShortcut({ key: "V", metaKey: true, shiftKey: true }), true);
  assert.equal(isInlinePasteShortcut({ code: "KeyV", ctrlKey: true, shiftKey: true }), true);
  assert.equal(isInlinePasteShortcut({ key: "v", ctrlKey: true, shiftKey: true, altKey: true }), false);
  assert.equal(isInlinePasteShortcut({ key: "v", ctrlKey: true, shiftKey: false }), false);
  assert.equal(isInlinePasteShortcut({ key: "v", shiftKey: true }), false);
});

test("side chat drafts are detected both opened and as a /btw command", () => {
  assert.equal(isSideChatDraft("anything", true), true);
  assert.equal(isSideChatDraft("/btw a question", false), true);
  assert.equal(isSideChatDraft("  /btw", false), true);
  assert.equal(isSideChatDraft("/btwish", false), false);
  assert.equal(isSideChatDraft("ordinary draft", false), false);
});

test("pasted text files keep the exact text, use .txt names and stay unique per draft", async () => {
  assert.equal(pastedTextName(), "pasted-text.txt");
  assert.equal(pastedTextName(["pasted-text.txt"]), "pasted-text-2.txt");
  assert.equal(pastedTextName(["pasted-text.txt", "PASTED-TEXT-2.TXT"]), "pasted-text-3.txt");
  assert.equal(pastedTextName(["other.pdf", "pasted-text-3.txt"]), "pasted-text.txt");

  const raw = "  line one\r\nline two\n" + "😀".repeat(10) + "\n";
  const file = pastedTextFile(raw, []);
  assert.equal(file.name, "pasted-text.txt");
  assert.equal(file.type, PASTED_TEXT_TYPE);
  assert.equal(file.size, utf8ByteLength(raw));
  assert.equal(await file.text(), raw);
  const second = pastedTextFile(raw, [file.name]);
  assert.equal(second.name, "pasted-text-2.txt");
});

test("the notice names the attached file and the inline shortcut", () => {
  const reason = "large" as const;
  assert.match(pastedTextNotice("pasted-text.txt", reason, false), /pasted-text\.txt/);
  assert.match(pastedTextNotice("pasted-text.txt", reason, false), /Ctrl\+Shift\+V/);
  assert.match(pastedTextNotice("pasted-text-2.txt", "limit", true), /pasted-text-2\.txt/);
  assert.match(pastedTextNotice("pasted-text-2.txt", "limit", true), /⌘⇧V/);
  assert.match(pastedTextNotice("pasted-text-2.txt", "limit", false), /message limit/);
});
