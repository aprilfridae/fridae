/* Screen transition stagger (data-slide="prep" -> "on") with sequential --i row numbering. */
const ORDER: Record<string, number> = { chat: 0, newproj: 0, routines: 1, overview: 2, usage: 3, setup: 4, promos: 5 };
export function where(): string {
  const b = document.body.classList;
  return b.contains("setup") ? "setup" : b.contains("usage") ? "usage" : b.contains("routines") ? "routines" : b.contains("all") ? "overview" : b.contains("promos") ? "promos" : b.contains("newproj") ? "newproj" : "chat";
}

const reduced = () => { try { return matchMedia("(prefers-reduced-motion: reduce)").matches; } catch { return false; } };
let ready = false, inside = false, done = 0, pendingRaf = 0;
addEventListener("load", () => setTimeout(() => (ready = true), 600));

export const CHAT_ROWS = ".s-sec, .p-cat, .proj, .s-chat, .s-x, .s-earlier-btn, .s-past";
export const NAV_ROWS = "h3, li, .dir-srv-pill, .agp-srv-pick, .agp-dir-pin, .agp-sec-head, .agp-empty-nav";
export const ROWS = `.side-list :is(${CHAT_ROWS}), .st-nav-in :is(${NAV_ROWS})`;
const STAGGER = 12;

function activeList(screen: string): HTMLElement | null {
  const sel = screen === "setup" ? "#sd .st-nav-in" : screen === "usage" ? "#ud .st-nav-in" : screen === "routines" ? "#rd .st-nav-in"
    : screen === "overview" || screen === "promos" ? ".pr-side .st-nav-in" : ".side-list";
  return document.querySelector<HTMLElement>(sel);
}

const listVisible = (list: HTMLElement | null): list is HTMLElement => !!list && list.isConnected && getComputedStyle(list).visibility !== "hidden";

function numberList(list: HTMLElement | null): number {
  if (!listVisible(list)) return 0;
  let i = 0;
  for (const r of list.querySelectorAll<HTMLElement>(list.classList.contains("side-list") ? CHAT_ROWS : NAV_ROWS)) {
    if (r.offsetParent === null || r.closest("[inert]")) { r.style.removeProperty("--i"); continue; }
    r.style.setProperty("--i", String(Math.min(i++, STAGGER)));
  }
  return i;
}

export function goScreen(change: () => void) {
  if (inside) { change(); return; }
  const from = where();
  inside = true;
  try { change(); } finally { inside = false; }
  if (!ready || reduced() || ORDER[where()] === ORDER[from]) return;
  const root = document.documentElement;
  cancelAnimationFrame(pendingRaf);
  clearTimeout(done);
  delete root.dataset.slide;
  const start = () => {
    void root.offsetWidth;
    root.dataset.slide = "on";
    done = window.setTimeout(() => { delete root.dataset.slide; }, 760);
  };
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

(window as unknown as { goScreen: typeof goScreen }).goScreen = goScreen;
