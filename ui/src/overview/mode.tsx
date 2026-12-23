/* Persisted Overview mode ("chats" | "knowledge" | "about"). */
import { cell } from "../store";
import { remember, remembered } from "../saved";

export type Mode = "chats" | "knowledge" | "about";
const KEY = "overview-mode";
const kept = (): Mode => { const v = remembered(KEY); return v === "knowledge" || v === "about" ? v : "chats"; };
export const ovMode = cell<Mode>(kept());
export function setMode(m: Mode) { if (ovMode.get() === m) return; ovMode.set(m); remember(KEY, m); }

/* The knowledge map's own search box (Knowledge.tsx draws it). */
export const noteFind = cell({ open: false, n: 0 });
export const noteFindOpen = () => noteFind.set({ open: true, n: noteFind.get().n + 1 });
export const noteFindClose = () => { const f = noteFind.get(); if (f.open) noteFind.set({ ...f, open: false }); };
