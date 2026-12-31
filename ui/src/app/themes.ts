/* The theme, as index.html keeps it: what a page's host offers of it (events.ts, console/boot.tsx). */
import { store } from "../store";

export const themeHost = {
  ink: () => INK_RGB,
  setTheme(next: { id: string; mode: string }) { setTheme(next); store.set({ theme: { ...themeChoice } }); },
  /** A theme that was set elsewhere (`theme_set`): what of it this page knows. */
  take(e: { themeId?: string; appearance?: string }) {
    const id = THEME_ORDER.includes(e.themeId || "") ? e.themeId! : themeChoice.id;
    const mode = ["light", "dark", "system"].includes(e.appearance || "") ? e.appearance! : themeChoice.mode;
    if (id !== themeChoice.id || mode !== themeChoice.mode) themeHost.setTheme({ id, mode });
  },
  themes: () => ({ THEMES, ORDER: THEME_ORDER, colors: themeColors }),
  theme: () => ({ ...themeChoice }),
};
