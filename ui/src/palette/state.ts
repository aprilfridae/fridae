/* Command palette open/mode/host-tab state. */
import { cell } from "../store";

export type Mode = "all" | "messages" | "keys" | "projects";
export const pal = cell({ open: false, mode: "all" as Mode, n: 0, back: null as HTMLElement | null, host: null as string | null });
export const palView: { Body: any } = { Body: null };

function tabInView(): string | null {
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
