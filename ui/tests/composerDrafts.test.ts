import { test } from "node:test";
import assert from "node:assert/strict";
import { ComposerDrafts } from "../src/chat/composerDrafts.ts";

function box() {
  return {
    value: "", selectionStart: 0, selectionEnd: 0,
    setSelectionRange(s: number, e: number) { this.selectionStart = s; this.selectionEnd = e; },
  } as HTMLTextAreaElement;
}

test("ordinary Chat and each server-qualified agent thread retain their own text, caret and uploads", () => {
  const tabs = new ComposerDrafts<{ progress: number }>();
  const first = box();
  const unmount = tabs.mount("", first);
  first.value = "my project";
  first.setSelectionRange(3, 9);
  const upload = { progress: 0 };
  tabs.current.pending.push(upload);
  unmount();
  const a = box();
  const close = tabs.mount("studio~chat1", a);
  assert.equal(a.value, "");
  assert.deepEqual(tabs.current.pending, []);
  a.value = "my agent";
  upload.progress = 100;
  close();
  const other = box();
  tabs.mount("laptop~chat1", other);
  assert.equal(other.value, "");
  const main = box();
  tabs.mount("", main);
  assert.equal(main.value, "my project");
  assert.equal(main.selectionStart, 3);
  assert.equal(main.selectionEnd, 9);
  assert.deepEqual(tabs.current.pending, [{progress: 100}]);
  const back = box();
  tabs.mount("studio~chat1", back);
  assert.equal(back.value, "my agent");
  assert.deepEqual(tabs.current.pending, []);
});

test("a late cleanup from another root cannot disconnect the visible composer", () => {
  const tabs = new ComposerDrafts<string>();
  const main = box();
  const closeMain = tabs.mount("", main);
  const a = box();
  const closeA = tabs.mount("agent-a", a);
  tabs.current.pending.push("file");
  closeMain();
  assert.equal(tabs.box, a);
  assert.equal(tabs.key, "agent-a");
  closeA();
  assert.equal(tabs.box, null);
  tabs.mount("", box());
  assert.deepEqual(tabs.current.pending, []);
});

test("one box moves between chats: each finds its own draft again, and the others are the ones waiting", () => {
  let told = 0;
  const tabs = new ComposerDrafts<string>(() => { told++; });
  const b = box();
  tabs.mount("a", b);
  b.value = "for a"; b.setSelectionRange(2, 4);
  tabs.current.pending.push("a.png");
  assert.equal(tabs.open("a"), false);
  assert.equal(tabs.open("b"), true);
  assert.equal(b.value, "");
  assert.deepEqual(tabs.current.pending, []);
  assert.deepEqual(tabs.waiting(), ["a"]);
  b.value = "for b";
  tabs.open("a");
  assert.equal(b.value, "for a");
  assert.equal(b.selectionStart, 2);
  assert.deepEqual(tabs.current.pending, ["a.png"]);
  assert.deepEqual(tabs.waiting(), ["b"]);
  assert.ok(told >= 3);
});

test("a file alone is a draft, and blank text is not", () => {
  const tabs = new ComposerDrafts<string>(), b = box();
  tabs.mount("a", b);
  tabs.current.pending.push("a.png");
  tabs.open("b");
  b.value = "  \n";
  tabs.open("c");
  assert.deepEqual(tabs.waiting(), ["a"]);
});

test("a new chat's draft goes on under its id, and never over one that is already there", () => {
  const tabs = new ComposerDrafts<string>(), b = box();
  tabs.mount("new:/p", b);
  b.value = "first words"; tabs.current.pending.push("x.txt");
  tabs.open("c1");
  tabs.move("new:/p", "c1");
  assert.equal(b.value, "first words");
  assert.deepEqual(tabs.current.pending, ["x.txt"]);
  assert.deepEqual(tabs.waiting(), []);
  tabs.open("c2"); b.value = "mine";
  tabs.move("c1", "c2");
  assert.equal(b.value, "mine");
  assert.deepEqual(tabs.waiting(), ["c1"]);
  tabs.move("c2", "c3");
  assert.equal(b.value, "");
  assert.deepEqual(tabs.waiting().sort(), ["c1", "c3"]);
});

test("a sent draft is cleared where it was typed, not where the user is by then", () => {
  const tabs = new ComposerDrafts<string>(), b = box();
  tabs.mount("a", b); b.value = "sent";
  tabs.open("b"); b.value = "still typing";
  tabs.clear("a");
  assert.equal(b.value, "still typing");
  assert.deepEqual(tabs.waiting(), []);
  tabs.clear("b");
  assert.equal(b.value, "");
});

test("the text of every draft is kept for the next start, with its caret", () => {
  const tabs = new ComposerDrafts<string>(), b = box();
  tabs.mount("a", b); b.value = "one"; b.setSelectionRange(1, 1);
  tabs.open("b"); b.value = "two"; b.setSelectionRange(3, 3);
  const kept = tabs.texts();
  assert.deepEqual(kept, { a: { v: "one", s: 1, e: 1 }, b: { v: "two", s: 3, e: 3 } });
  const next = new ComposerDrafts<string>(), nb = box();
  next.restore(kept);
  assert.deepEqual(next.waiting(), ["a", "b"]);
  next.mount("a", nb);
  assert.equal(nb.value, "one");
  assert.equal(nb.selectionStart, 1);
});

test("a draft sent in another window goes, unless it was changed here", () => {
  const d = new ComposerDrafts<any>(), b = box();
  d.restore({ a: { v: "one", s: 0, e: 0 }, b: { v: "two", s: 0, e: 0 } });
  d.mount("b", b);
  b.value = "two and more";
  d.clearIf("a", "one"); d.clearIf("b", "two");
  assert.deepEqual(d.waiting(), []);
  assert.equal(b.value, "two and more");
});

test("a file belongs to the draft it was added to while another chat is in front", () => {
  const d = new ComposerDrafts<any>(), file = { name: null };
  d.mount("a", box());
  d.current.pending.push(file);
  d.open("b");
  assert.ok(d.has(file));
  d.open("a");
  assert.deepEqual(d.current.pending, [file]);
  d.open("b");
  d.take(file);
  assert.ok(!d.has(file));
  assert.deepEqual(d.waiting(), []);
});

test("what could not be sent goes back to its own chat, but not over newer words", () => {
  const d = new ComposerDrafts<any>(), b = box();
  d.mount("b", b);
  assert.equal(d.putBack("a", "hello", ["f"]), true);
  assert.deepEqual(d.waiting(), ["a"]);
  assert.equal(d.putBack("a", "older"), false);
  d.open("a");
  assert.equal(b.value, "hello");
  assert.deepEqual(d.current.pending, ["f"]);
});

test("the message under a side question is what is kept", () => {
  const d = new ComposerDrafts<any>(), b = box();
  d.mount("a", b);
  b.value = "why?";
  d.setAside("a", "my long message");
  assert.equal(d.texts().a.v, "my long message");
  d.setAside("a", ""); d.putBack("a", "my long message", [], true);
  assert.equal(b.value, "my long message");
});
