import { useEffect, useRef, useState } from "preact/hooks";
import { holdSettle, settleNow, settling, sideNote, undoSettle } from "./org";
import { useFlick } from "../phone/touch";

const NOTE_MS = 4500;

/** At the foot of the list: "Settled 2 chats · Undo" for the five seconds a settle can still be taken back, and, for a
    few seconds, a line about something done in the sidebar that did not work, so it never shows up in the open chat.
    A settle that can still be undone comes first; a line that arrives meanwhile shows once it is gone. */
export function SettleNotice() {
  const s = settling.use(), live = s.ids.length > 0 && !s.done, note = sideNote.use();
  const [noteOn, setNoteOn] = useState(false), timer = useRef(0), last = useRef({ text: "", undo: false });
  const wait = () => { clearTimeout(timer.current); timer.current = window.setTimeout(() => setNoteOn(false), NOTE_MS); };
  useEffect(() => { if (note.n) { setNoteOn(true); wait(); } }, [note.n]);
  useEffect(() => () => clearTimeout(timer.current), []);
  const on = live || noteOn;
  /* the last words stay while the notice slides away */
  if (live) last.current = { text: s.ids.length === 1 ? `Settled “${s.names[0]}”` : `Settled ${s.ids.length} chats`, undo: true };
  else if (noteOn) last.current = { text: note.text, undo: false };
  const hold = (h: boolean) => {
    holdSettle(h);
    if (!live && noteOn) { clearTimeout(timer.current); if (!h) wait(); }
  };
  const box = useRef<HTMLDivElement>(null);
  useFlick(box, on, () => { if (live) settleNow(); setNoteOn(false); });
  return (
    <div ref={box} class={"side-undo" + (last.current.undo ? "" : " note") + (on ? " on" : "")} role="status" aria-live="polite" inert={!on}
      onPointerEnter={() => hold(true)} onPointerLeave={() => hold(false)} onFocusIn={() => hold(true)} onFocusOut={() => hold(false)}>
      <span class="side-undo-t">{last.current.text}</span>
      {last.current.undo && <button type="button" class="side-undo-b" onClick={undoSettle}>Undo</button>}
    </div>
  );
}
