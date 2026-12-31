/* Settings page routing, legacy page aliases, and page lifecycle hooks. */
import { store } from "../store";
import { NAV, type Page } from "./nav";

const LEGACY: Record<string, string> = {
  connections: "shorts", studio: "roblox",
  experts: "ais", permissions: "ais", images: "ais",
  github: "computers", bots: "computers", voice: "shorts", profile: "memory", learning: "memory",
  knowledge: "memory", chats: "memory", remote: "computers", tools: "computers", guide: "about",
};
const TARGETS: Record<string, string> = {
  github: "set-github", bots: "set-bots", voice: "set-engine", profile: "set-markdown",
  images: "set-ai-images", remote: "set-remote-pair-with", tools: "set-computers",
  guide: "set-guide", chats: "set-saved", knowledge: "set-markdown",
};
/** What the window lists. The app has its settings; a server's own page (console/) has another list, and shows it in the
 *  same window with the same parts. `away`: where a page leads that is not in the list. */
export type Book = { nav: { title: string; pages: Page[] }[]; home: string; legacy: Record<string, string>; targets: Record<string, string>; away?(page: string): void };
let book: Book = { nav: NAV, home: "general", legacy: LEGACY, targets: TARGETS };
export const openBook = (b: Book) => { book = b; };
export const theNav = () => book.nav;
export const thePages = () => book.nav.flatMap((g) => g.pages);

export const resolvePage = (id: string) => book.legacy[id] || id;

const onShow: Record<string, (() => void)[]> = {}, onOpen: ((page: string, asked: boolean) => void)[] = [];
export function whenShown(pages: string[], f: () => void) {
  pages.forEach((raw) => { const p = resolvePage(raw), list = (onShow[p] ||= []); if (!list.includes(f)) list.push(f); });
  if (shown(...pages)) queueMicrotask(f);
}
export const whenOpened = (f: (page: string, asked: boolean) => void) => { onOpen.push(f); };
export function shown(...pages: string[]) {
  const s = store.get().settings;
  return s.open && pages.some((p) => resolvePage(p) === resolvePage(s.page));
}
export function showPage(raw: string, target?: string) {
  let name = resolvePage(raw);
  if (!thePages().some((p) => p.id === name)) {
    if (book.away) { book.away(name); return; }
    name = book.home;
  }
  store.set({ settings: { ...store.get().settings, page: name, target: target || book.targets[raw] } });
  (onShow[name] || []).forEach((f) => f());
}
export function openSettings(page?: string) {
  const asked = typeof page === "string";
  if (asked) showPage(page!);
  const s = store.get().settings;
  store.set({ settings: { ...s, open: true, n: s.n + 1 } });
  onOpen.forEach((f) => f(s.page, asked));
}
export function closeSettings() { const s = store.get().settings; if (s.open) store.set({ settings: { ...s, open: false, target: undefined } }); }
