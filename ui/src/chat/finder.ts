/* Find in this chat, as the rest of the page knows it: open it, close it, take its marks away. */
import { cell } from "../store";
import { changesClose } from "../changes/state";
import { later } from "../ui/later";
import { head } from "./Head";
import { mark } from "./marks";

export const FindBar = later(() => import("./Find").then((m) => m.FindBar));
type Want = { chat: string; near: string } | null;
export const finder = cell({ open: false, q: "", n: 0, want: null as Want });

export function findOpen(q?: string, want?: { chat: string; near: string }) {
  const f = finder.get();
  changesClose(); head.closeConv();
  FindBar.first(() => finder.set({ open: true, q: q !== undefined ? q : f.q, n: f.n + 1, want: want || null }));
  if (want) setTimeout(() => { const g = finder.get(); if (g.want === want) finder.set({ ...g, want: null }); }, 5000);
}
export function findClose() { const f = finder.get(); if (f.open) finder.set({ ...f, open: false, want: null }); unmark(); }

export const unmark = () => { mark("fr-find", []); mark("fr-find-on", []); };
