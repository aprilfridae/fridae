/* Which page of Settings is shown, deep-link aliasing across legacy page IDs, and page lifecycle hooks. */
import { store } from "../store";
import { PAGES } from "./nav";

const LEGACY_PAGE_ALIAS: Record<string, string> = {
  connections: "ais",
  experts: "ais",
  permissions: "ais",
  images: "ais",
  knowledge: "memory",
  chats: "memory",
  remote: "computers",
  tools: "computers",
  guide: "about",
};

export const resolvePage = (id: string) => LEGACY_PAGE_ALIAS[id] || id;

const onShow: Record<string, (() => void)[]> = {}, onOpen: ((page: string, asked: boolean) => void)[] = [], onAny: (() => void)[] = [];
/* a page asks to be told when it is picked, and when the window opens (asked: a page was named) */
export function whenShown(pages: string[], f: () => void) {
  pages.forEach((raw) => {
    const p = resolvePage(raw);
    const list = (onShow[p] = onShow[p] || []);
    if (!list.includes(f)) list.push(f);
  });
  if (shown(...pages)) queueMicrotask(f);
}
export function whenOpened(f: (page: string, asked: boolean) => void) { onOpen.push(f); }
export function whenPageChanges(f: () => void) { onAny.push(f); }

export const pageNow = () => store.get().settings.page;
/* Settings is open on one of these pages (supports legacy page aliases) */
export function shown(...pages: string[]) {
  const s = store.get().settings;
  if (!s.open) return false;
  const cur = resolvePage(s.page);
  return pages.some((p) => resolvePage(p) === cur);
}

export function showPage(raw: string) {
  let name = resolvePage(raw);
  if (!PAGES.some((p) => p.id === name)) name = "general";
  store.set({ settings: { ...store.get().settings, page: name } });
  onAny.forEach((f) => f());
  (onShow[name] || []).forEach((f) => f());
}
export function openSettings(page?: string) {
  const asked = typeof page === "string";
  if (asked) showPage(page!);
  const s = store.get().settings;
  store.set({ settings: { ...s, open: true, n: s.n + 1 } });
  onOpen.forEach((f) => f(s.page, asked));
}
export function closeSettings() { const s = store.get().settings; if (s.open) store.set({ settings: { ...s, open: false } }); }
