/* A Bot's own computer, as the page knows it: whether the chat in front has one, who has its mouse, and whether its view is
   open. The computer is the server's (app-rs/src/computer); a chat on a paired server is asked there. */
import { api } from "../api";
import { H } from "../chat/host";
import { at as at_, machineOf } from "../remote/route";
import { cell } from "../store";
import { newId, quiet } from "../util";

export type Hand = "bot" | "you" | "other" | "";
export type Look = { chat: string; has: boolean; id: string; on: boolean; preparing: boolean; by: Hand; bot: string; w: number; h: number; /** the page there asks for a file */ file: boolean };
const NONE: Look = { chat: "", has: false, id: "", on: false, preparing: false, by: "", bot: "The Bot", w: 1280, h: 800, file: false };

export const look = cell<Look>(NONE);
/** The chat whose computer is in view, or "". `n` counts the times it was opened, so that one can be opened from a card. */
export const view = cell<{ chat: string; big: boolean }>({ chat: "", big: false });
/** This page, among all that may look at the same computer. */
export const VIEWER = newId();

const at = (chat: string, more = "") => `?chat=${encodeURIComponent(chat)}&viewer=${VIEWER}${more}`;

/** What the server said of a chat's computer. A server from before there were any says nothing of use. */
export function readLook(chat: string, r: any): Look {
  if (!r?.has) return { ...NONE, chat };
  return { chat, has: true, id: r.computer || "", on: !!r.on, preparing: !!r.preparing, by: ["bot", "you", "other"].includes(r.by) ? r.by : "", bot: r.bot || NONE.bot, w: r.width || NONE.w, h: r.height || NONE.h, file: !!r.wants_file };
}
export function take(chat: string, r: any): Look {
  const next = readLook(chat, r), was = look.get();
  if (chat === (H.current || "") && (Object.keys(next) as (keyof Look)[]).some((k) => next[k] !== was[k])) look.set(next);
  return next;
}

let rest = 0;
export async function lookAgain(chat = H.current || "") {
  clearTimeout(rest);
  if (!chat) { look.set(NONE); return; }
  const r = await api("/api/computer" + at(chat)).catch(() => null);
  if (chat !== H.current || !r) return;
  /* the Bot's hand is only on for a moment after its last step: seen once more when that is over */
  if (take(chat, r).by === "bot") rest = window.setTimeout(() => void lookAgain(chat), 9000);
}
/** Somebody did something on a computer (`computer` event). */
export function computerEvent(e: any) { const l = look.get(); if (l.has && l.id === e.computer && l.chat === H.current) void lookAgain(l.chat); }

export const openView = (chat: string) => view.set({ chat, big: view.get().chat === chat && view.get().big });
export function closeView() {
  const { chat } = view.get();
  if (!chat) return false;
  if (look.get().by === "you") void act(chat, "give");
  view.set({ chat: "", big: false });
  return true;
}
export const toggleView = (chat: string) => { view.get().chat === chat ? closeView() : openView(chat); };

export async function act(chat: string, action: "start" | "take" | "give") {
  const r = await quiet("/api/computer", { chat, viewer: VIEWER, action });
  if (r) take(chat, r);
  return r;
}

/** A file from the device in front, for the page that asked for one. "" when it took it, else why not. */
export async function handFile(chat: string, file: File): Promise<string> {
  if (file.size > 30_000_000) return "That file is larger than 30 MB.";
  const data = await new Promise<any>((ok) => { const r = new FileReader(); r.onload = () => ok(r.result); r.onerror = () => ok(null); r.readAsDataURL(file); });
  const up = data && (await quiet(at_(machineOf(chat), "/api/attach"), { data, filename: file.name }));
  if (!up?.name) return "The file couldn't be sent to your server. Try again.";
  const r = await quiet("/api/computer", { chat, viewer: VIEWER, action: "file", name: up.name, label: file.name });
  if (r?.ok) take(chat, r);
  return r?.ok ? "" : r?.error || "The page didn't take the file. Try again.";
}
export const noFile = async (chat: string) => { const r = await quiet("/api/computer", { chat, viewer: VIEWER, action: "no_file" }); if (r) take(chat, r); };

