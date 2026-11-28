/* What Overview shows: the chats ("chats", the graph of every project and its chats) or the map of the user's
   knowledge ("knowledge"). The switch is at the right of the top bar while Overview is in front (chat/Head.tsx);
   the choice is kept on this computer, for this window. */
import { cell } from "../store";

export type Mode = "chats" | "knowledge";
const KEY = "overview-mode";

function kept(): Mode {
  try { return localStorage.getItem(KEY) === "knowledge" ? "knowledge" : "chats"; } catch (e) { return "chats"; }
}
export const ovMode = cell<Mode>(kept());
export function setMode(m: Mode) {
  if (ovMode.get() === m) return;
  ovMode.set(m);
  try { localStorage.setItem(KEY, m); } catch (e) { /* not kept: it still switches */ }
}

/* the two-way switch, in the top bar */
export function ModeSwitch() {
  const m = ovMode.use();
  return (
    <div class="seg ov-mode" role="group" aria-label="What Overview shows">
      <button class={m === "chats" ? "on" : ""} aria-pressed={m === "chats"} title="Show every project and its chats" onClick={() => setMode("chats")}>Chats</button>
      <button class={m === "knowledge" ? "on" : ""} aria-pressed={m === "knowledge"} title="Show a map of your notes and guides, and how they link" onClick={() => setMode("knowledge")}>Knowledge</button>
    </div>
  );
}
