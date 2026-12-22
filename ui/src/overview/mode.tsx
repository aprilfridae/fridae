/* Persisted Overview mode ("chats" | "knowledge" | "about"). */
import { cell } from "../store";

export type Mode = "chats" | "knowledge" | "about";
const KEY = "overview-mode";
const kept = (): Mode => { try { const v = localStorage.getItem(KEY); return v === "knowledge" || v === "about" ? v : "chats"; } catch { return "chats"; } };
export const ovMode = cell<Mode>(kept());
export function setMode(m: Mode) { if (ovMode.get() === m) return; ovMode.set(m); try { localStorage.setItem(KEY, m); } catch {} }

/* The knowledge map's own search box (Knowledge.tsx draws it). */
export const noteFind = cell({ open: false, n: 0 });
export const noteFindOpen = () => noteFind.set({ open: true, n: noteFind.get().n + 1 });
export const noteFindClose = () => { const f = noteFind.get(); if (f.open) noteFind.set({ ...f, open: false }); };
