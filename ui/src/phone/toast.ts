/* A line about something that just happened, over the tabs or the message box. One at a time. */
import { cell } from "../store";

export const toasted = cell<{ text: string; more?: HTMLElement; n: number } | null>(null);
let gone = 0, n = 0;
export function toast(text: string, more?: HTMLElement) {
  clearTimeout(gone);
  toasted.set({ text, more, n: ++n });
  gone = window.setTimeout(() => toasted.set(null), more ? 8000 : 5000);
}
export const toastGone = () => { clearTimeout(gone); toasted.set(null); };
