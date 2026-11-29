/* Whether the palette is open, and on what: "all" (chats, projects, settings, actions and words in messages),
   "messages" (Search every chat) or "keys" (the list of keyboard shortcuts). `n` counts openings, so each starts
   empty with the keyboard in its box. `host`: the pull tab it grows out of (PullBar.tsx's drawer, named by the bar's
   `keep`), the one at the top of the page in view; with none in view (a page without one, or one covered by a window),
   it is a box of its own in the middle of the window, as it was. */
import { cell } from "../store";

export type Mode = "all" | "messages" | "keys";
export const pal = cell({ open: false, mode: "all" as Mode, n: 0, back: null as HTMLElement | null, host: null as string | null });
/* the palette itself, for the tab's drawer to hold (set by Palette.tsx; here so the bar needs nothing more of it) */
export const palView: { Body: any } = { Body: null };

/* the tab in view: the one whose middle is not covered by anything else */
function tabInView(): string | null {
  /* (the tab may lie flat in its line, out of sight until the top bar is pointed at: so what is looked at is the page
     just under where it hangs, which must be the bar's own page and not something over it) */
  for (const fold of Array.from(document.querySelectorAll<HTMLElement>(".headfold[data-keep]"))) {
    const r = fold.getBoundingClientRect(), page = fold.parentElement;
    if (!fold.offsetParent || !r.width || !page) continue;
    const hit = document.elementFromPoint(r.left + r.width / 2, r.bottom + 6);
    if (hit && page.contains(hit)) return fold.dataset.keep || null;
  }
  return null;
}

export function openPalette(mode: Mode) {
  const was = pal.get();
  pal.set({ open: true, mode, n: was.n + 1, back: was.open ? was.back : (document.activeElement as HTMLElement | null), host: was.open ? was.host : tabInView() });
}
export function closePalette(refocus = false) {
  const was = pal.get();
  if (!was.open) return;
  pal.set({ ...was, open: false });
  if (refocus && was.back && document.contains(was.back)) was.back.focus();
}
