/* Back and forward for the top bar's arrows: every place the user lands (a chat, a project view, or one of the
   full panels: Settings, Usage, Agents) is remembered in order, the way a browser remembers pages. Moving with the
   arrows replays a place without adding a new one. */
import { useEffect, useState } from "preact/hooks";
import { store } from "../store";
import { app } from "../app/state";
import { openChatById, select, setView, showAll, showNewProject, showProject } from "../app/nav";
import { closeRoutines, closeSetup, closeUsage, openRoutines, openSetup, openUsage } from "../windows";

type Win = "" | "setup" | "usage" | "routines";
type Place = { view: string; proj: string | null; chat: string | null; win: Win };
const MAX = 60, WINS: Win[] = ["setup", "usage", "routines"];
let stack: Place[] = [], at = -1, replayUntil = 0;
const subs = new Set<() => void>();
const same = (a: Place, b: Place) => a.view === b.view && a.proj === b.proj && a.chat === b.chat && a.win === b.win;
const tell = () => subs.forEach((f) => f());
// A blank new-chat draft is not a place to go back to.
const blank = (p: Place) => !p.win && p.chat === null && p.view === "chat";

function here(): Place {
  const nav = store.get().nav, cls = document.body.classList;
  return { view: nav.view, proj: nav.proj, chat: nav.chat, win: WINS.find((w) => cls.contains(w)) || "" };
}

// Switching panels passes through in-between states (one closes, then the next opens), so a place only counts once
// the screen has stayed put for a moment.
let settle = 0;
function note() { clearTimeout(settle); settle = setTimeout(commit, app.booted ? 320 : 0) as unknown as number; }

function commit() {
  const p = here();
  if (blank(p) || (at >= 0 && same(stack[at], p))) return;
  if (performance.now() < replayUntil) return;
  // Until the app has finished starting, its own opening moves are one place, not steps to go back through.
  if (!app.booted) { stack = [p]; at = 0; tell(); return; }
  stack = stack.slice(0, at + 1);
  stack.push(p);
  if (stack.length > MAX) stack.shift();
  at = stack.length - 1;
  tell();
}

store.subscribe(note);
// The panels are classes on <body>, not store state, so watch those too.
new MutationObserver(note).observe(document.body, { attributes: true, attributeFilter: ["class"] });

function go(p: Place) {
  // Screen changes land over the next frames (goScreen), so ignore what they report until they have settled,
  // then take where the app really ended up as this step (a chat may have been closed since).
  replayUntil = performance.now() + 700;
  setTimeout(() => { const now = here(); if (at >= 0 && !blank(now)) stack[at] = now; tell(); }, 720);
  if (p.win === "setup") return openSetup();
  if (p.win === "usage") return openUsage();
  if (p.win === "routines") return openRoutines();
  closeSetup(); closeUsage(); closeRoutines();
  if (p.view === "all") showAll();
  else if (p.view === "newproj") showNewProject();
  else if (p.proj !== null) {
    if (p.chat && app.agents.has(p.chat)) select(p.chat);
    showProject(p.proj, p.view);
  } else if (p.chat) openChatById(p.chat);
  else setView(p.view);
}

function step(by: number) {
  clearTimeout(settle); commit();
  const next = at + by;
  if (next < 0 || next >= stack.length) return;
  at = next;
  go(stack[at]);
  tell();
}

export const back = () => step(-1);
export const forward = () => step(1);

export function useHistory() {
  const [, bump] = useState(0);
  useEffect(() => { const f = () => bump((n) => n + 1); subs.add(f); return () => { subs.delete(f); }; }, []);
  return { canBack: at > 0, canForward: at < stack.length - 1 };
}
