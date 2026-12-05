/* Changing screens (Chat, Overview, Settings, Usage, Promos: the switch at the sidebar's foot) is the same for every
   one: the new screen rises into place. Its page rises a few pixels as it fades in, and its list arrives row by row,
   top to bottom, each row rising a little as it comes; the switch and the window stay still (index.html: "changing
   screens"). goScreen(change) wraps anything that changes the screen: the change is made at once, then the rise is
   started if the screen in front is another one. Only where things are and how clear they are change, so the
   graphics chip carries it and nothing waits for a picture of the window. With reduced motion, or while the app is
   still starting, the change just happens. */

/* the screens in the switch's order (Chat, Agent, Knowledge, Usage, Settings, Promos); New project sits by Chat */
const ORDER: Record<string, number> = { chat: 0, newproj: 0, routines: 1, overview: 2, usage: 3, setup: 4, promos: 5 };
export function where(): string {
  const b = document.body.classList;
  return b.contains("setup") ? "setup" : b.contains("usage") ? "usage" : b.contains("routines") ? "routines" : b.contains("all") ? "overview" : b.contains("promos") ? "promos" : b.contains("newproj") ? "newproj" : "chat";
}

const reduced = () => { try { return matchMedia("(prefers-reduced-motion: reduce)").matches; } catch (e) { return false; } };
let ready = false, inside = false, done = 0;
/* the first screen is not risen to */
addEventListener("load", () => setTimeout(() => (ready = true), 600));

/* the atomic rows of every sidebar list a screen can show, top to bottom (index.html animates the exact same ones) */
export const CHAT_ROWS = ".s-sec, .p-cat, .proj, .s-chat, .s-x, .s-earlier-btn, .s-past";
export const NAV_ROWS = "h3, li, .dir-srv-pill, .agp-srv-pick, .agp-dir-pin, .agp-sec-head, .agp-empty-nav";
export const ROWS = `.side-list :is(${CHAT_ROWS}), .st-nav-in :is(${NAV_ROWS})`;
/* how many rows arrive one after another; any further down come with the last of them (out of sight, mostly) */
const STAGGER = 12;

function activeList(screen: string): HTMLElement | null {
  if (screen === "setup") return document.querySelector<HTMLElement>("#sd .st-nav-in");
  if (screen === "usage") return document.querySelector<HTMLElement>("#ud .st-nav-in");
  if (screen === "routines") return document.querySelector<HTMLElement>("#rd .st-nav-in");
  if (screen === "overview" || screen === "promos") return document.querySelector<HTMLElement>(".pr-side .st-nav-in");
  return document.querySelector<HTMLElement>(".side-list");
}

/* each visible row of the active screen's list gets its sequential top-to-bottom index (`--i`) */
function listVisible(list: HTMLElement | null): list is HTMLElement {
  return !!list && list.isConnected && getComputedStyle(list).visibility !== "hidden";
}

function numberList(list: HTMLElement | null): number {
  if (!listVisible(list)) return 0;
  const sel = list.classList.contains("side-list") ? CHAT_ROWS : NAV_ROWS;
  let i = 0;
  for (const r of list.querySelectorAll<HTMLElement>(sel)) {
    if (r.offsetParent === null || r.closest("[inert]")) {
      r.style.removeProperty("--i");
      continue;
    }
    r.style.setProperty("--i", String(Math.min(i++, STAGGER)));
  }
  return i;
}

let pendingRaf = 0;
export function goScreen(change: () => void) {
  if (inside) { change(); return; }
  const from = where();
  inside = true;
  try { change(); } finally { inside = false; }
  const now = where();
  if (!ready || reduced() || ORDER[now] === ORDER[from]) return;
  /* begun again from the start (pressing quickly through the switch starts it again for the screen it is going to) */
  const root = document.documentElement;
  cancelAnimationFrame(pendingRaf);
  clearTimeout(done);
  delete root.dataset.slide;
  const start = () => {
    void root.offsetWidth;
    root.dataset.slide = "on";
    /* the last row's wait (40 + 12 x 28 ms) and its rise (300 ms), and a little to spare */
    done = window.setTimeout(() => { delete root.dataset.slide; }, 760);
  };
  /* Hold incoming screen hidden (`prep`) until Preact commits the new view's rows and visibility
     (e.g. Knowledge -> Chat removes `body.promos-side` and re-mounts the active project's chats in
     a microtask), then number EVERY row sequentially in DOM order BEFORE starting `data-slide="on"`. */
  root.dataset.slide = "prep";
  let tries = 12;
  const waitList = () => {
    pendingRaf = 0;
    const list = activeList(where());
    if ((listVisible(list) && (numberList(list) > 0 || list.childElementCount > 0)) || --tries <= 0) start();
    else pendingRaf = requestAnimationFrame(waitList);
  };
  pendingRaf = requestAnimationFrame(waitList);
}

/* the old page (index.html) reaches it here: its setView and showAll change the screen too */
(window as unknown as { goScreen: typeof goScreen }).goScreen = goScreen;
