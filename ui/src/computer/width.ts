/* How wide a Bot's panel is beside its chat. The user drags its edge, and this browser remembers it. computer.css holds the
   same least widths, for a window that gets smaller afterwards. */
import { cell } from "../store";
import { remember, remembered } from "../saved";

export const MIN = 320, MAX = 760, BASE = 360;
/** What the chat beside it keeps. */
export const CHAT = 440;
const KEY = "bot-panel-w";

/** A width as it can be, with `room` for the chat and the panel together. */
export const fit = (w: number, room = Infinity) => Math.round(Math.max(MIN, Math.min(MAX, room - CHAT, w)));
/** What was kept, as a width: the ordinary one when that is nothing of use. */
export const kept = (v: string | null) => { const n = parseInt(v || "", 10); return n > 0 ? fit(n) : BASE; };

export const panelW = cell(kept(remembered(KEY)));
export function keepPanelW(w: number) { panelW.set(w); remember(KEY, w === BASE ? null : w); }
