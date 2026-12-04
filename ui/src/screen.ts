/* Changing screens (Chat, Overview, Settings, Usage, Promos: the switch at the sidebar's foot) is the same for every
   one: the new screen rises into place. Its page rises a few pixels as it fades in, and its list arrives row by row,
   top to bottom, each row rising a little as it comes; the switch and the window stay still (index.html: "changing
   screens"). goScreen(change) wraps anything that changes the screen: the change is made at once, then the rise is
   started if the screen in front is another one. Only where things are and how clear they are change, so the
   graphics chip carries it and nothing waits for a picture of the window. With reduced motion, or while the app is
   still starting, the change just happens. */

/* the screens in the switch's order; New project sits by Chat (it is opened from Chat's list) */
const ORDER: Record<string, number> = { chat: 0, newproj: 0, overview: 1, setup: 2, usage: 3, routines: 4, promos: 5 };
export function where(): string {
  const b = document.body.classList;
  return b.contains("setup") ? "setup" : b.contains("usage") ? "usage" : b.contains("routines") ? "routines" : b.contains("all") ? "overview" : b.contains("promos") ? "promos" : b.contains("newproj") ? "newproj" : "chat";
}

const reduced = () => { try { return matchMedia("(prefers-reduced-motion: reduce)").matches; } catch (e) { return false; } };
let ready = false, inside = false, done = 0;
/* the first screen is not risen to */
addEventListener("load", () => setTimeout(() => (ready = true), 600));

/* the rows of every list a screen can show, top to bottom (index.html animates the same ones) */
export const ROWS = ".side-list > :not(.pbox), .side-list > .pbox > *, .st-nav-in h3, .st-nav-in li";
/* how many rows arrive one after another; any further down come with the last of them (out of sight, mostly) */
const STAGGER = 12;
/* each row of the lists in front its place in the order (`--i`), which sets how long it waits */
function number() {
  const lists = [...document.querySelectorAll<HTMLElement>(".side-list, .st-nav-in")].filter((l) => l.offsetParent !== null);
  for (const l of lists) {
    let i = 0;
    for (const r of l.querySelectorAll<HTMLElement>(ROWS)) if (r.offsetParent !== null) r.style.setProperty("--i", String(Math.min(i++, STAGGER)));
  }
}

export function goScreen(change: () => void) {
  if (inside) { change(); return; }
  const from = where();
  inside = true;
  try { change(); } finally { inside = false; }
  const now = where();
  if (!ready || reduced() || ORDER[now] === ORDER[from]) return;
  /* begun again from the start (pressing quickly through the switch starts it again for the screen it is going to) */
  const root = document.documentElement;
  delete root.dataset.slide; void root.offsetWidth;
  number(); root.dataset.slide = "on";
  /* a list drawn a moment after the change (Chat's comes from its own render) is numbered once it is there */
  requestAnimationFrame(number);
  /* the last row's wait (40 + 12 x 28 ms) and its rise (300 ms), and a little to spare */
  clearTimeout(done); done = window.setTimeout(() => { delete root.dataset.slide; }, 760);
}

/* the old page (index.html) reaches it here: its setView and showAll change the screen too */
(window as unknown as { goScreen: typeof goScreen }).goScreen = goScreen;
