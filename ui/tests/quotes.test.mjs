import { test } from "node:test";
import assert from "node:assert/strict";
import {
  addQuote,
  clearQuotes,
  formatQuotesForMessage,
  quotesOf,
  removeQuote,
  restoreQuotes,
  setQuoteChatKey,
  setQuoteComment,
} from "../src/chat/quotes.ts";

test("quotes attach per chat, dedupe identical text, and keep the newest eight", () => {
  const key = "chat-quotes-a";
  const first = addQuote("  The selected text  ", "turn-1", key);
  assert.equal(first.text, "The selected text");
  assert.equal(first.rowKey, "turn-1");
  assert.equal(first.comment, "");
  const again = addQuote("The selected text", "turn-2", key);
  assert.equal(again.id, first.id);
  assert.equal(quotesOf(key).length, 1);
  assert.equal(quotesOf(key)[0].rowKey, "turn-2");
  assert.equal(quotesOf("chat-quotes-b").length, 0);
  for (let i = 0; i < 10; i++) addQuote("Quote " + i, undefined, key);
  const all = quotesOf(key);
  assert.equal(all.length, 8);
  assert.equal(all[0].text, "Quote 2");
  assert.equal(all[7].text, "Quote 9");
});

test("quote text is capped and empty selections are ignored", () => {
  const key = "chat-quotes-cap";
  const long = addQuote("x".repeat(4500), undefined, key);
  assert.equal(long.text.length, 4000);
  addQuote("   ", undefined, key);
  addQuote("\n\t ", "row", key);
  assert.equal(quotesOf(key).length, 1);
});

test("comments edit and clear, and quotes remove", () => {
  const key = "chat-quotes-c";
  const q1 = addQuote("First passage", undefined, key);
  const q2 = addQuote("Second passage", undefined, key);
  setQuoteComment(q1.id, "  Why did we choose this approach?  ", key);
  assert.equal(quotesOf(key)[0].comment, "Why did we choose this approach?");
  setQuoteComment(q2.id, "A note", key);
  assert.equal(quotesOf(key)[1].comment, "A note");
  setQuoteComment(q1.id, "", key);
  assert.equal(quotesOf(key)[0].comment, "");
  removeQuote(q1.id, key);
  assert.deepEqual(quotesOf(key).map((q) => q.id), [q2.id]);
});

test("formatQuotesForMessage builds blockquotes, comments and the body", () => {
  const quotes = [
    { id: "1", text: "The selected text from the reply", comment: "Why did we choose this approach?" },
    { id: "2", text: "line one\nline two", comment: "" },
  ];
  assert.equal(
    formatQuotesForMessage(quotes, "Main message here"),
    "> The selected text from the reply\n\nComment: Why did we choose this approach?\n\n> line one\n> line two\n\nMain message here",
  );
  assert.equal(formatQuotesForMessage([{ id: "1", text: "Just a quote", comment: "" }], ""), "> Just a quote");
  assert.equal(formatQuotesForMessage([{ id: "1", text: "a\n\nb", comment: "c" }], ""), "> a\n>\n> b\n\nComment: c");
  assert.equal(formatQuotesForMessage([], "  Only the body  "), "Only the body");
  assert.equal(formatQuotesForMessage([], "   "), "");
});

test("clear returns removed quotes and restore puts them back in front", () => {
  const key = "chat-quotes-d";
  const a = addQuote("Passage A", "row-a", key);
  setQuoteComment(a.id, "note", key);
  addQuote("Passage B", "row-b", key);
  const removed = clearQuotes(key);
  assert.equal(removed.length, 2);
  assert.equal(quotesOf(key).length, 0);
  const later = addQuote("Passage C", undefined, key);
  restoreQuotes(removed, key);
  assert.deepEqual(quotesOf(key).map((q) => q.text), ["Passage A", "Passage B", "Passage C"]);
  assert.equal(quotesOf(key)[0].comment, "note");
  assert.equal(quotesOf(key)[0].rowKey, "row-a");
  assert.equal(quotesOf(key)[2].id, later.id);
  restoreQuotes(removed, key);
  assert.equal(quotesOf(key).length, 3);
});

test("the default key follows the visible chat and falls back to draft", () => {
  let current = null;
  setQuoteChatKey(() => current);
  const draft = addQuote("Draft quote");
  assert.equal(quotesOf("draft").length, 1);
  assert.equal(quotesOf("chat-1").length, 0);
  current = "chat-1";
  const chat = addQuote("Chat quote");
  assert.equal(quotesOf("chat-1").length, 1);
  assert.equal(quotesOf("chat-1")[0].id, chat.id);
  assert.equal(quotesOf("draft").length, 1);
  removeQuote(draft.id, "draft");
  assert.equal(quotesOf("draft").length, 0);
  setQuoteChatKey(() => null);
});
