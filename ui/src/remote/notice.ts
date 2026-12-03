/* What the computer chip has to say: a computer picked in its menu that can't be reached (Machines.tsx), a chat that
   couldn't move to another computer (move.ts), or a message that couldn't go to the computer the chat is on
   (compose.ts offline). It is said inside the chip's own menu, over its list of computers: the menu stays open (or
   opens) and its outline grows taller on the same spring to take the note (Sprout.tsx), so the note morphs in on top of
   the list. It stays as long as the menu does: a press outside the box, another of the box's buttons, or Esc puts the
   two away together (compose.ts closePops and togglePop). With another of the box's menus open, or away from a chat
   (no message box on screen), it is the page's usual line instead (H.say). */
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
    const b = document.createElement("button"); b.className = "linkish"; b.textContent = act.label;
    b.onclick = () => { if (b.parentElement) b.parentElement.classList.remove("on"); act.run(); };
    H.say(text + " ", b);
    return;
  }
  /* (after the press that led here has finished: a press outside the menu, as on Send, would close it again at once) */
  const n = ++count;
  setTimeout(() => {
    if (n !== count || (C.pop && C.pop !== "machine")) return;
    now = { text, act, n }; C.pop = "machine"; poke();
  }, 0);
}

/* (true when there was one to put away) */
export function dropChipNote(): boolean {
  if (!now) return false;
  now = null; poke();
  return true;
}
