/* Open the full-screen image lightbox without pulling its UI into the initial boot bundle. */
import { store } from "../store";

export function zoom(src: string, list?: string[], from?: HTMLElement | null) {
  const all = list?.length ? list : [src];
  store.set({ light: { list: all, at: Math.max(0, all.indexOf(src)), from: from || null } });
}
