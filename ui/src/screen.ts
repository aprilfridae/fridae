import { still } from "./util";
/* Screen transition stagger (data-slide="prep" -> "on") with sequential --i row numbering. */
const ORDER: Record<string, number> = { chat: 0, newproj: 0, overview: 2, usage: 3, setup: 4, promos: 5 };
export function where(): string {
  const b = document.body.classList;
  return b.contains("setup") ? "setup" : b.contains("usage") ? "usage" : b.contains("all") ? "overview" : b.contains("promos") ? "promos" : b.contains("newproj") ? "newproj" : "chat";
}

let ready = false, inside = false, done = 0, pendingRaf = 0;
addEventListener("load", () => setTimeout(() => (ready = true), 600));

export const CHAT_ROWS = ".s-sec, .p-cat, .proj, .s-chat, .s-x, .s-earlier-btn, .s-past";
export const NAV_ROWS = "h3, li";
const STAGGER = 12;

function activeList(screen: string): HTMLElement | null {
  const sel = screen === "setup" ? "#sd .st-nav-in" : screen === "usage" ? "#ud .st-nav-in"
    : screen === "overview" || screen === "promos" ? ".pr-side .st-nav-in" : ".side-list";
  return document.querySelector<HTMLElement>(sel);
}

const listVisible = (list: HTMLElement | null): list is HTMLElement => !!list && list.isConnected && getComputedStyle(list).visibility !== "hidden";

function numberList(list: HTMLElement | null): number {
  if (!listVisible(list)) return 0;
  const rows = [...list.querySelectorAll<HTMLElement>(list.classList.contains("side-list") ? CHAT_ROWS : NAV_ROWS)];
  const shown = new Set(rows.filter((r) => r.offsetParent !== null && !r.closest("[inert]"))); // read them all, then write
  let i = 0;
  for (const r of rows) if (shown.has(r)) r.style.setProperty("--i", String(Math.min(i++, STAGGER))); else r.style.removeProperty("--i");
  return i;
}

export function goScreen(change: () => void) {
  if (inside) { change(); return; }
  const from = where();
  inside = true;
  try { change(); } finally { inside = false; }
  if (ORDER[where()] !== ORDER[from]) playRows(() => activeList(where()));
}

/** Lets the rows of the list that just came up rise in one after the other. */
export function playRows(find: () => HTMLElement | null) {
  if (!ready || still()) return;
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
    const list = find();
    if ((listVisible(list) && (numberList(list) > 0 || list.childElementCount > 0)) || --tries <= 0) start();
    else pendingRaf = requestAnimationFrame(waitList);
  };
  pendingRaf = requestAnimationFrame(waitList);
}

(window as unknown as { goScreen: typeof goScreen }).goScreen = goScreen;
