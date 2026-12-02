/* What the computer chip has to say: a chat that couldn't move to another computer (move.ts), or a message that
   couldn't go to the computer the chat is on (compose.ts offline). It grows out of the message box's left end, over
   the chip it is about (Composer.tsx, Sprout align "left"), the way the chip's own menu grows out of the box, and
   goes back in after a few seconds, on Esc, or when one of the box's menus opens. Away from a chat (no message box
   on screen) it is the page's usual line instead (H.say). */
import { H } from "../chat/host";
import { poke } from "../chat/chatStore";

export type ChipNote = { text: string; act?: { label: string; run(): void }; n: number };
let now: ChipNote | null = null, timer: any = 0, count = 0;

export const chipNote = (): ChipNote | null => now;

const boxShown = () => {
  const c = document.querySelector<HTMLElement>(".dock .composer");
  return !!c && !c.hidden && c.offsetParent !== null;
};

export function sayChip(text: string, act?: { label: string; run(): void }) {
  if (!boxShown()) {
    if (!act) { H.say(text); return; }
    const b = document.createElement("button"); b.className = "linkish"; b.textContent = act.label;
    b.onclick = () => { if (b.parentElement) b.parentElement.classList.remove("on"); act.run(); };
    H.say(text + " ", b);
    return;
  }
  now = { text, act, n: ++count };
  clearTimeout(timer);
  timer = setTimeout(() => { now = null; poke(); }, act ? 8000 : 6000);
  poke();
}

/* (true when there was one to put away) */
export function dropChipNote(): boolean {
  if (!now) return false;
  now = null; clearTimeout(timer); poke();
  return true;
}