/** The next picture after number `n`. The server holds the call until there is one. */
export async function frame(chat: string, n: number): Promise<{ n: number; jpeg: string; look: Look } | null> {
  const r = await api("/api/computer/frame" + at(chat, `&after=${n}`)).catch(() => null);
  if (!r || r.ok === false) return null;
  return { n: r.n || n, jpeg: r.jpeg || "", look: take(chat, r) };
}

// ------------------------------------------------------------------------------------------------ mouse and keyboard

export type Move = { t: "move" | "down" | "up" | "wheel"; x: number; y: number; b?: number; dx?: number; dy?: number } | { t: "key"; k: string } | { t: "text"; s: string };

/** A place in the picture as a place on the screen. */
export const placeOf = (box: { left: number; top: number; width: number; height: number }, x: number, y: number, w: number, h: number) => ({
  x: Math.max(0, Math.min(w - 1, Math.round(((x - box.left) / box.width) * w))),
  y: Math.max(0, Math.min(h - 1, Math.round(((y - box.top) / box.height) * h))),
});

const ALONE = new Set(["Control", "Shift", "Alt", "Meta", "AltGraph", "CapsLock", "Dead", "Process", "Unidentified", "Fn"]);
const NAMED = /^(Enter|Tab|Escape|Backspace|Delete|Insert|Home|End|PageUp|PageDown|Arrow(Up|Down|Left|Right)|F([1-9]|1[0-2]))$/;
/** A key press for the Bot's screen; null for one that is not for it. On a Mac, Cmd does there what Ctrl does. */
export function keyMove(e: { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; shiftKey: boolean }): Move | null {
  if (ALONE.has(e.key)) return null;
  const ctrl = e.ctrlKey || e.metaKey, one = [...e.key].length === 1;
  /* what a paste brings comes with its own event */
  if (ctrl && e.key.toLowerCase() === "v") return null;
  if (one && !ctrl) return { t: "text", s: e.key };
  if (!one && !NAMED.test(e.key)) return null;
  const mods = [ctrl && "ctrl", e.altKey && "alt", e.shiftKey && (!one || ctrl) && "shift"].filter(Boolean);
  return { t: "key", k: [...mods, one ? e.key.toLowerCase() : e.key].join("+") };
}

/** What waits to be sent, with moves that were overtaken left out, words that follow each other as one, and wheel turns added up. */
export function pack(all: Move[]): Move[] {
  const out: Move[] = [];
  for (const m of all) {
    const last = out[out.length - 1];
    if (last?.t === "move" && "x" in m) out.pop();
    if (last?.t === "text" && m.t === "text") { out[out.length - 1] = { t: "text", s: last.s + m.s }; continue; }
    if (last?.t === "wheel" && m.t === "wheel") { out[out.length - 1] = { ...m, dx: (last.dx || 0) + (m.dx || 0), dy: (last.dy || 0) + (m.dy || 0) }; continue; }
    out.push(m);
  }
  return out;
}

/** Sends what is pressed in order, one call at a time, so a slow line never turns two keys round. */
export function hands(chat: string, lost: (why: string) => void) {
  let due: Move[] = [], busy = false, over = false, then = 0;
  const go = async () => {
    if (busy) return;
    busy = true;
    while (due.length && !over) {
      const events = pack(due);
      due = [];
      const r = await quiet("/api/computer", { chat, viewer: VIEWER, action: "input", events });
      if (!r?.ok) { due = []; lost(r?.error || "That didn't reach the computer."); if (r?.lost) void lookAgain(chat); break; }
      // (what was pressed may ask for a file, which no picture shows)
      if (events.some((m) => m.t === "up" || m.t === "key")) { clearTimeout(then); then = window.setTimeout(() => void lookAgain(chat), 450); }
      await new Promise((f) => setTimeout(f, 24));
    }
    busy = false;
  };
  return { send(m: Move) { if (over) return; due.push(m); void go(); }, end() { over = true; } };
}

/** Where a chat is on a server of the user's that this page only reaches by way of another: for words, never for a call. */
export const elsewhere = (chat: string) => !!machineOf(chat);
