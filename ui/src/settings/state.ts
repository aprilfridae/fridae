/* Settings page routing, legacy page aliases, and page lifecycle hooks. */
import { store } from "../store";
import { PAGES } from "./nav";

const LEGACY: Record<string, string> = {
  connections: "shorts", studio: "roblox", vaultsync: "vault",
  experts: "ais", permissions: "ais", images: "ais",
  github: "computers", voice: "shorts", profile: "memory", learning: "memory",
  knowledge: "memory", chats: "memory", remote: "computers", tools: "computers", guide: "about",
};
const TARGETS: Record<string, string> = {
  github: "set-github", voice: "set-engine", profile: "set-about-you", learning: "set-learning",
  images: "set-ai-images", remote: "set-remote-pair-with", tools: "set-computers",
  guide: "set-guide", chats: "set-saved", knowledge: "st-memories",
};
export const resolvePage = (id: string) => LEGACY[id] || id;

const onShow: Record<string, (() => void)[]> = {}, onOpen: ((page: string, asked: boolean) => void)[] = [], onAny: (() => void)[] = [];
export function whenShown(pages: string[], f: () => void) {
  pages.forEach((raw) => { const p = resolvePage(raw), list = (onShow[p] ||= []); if (!list.includes(f)) list.push(f); });
  if (shown(...pages)) queueMicrotask(f);
}
export const whenOpened = (f: (page: string, asked: boolean) => void) => { onOpen.push(f); };
export const whenPageChanges = (f: () => void) => { onAny.push(f); };
export function shown(...pages: string[]) {
  const s = store.get().settings;
  return s.open && pages.some((p) => resolvePage(p) === resolvePage(s.page));
}
export function showPage(raw: string, target?: string) {
  let name = resolvePage(raw);
  if (!PAGES.some((p) => p.id === name)) name = "general";
  store.set({ settings: { ...store.get().settings, page: name, target: target || TARGETS[raw] } });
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
export function closeSettings() { const s = store.get().settings; if (s.open) store.set({ settings: { ...s, open: false, target: undefined } }); }
