// What a message to a busy chat does: wait its turn, be given over at the next step, or stop the turn and go first.
import { caps } from "../ai";
import { H } from "./host";

export type BusySend = "queue" | "steer" | "interrupt";

/** The way a shortcut asks for, or null when the key isn't one of them. AltGr reads as Ctrl+Alt, so it never interrupts. */
export function busyKey(e: KeyboardEvent, followUp: "queue" | "steer", mac: boolean): BusySend | null {
  if (e.key !== "Enter" || e.shiftKey) return null;
  const mod = mac ? e.metaKey : e.ctrlKey;
  if (e.altKey) return mod ? null : "interrupt";
  return mod ? (followUp === "steer" ? "queue" : "steer") : null;
}

/** An app that doesn't know `interrupt` yet (another computer's) still steers. */
export function sendFlags(way?: BusySend): { steer?: boolean; interrupt?: true } {
  return way === undefined ? {} : way === "interrupt" ? { steer: true, interrupt: true } : { steer: way === "steer" };
}

/** Whether the chat's AI can take a message mid-turn. For the others, steering already stops the turn. */
export function canSteer(p: any): boolean {
  const c = caps(H.chatAi(p));
  return !!(c.steerable_hooks || c.live_steer);
}
