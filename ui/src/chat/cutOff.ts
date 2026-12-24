/* A turn that ended because Fridae was closed, not because the user pressed Stop: the chat offers to go on from there. */
import type { Part, Row } from "./chatStore";

export const GO_ON = "Fridae was closed while you were working on this. Continue where you left off.";

/** Whether `pt` says that the chat's last turn was cut off, with nothing sent since. */
export const canGoOn = (p: any, row: Row, pt: Part, helper: boolean): boolean =>
  !!pt.cut && !!p?.id && !p.busy && !helper && p.lastTurn === row && row.parts.filter((x: Part) => x.k === "err").at(-1) === pt;
