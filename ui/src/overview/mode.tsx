/* What Overview shows: the chats ("chats", the graph of every project and its chats) or the map of the user's
   knowledge ("knowledge"). It is chosen in the sidebar's list while Overview is in front (OvNav.tsx); the choice is
   kept on this computer, for this window. */
import { cell } from "../store";

export type Mode = "chats" | "knowledge" | "about";
const KEY = "overview-mode";

function kept(): Mode {
  try {
    const v = localStorage.getItem(KEY);
    return v === "knowledge" || v === "about" ? v : "chats";
  } catch (e) { return "chats"; }
}
export const ovMode = cell<Mode>(kept());
export function setMode(m: Mode) {
  if (ovMode.get() === m) return;
  ovMode.set(m);
  try { localStorage.setItem(KEY, m); } catch (e) { /* not kept: it still switches */ }
}
