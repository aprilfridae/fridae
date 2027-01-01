/* A Bot's own computer, as the page knows it: whether the chat in front has one, who has its mouse, and whether its view is
   open. It runs on the server (app-rs/src/openmausbot/desk.rs); a chat on a paired server is asked there. */
import { api, apiBytes } from "../api";
import { H } from "../chat/host";
import { cell } from "../store";
import { newId, quiet } from "../util";

export type Hand = "bot" | "you" | "other" | "";
export type Look = { chat: string; has: boolean; id: string; on: boolean; /** it is being turned on */ starting: boolean; /** what all of them are made from is being fetched, once */ preparing: boolean; /** the user lets the Bot have one */ allowed: boolean; by: Hand; w: number; h: number };
const NONE: Look = { chat: "", has: false, id: "", on: false, starting: false, preparing: false, allowed: true, by: "", w: 1280, h: 900 };

export const look = cell<Look>(NONE);
/** The chat whose computer is in view, or "". `n` counts the times it was opened, so that one can be opened from a card. */
export const view = cell<{ chat: string; big: boolean }>({ chat: "", big: false });
/** This page, among all that may look at the same computer. */
export const VIEWER = newId();

const at = (chat: string, more = "") => `?chat=${encodeURIComponent(chat)}&viewer=${VIEWER}${more}`;

/** What the server said of a chat's computer. A server from before there were any says nothing of use. */
export function readLook(chat: string, r: any): Look {
  if (!r?.has) return { ...NONE, chat };
  return { chat, has: true, id: r.computer || "", on: !!r.on, starting: !!r.starting, preparing: !!r.preparing, allowed: r.allowed !== false, by: ["bot", "you", "other"].includes(r.by) ? r.by : "", w: r.width || NONE.w, h: r.height || NONE.h };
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
export function computerEvent(e: any) { const l = look.get(); if (l.chat && l.chat === H.current && (!e.computer || l.id === e.computer)) void lookAgain(l.chat); }

export const openView = (chat: string) => view.set({ chat, big: view.get().chat === chat && view.get().big });
export function closeView() {
  const { chat } = view.get();
  if (!chat) return false;
  if (look.get().by === "you") void act(chat, "give");
  view.set({ chat: "", big: false });
  return true;
}
export const toggleView = (chat: string) => { view.get().chat === chat ? closeView() : openView(chat); };

export async function act(chat: string, action: "start" | "stop" | "take" | "give" | "allow" | "never") {
  const r = await quiet("/api/computer", { chat, viewer: VIEWER, action });
  if (r) take(chat, r);
  return r;
}

export type Frame = { n: number; pic: Blob | null; look: Look; /** the server can have two calls of one view at once */ two: boolean; /** how long the picture took to come in (ms) */ slow: number };
/** What came for a picture: the length of the JSON (4 bytes), the JSON, the JPEG. */
export function readFrame(bytes: ArrayBuffer): { said: any; pic: Blob | null } {
  const from = 4 + new DataView(bytes).getUint32(0);
  return { said: JSON.parse(new TextDecoder().decode(new Uint8Array(bytes, 4, from - 4))), pic: bytes.byteLength > from ? new Blob([new Uint8Array(bytes, from)], { type: "image/jpeg" }) : null };
}
/** The next picture after number `n`. The server holds the call until there is one. `more`: another call is still out. */
export async function frame(chat: string, n: number, more = false): Promise<Frame | null> {
  try {
    const { type, bytes, slow } = await apiBytes("/api/computer/frame" + at(chat, `&after=${n}&raw=1${more ? "&more=1" : ""}`));
    /* a server from before says it all in JSON, the picture too, and has one call at a time */
    const old = type === "application/json", { said, pic } = old ? { said: JSON.parse(new TextDecoder().decode(bytes)), pic: null } : readFrame(bytes);
    if (said.ok === false) return null;
    return { n: said.n || n, pic: old && said.jpeg ? new Blob([Uint8Array.from(atob(said.jpeg), (c) => c.charCodeAt(0))], { type: "image/jpeg" }) : pic, look: take(chat, said), two: !old, slow };
  } catch { return null; }
}

/** A picture that takes this long to come in fills the line: a second call would only make each one later. */
const SLOW = 60;
/** Brings the pictures to `show`, the newest first and never an older one after it, for as long as `seen` says somebody looks.
    Two calls take turns, so the next picture is on its way while this one arrives; `show` is not waited for by either, and what
    came meanwhile is skipped for the newest. `off` is told when the computer is off. */
export function film(chat: string, o: { seen: () => boolean; show: (pic: Blob) => Promise<void>; off: () => void; get?: typeof frame; wait?: (ms: number) => Promise<unknown> }) {
  const get = o.get || frame, wait = o.wait || ((ms: number) => new Promise((f) => setTimeout(f, ms)));
  let over = false, last = 0, out = 0, lone = false, due: Blob | null = null, showing = false;
  const show = async (pic: Blob) => {
    due = pic;
    if (showing) return;
    showing = true;
    while (due && !over) { const next = due; due = null; await o.show(next).catch(() => {}); }
    showing = false;
  };
  const lane = async (second: boolean) => {
    while (!over) {
      if (!o.seen() || (second && (lone || !out))) { await wait(second ? 100 : 400); continue; }
      const began = performance.now(), more = out > 0, asked = last;
      out++;
      const got = await get(chat, asked, more);
      out--;
      if (over) return;
      /* (a lower number is an older picture, or, with none in between, a server that began again) */
      if (got?.pic && (got.n > last || asked === last)) { last = got.n; void show(got.pic); }
      lone = !got || !got.two || !got.look.on || got.slow > SLOW;
      if (got && !got.look.on) { last = 0; o.off(); await wait(1500); }
      else if (!got) await wait(1500);
      else if (!got.pic && performance.now() - began < 500) await wait(500);
    }
  };
  void lane(false); void lane(true);
  return () => { over = true; };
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
  let due: Move[] = [], busy = false, over = false;
  const go = async () => {
    if (busy) return;
    busy = true;
    while (due.length && !over) {
      const events = pack(due);
      due = [];
      const r = await quiet("/api/computer", { chat, viewer: VIEWER, action: "input", events });
      if (!r?.ok) { due = []; lost(r?.error || "That didn't reach the computer."); if (r?.lost) void lookAgain(chat); break; }
      await new Promise((f) => setTimeout(f, 24));
    }
    busy = false;
  };
  return { send(m: Move) { if (over) return; due.push(m); void go(); }, end() { over = true; } };
}
