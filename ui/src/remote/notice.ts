/* Inline notice inside the machine chip's menu (falls back to H.say when the composer is hidden). */
import { H } from "../chat/host";
import { poke } from "../chat/chatStore";
import { C } from "../chat/compose";

export type ChipNote = { text: string; act?: { label: string; run(): void }; n: number };
let now: ChipNote | null = null, count = 0;

export const chipNote = (): ChipNote | null => now;
const boxShown = () => {
  const c = document.querySelector<HTMLElement>(".dock .composer");
  return !!c && !c.hidden && c.offsetParent !== null;
};

export function sayChip(text: string, act?: { label: string; run(): void }) {
  if (!boxShown() || (C.pop && C.pop !== "machine")) {
    if (!act) { H.say(text); return; }
    const b = document.createElement("button");
    b.className = "linkish";
    b.textContent = act.label;
    b.onclick = () => { b.parentElement?.classList.remove("on"); act.run(); };
    H.say(text + " ", b);
    return;
  }
  const n = ++count;
  setTimeout(() => {
    if (n !== count || (C.pop && C.pop !== "machine")) return;
    now = { text, act, n }; C.pop = "machine"; poke();
  }, 0);
}

export function dropChipNote(): boolean {
  if (!now) return false;
  now = null; poke();
  return true;
}
