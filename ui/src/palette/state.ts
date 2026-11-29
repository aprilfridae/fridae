/* Whether the palette is open, and on what: "all" (chats, projects, settings, actions and words in messages),
   "messages" (Search every chat) or "keys" (the list of keyboard shortcuts). `n` counts openings, so each starts
   empty with the keyboard in its box. */
import { cell } from "../store";

export type Mode = "all" | "messages" | "keys";
export const pal = cell({ open: false, mode: "all" as Mode, n: 0, back: null as HTMLElement | null });

export function openPalette(mode: Mode) {
  const was = pal.get();
  pal.set({ open: true, mode, n: was.n + 1, back: was.open ? was.back : (document.activeElement as HTMLElement | null) });
}
export function closePalette(refocus = false) {
  const was = pal.get();
  if (!was.open) return;
  pal.set({ ...was, open: false });
  if (refocus && was.back && document.contains(was.back)) was.back.focus();
}
