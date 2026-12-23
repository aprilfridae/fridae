/* A chat in a phone's list. Two lines: what it is about, then what it is doing or last said. Tap to open, swipe left for
   Settle, hold for everything else. */
import { useEffect, useRef, useState } from "preact/hooks";
import { host } from "../host";
import { app } from "../app/state";
import { tlOf } from "../chat/chatStore";
import { Stars } from "../chat/Twinkle";
import { ProjectBadgeMark } from "../ui/projectIcon";
import { settleChats } from "../sidebar/org";
import type { ThreadCardRow } from "../sidebar/model";
import { memo } from "../ui/memo";
import { still } from "../util";
import { DoneIcon } from "./icons";

const plain = (md: string) => md.replace(/```[\s\S]*?(```|$)/g, " ").replace(/^\s*\|.*$/gm, " ").replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
  .replace(/^\s{0,3}(#{1,6}|>|[-*+]|\d+\.)\s+/gm, "").replace(/[*_`~]/g, "").replace(/\s+/g, " ").trim();
/** A new chat is named by the first 34 letters of its first message. Where that message is at hand, all of it is shown. */
export function fullName(id: string, name: string): string {
  if (!name || name.length < 30) return name || "New chat";
  const p = app.agents.get(id), first = p ? tlOf(p).rows.find((r) => r.k === "you") : null, said = first ? String(first.text || "").replace(/\s+/g, " ").trim() : "";
  return said.startsWith(name) ? said.slice(0, 120) : name;
}
/** The start of the last thing said in a chat that is open here. */
function lastSaid(id: string): string {
  const p = app.agents.get(id), rows = p ? tlOf(p).rows : [];
  for (let i = rows.length - 1; i >= 0 && i > rows.length - 12; i--) {
    const r = rows[i];
    if (r.k === "you" && r.text) return "You: " + plain(String(r.text)).slice(0, 140);
    if (r.k !== "turn") continue;
    for (let j = r.parts.length - 1; j >= 0; j--) if (r.parts[j].k === "prose") { const t = plain(String(r.parts[j].text || "")); if (t) return t.slice(0, 140); }
  }
  return "";
}
const doing = (id: string) => { const now = app.agents.get(id)?.now || ""; return now && now !== "Working" ? now : "Working on it"; };
export const lineOf = (r: ThreadCardRow) => (r.asking ? "Waiting for your answer" : r.live ? doing(r.id) : lastSaid(r.id));

const OPEN = 88;
export const ChatRow = memo(function ChatRow({ r, name, said, act, plainRow }: { r: ThreadCardRow; name: string; said: string; act: (r: ThreadCardRow) => void; plainRow?: boolean }) {
  const card = useRef<HTMLButtonElement>(null), held = useRef(false), [wait, setWait] = useState(false);
  const x = useRef(0);
  useEffect(() => {
    const el = card.current!;
    let x0 = 0, y0 = 0, from = 0, state = "", timer = 0;
    const to = (v: number, ms = 0) => { x.current = v; el.style.transition = ms && !still() ? `transform ${ms}ms cubic-bezier(0.32, 0.72, 0, 1)` : "none"; el.style.transform = v ? `translateX(${v}px)` : ""; el.parentElement!.classList.toggle("open", v < 0); };
    const start = (e: TouchEvent) => {
      const t = e.touches[0]; x0 = t.clientX; y0 = t.clientY; from = x.current; state = "maybe"; held.current = false;
      clearTimeout(timer);
      timer = window.setTimeout(() => { if (state === "maybe") { state = "held"; held.current = true; navigator.vibrate?.(8); to(0, 200); act(r); } }, 450);
    };
    const over = (e: TouchEvent) => {
      const t = e.touches[0], dx = t.clientX - x0, dy = t.clientY - y0;
      if (state === "maybe" && (Math.abs(dx) > 9 || Math.abs(dy) > 9)) { clearTimeout(timer); state = r.act && Math.abs(dx) > Math.abs(dy) * 1.3 ? "slide" : "no"; }
      if (state !== "slide") return;
      if (e.cancelable) e.preventDefault();
      held.current = true;
      const v = Math.min(0, from + dx);
      to(v < -OPEN ? -OPEN - (-v - OPEN) * 0.35 : v);
    };
    const end = (e: TouchEvent) => { clearTimeout(timer); if (state === "held" && e.cancelable) e.preventDefault(); /* no press on what came up under the finger */ if (state === "slide") to(x.current < -OPEN / 2 ? -OPEN : 0, 260); state = ""; };
    /* a tap anywhere else puts an open row back */
    const away = (e: Event) => { if (x.current && !el.parentElement!.contains(e.target as Node)) to(0, 220); };
    el.addEventListener("touchstart", start, { passive: true }); el.addEventListener("touchmove", over, { passive: false });
    el.addEventListener("touchend", end, { passive: false }); el.addEventListener("touchcancel", end);
    document.addEventListener("touchstart", away, { passive: true });
    return () => { clearTimeout(timer); document.removeEventListener("touchstart", away); };
  }, [r.id, r.act]);
  const open = async () => {
    if (held.current) { held.current = false; return; }
    if (x.current) { x.current = 0; card.current!.style.transition = "transform 220ms"; card.current!.style.transform = ""; return; }
    if (!r.saved) { host.openChat(r.id); return; }
    setWait(true); try { await host.openSaved(r.id, "chat"); } finally { setWait(false); }
  };
  return (
    <div class="ph-row-w">
      {r.act && <button type="button" class="ph-row-act" tabIndex={-1} aria-hidden="true" onClick={() => settleChats([r.id])}>{DoneIcon}<span>{r.live ? "Stop" : "Settle"}</span></button>}
      <button type="button" ref={card} class={"ph-row" + (r.unread ? " unread" : "") + (r.asking ? " wants" : "") + (wait ? " wait" : "") + (plainRow ? " slim" : "")} data-id={r.id}
        onClick={() => void open()} onContextMenu={(e) => { e.preventDefault(); if (!held.current) act(r); }}>
        {!plainRow && <ProjectBadgeMark badge={r.badge} size="xl" />}
        <span class="ph-row-t">
          <span class="ph-row-1"><b>{name}</b>{!(r.live && !r.asking) && <time>{r.wake || r.age}</time>}</span>
          <span class="ph-row-2">
            {r.live && !r.asking && <Stars variant="mini" size={16} />}
            <span class="ph-row-s">{said || (plainRow ? "Closed" : r.projectName)}</span>
            {(r.unread || r.asking) && <i class="ph-dot" role="img" aria-label={r.asking ? "Needs an answer" : "Unread"} />}
          </span>
        </span>
      </button>
    </div>
  );
});
