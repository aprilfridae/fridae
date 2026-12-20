/* Press to settle one chat, or drag through several rows to settle them together. */
import { settleChats } from "./org";

const rowsNow = () => [...document.querySelectorAll<HTMLElement>("#proj-list .t3-card.can-act")];
const idOf = (row: HTMLElement) => (row.dataset.k || "").slice(2);

export function settlePress(ev: PointerEvent | null, id: string) {
  if (!ev) { settleChats([id]); return; }
  if (ev.button !== 0) return;
  ev.stopPropagation(); ev.preventDefault();
  const y0 = ev.clientY, rows = rowsNow(), from = rows.findIndex((r) => idOf(r) === id);
  let run: HTMLElement[] = [], dragging = false, to = from;
  const mark = (to: number) => {
    const [a, b] = from <= to ? [from, to] : [to, from], next = rows.slice(a, b + 1);
    for (const r of run) if (!next.includes(r)) r.classList.remove("settle-mark");
    for (const r of next) r.classList.add("settle-mark");
    run = next;
  };
  const move = (e: PointerEvent) => {
    if (!dragging && Math.abs(e.clientY - y0) < 6) return;
    if (!dragging) { dragging = true; document.body.classList.add("settle-drag"); }
    if (from < 0) return;
    const y = e.clientY, hit = rows.findIndex((r) => { const b = r.getBoundingClientRect(); return y >= b.top && y <= b.bottom; });
    if (hit >= 0) to = hit;
    else if (y > rows[rows.length - 1].getBoundingClientRect().bottom) to = rows.length - 1;
    else if (y < rows[0].getBoundingClientRect().top) to = 0;
    mark(to);
  };
  const end = (settle: boolean) => {
    window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up); window.removeEventListener("keydown", key, true);
    window.removeEventListener("pointercancel", drop); window.removeEventListener("blur", drop);
    document.body.classList.remove("settle-drag");
    const ids = dragging ? run.map(idOf) : [id];
    for (const r of run) r.classList.remove("settle-mark");
    if (settle && ids.length) settleChats(ids);
  };
  const up = () => end(true), drop = () => end(false);
  const key = (e: KeyboardEvent) => { if (e.key === "Escape") { e.stopPropagation(); end(false); } };
  window.addEventListener("pointermove", move); window.addEventListener("pointerup", up); window.addEventListener("keydown", key, true);
  /* a press that never ends here (the pointer was taken away, the window left) settles nothing */
  window.addEventListener("pointercancel", drop); window.addEventListener("blur", drop);
}
