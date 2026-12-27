/* Screens and panels whose code comes when they are first shown. A page from before an update asks for files that are
   gone by now: it reloads itself, once. */
import type { ComponentType } from "preact";
import { useEffect, useRef } from "preact/hooks";
import { useAgain } from "../store";
import { host } from "../host";

function outdated() {
  try {
    const key = "fridae_chunk_reload";
    if (Date.now() - Number(sessionStorage.getItem(key) || "0") > 5000) { sessionStorage.setItem(key, String(Date.now())); location.reload(); return; }
  } catch {}
  host.sayTop("That part of Fridae did not load. Try again in a moment.");   /* never a press that does nothing */
}
/* The same for code that is asked for elsewhere, without a screen of its own. */
const GONE = /dynamically imported module|importing a module script failed/i;
window.addEventListener("unhandledrejection", (e) => { if (GONE.test(String(e.reason?.message || e.reason || ""))) outdated(); });

/** `first(run)` runs something once the code is there (at once if it is), so what opens with a movement opens complete. */
export function later<P extends object>(get: () => Promise<ComponentType<P>>) {
  let View: ComponentType<P> | null = null, coming: Promise<void> | null = null;
  const load = () => (coming ||= get().then((c) => { View = c; }, () => { coming = null; outdated(); }));
  const Later = (props: P) => {
    const again = useAgain();
    useEffect(() => { if (!View) void load().then(again); }, []);
    return View ? <View {...props} /> : null;
  };
  return Object.assign(Later, { first(run: () => void) { if (View) run(); else void load().then(run); } });
}

/** The same for a screen that is on the page only while `on` says so (`stays`: from then on). */
export function laterWhen<P extends object>(on: () => boolean, get: () => Promise<ComponentType<P>>, stays = false): ComponentType<P> {
  const View = later(get);
  return (props: P) => {
    const now = on(), was = useRef(false);
    if (now) was.current = true;
    return now || (stays && was.current) ? <View {...props} /> : null;
  };
}
