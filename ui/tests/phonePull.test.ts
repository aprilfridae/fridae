import { test } from "node:test";
import assert from "node:assert/strict";
import { h, render } from "preact";
import { phone } from "../src/phone/mode.ts";
import { usePull } from "../src/phone/touch.ts";

/** An element that hears what a finger does, and may have more to scroll. */
class El {
  hears: Record<string, (e: any) => void> = {}; parentElement = null; offsetHeight = 800;
  scrollHeight = 800; clientHeight = 800; scrollTop = 0;
  addEventListener(k: string, f: any) { this.hears[k] = f; }
  removeEventListener(k: string) { delete this.hears[k]; }
  closest() { return null; }
  matches() { return false; }
}
Object.assign(globalThis, { getComputedStyle: () => ({ overflowY: "auto" }) });
/* effects run at once: there is no screen to wait for */
Object.assign(globalThis, { requestAnimationFrame: (f: any) => setTimeout(f, 0), cancelAnimationFrame: clearTimeout });

async function pull(el: El, up: boolean, to: number, ms: number, second = false) {
  const said: { far: number; fold: boolean | null; pressed: boolean } = { far: 0, fold: null, pressed: true };
  const text: any = { nodeType: 3 }, root: any = { childNodes: [], nodeType: 1, ownerDocument: { createTextNode: () => text }, insertBefore() {}, namespaceURI: "http://www.w3.org/1999/xhtml", firstChild: null, removeChild() {} };
  const Box = () => { usePull({ current: el as any }, true, { by: (px) => { said.far = px; }, done: (fold) => { said.fold = fold; } }, up); return null; };
  phone.set(true);
  render(h(Box, null), root);
  await new Promise((r) => setTimeout(r, 60));
  const at = (y: number) => [{ clientX: 100, clientY: y }], n = 10;
  el.hears.touchstart({ target: el, touches: at(400), timeStamp: 0 });
  for (let i = 1; i <= n; i++) el.hears.touchmove?.({ touches: at(400 + to * i / n), timeStamp: ms * i / n, cancelable: true, preventDefault() {} });
  if (second) el.hears.touchstart({ target: el, touches: [at(0)[0], at(9)[0]], timeStamp: ms });
  el.hears.touchend?.({ type: "touchend", touches: [], timeStamp: ms + 5, cancelable: true, preventDefault() { said.pressed = false; } });
  render(null, root); phone.set(false);
  return said;
}

test("what hangs from the top goes up with the finger: flicked, or pulled far enough", async () => {
  const flick = await pull(new El(), true, -60, 90), slow = await pull(new El(), true, -60, 900), far = await pull(new El(), true, -200, 900);
  assert.deepEqual([flick.fold, slow.fold, far.fold], [true, false, true]);
  assert.equal(flick.pressed, false, "nothing under the finger is pressed");
  assert.equal(slow.far, 55, "it follows once it is sure what the finger is doing");
});

test("the other way it stays, and the press is left alone", async () => {
  const said = await pull(new El(), true, 80, 90);
  assert.deepEqual(said, { far: 0, fold: null, pressed: true });
});

test("a list scrolls first, and one flick too many at its end does not close it", async () => {
  const long = (top: number) => Object.assign(new El(), { scrollHeight: 2000, scrollTop: top });
  assert.equal((await pull(long(0), true, -200, 900)).fold, null, "there is more to scroll");
  assert.equal((await pull(long(1200), true, -60, 90)).fold, false, "a flick at the end");
  assert.equal((await pull(long(1200), true, -200, 900)).fold, true, "a real pull");
});

test("a second finger ends it: it goes back to where it was", async () => {
  assert.equal((await pull(new El(), true, -300, 200, true)).fold, false);
});
