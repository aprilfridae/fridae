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
