/* /btw: a side question while a chat works, answered aside (app-rs Agent::btw, as Claude Code's /btw): the answer
   grows out of the message box (Sprout.tsx) and never joins the chat, and the work goes on. Each question stays in
   the card, newest last, until Clear. Picking "/btw" from the command menu or sending "/btw" opens the card immediately;
   closing it with its close button, a press outside the box, or Esc clears an untouched bare "/btw" in the box. */
import { useEffect, useLayoutEffect, useRef } from "preact/hooks";
import { api } from "../api";
import { H } from "./host";
import { C, fit } from "./compose";
import { poke } from "./chatStore";
import { md } from "./md";
import { wireChips } from "./appTools";
import { Sprout } from "./Sprout";

type Item = { bid: string; question: string; state: "asking" | "done" | "failed"; answer?: string; error?: string };
export type BtwState = { open: boolean; items: Item[] };

const of = (p: any): BtwState => (p.btw ||= { open: false, items: [] });

/* an answer (or the question being asked) from the app */
export function btwEvent(p: any, e: any, live = false) {
  const b = of(p), at = b.items.findIndex((x) => x.bid === e.bid);
  if (at < 0) {
    if (e.state !== "asking") return;
    b.items.push({ bid: e.bid, question: e.question || "", state: "asking" });
    if (live && p.id === H.current) b.open = true;
  } else {
    b.items[at] = { ...b.items[at], state: e.state, answer: e.answer, error: e.error };
  }
}
export function openBtw(p: any) {
  if (!p) return false;
  const b = of(p);
  if (!b.open) { b.open = true; poke(); }
  return true;
}
/* "/btw <question>": asked; "/btw" alone: the card again. `again` puts the question back in the message box when it
   could not be asked (the box is cleared as the question goes). */
export function askBtw(p: any, question: string, again?: (question: string) => void) {
  const b = of(p);
  b.open = true; poke();
  if (!question) return;
  const failed = (why?: string) => {
    if (!b.items.length && b.open) { b.open = false; poke(); }
    H.say(why || "The side question couldn't be asked.");
    if (again) again(question);
  };
  api("/api/btw", { agent: p.id, question }).then((r) => { if (!r || !r.ok) failed(r && typeof r.error === "string" ? r.error : ""); }, () => failed());
}
export function closeBtw(p: any) {
  if (p && p.btw && p.btw.open) {
    p.btw.open = false;
    if (H.agents.get(H.current) === p && C.box && /^\/btw\s*$/i.test(C.box.value)) {
      C.box.value = "";
      fit();
    } else {
      poke();
    }
    return true;
  }
  return false;
}
export function closeAllBtw() {
  let closed = false;
  for (const p of H.agents.values()) {
    if (closeBtw(p)) closed = true;
  }
  return closed;
}
export const btwOpen = (p: any) => !!(p && p.btw && p.btw.open);

/* one answer: its markdown, with its links and chips working (the chat's own words get the same, Rows.tsx) */
function Answer({ text, from }: { text: string; from: string }) {
  const ref = useRef<HTMLDivElement>(null);
  const cleaned = String(text || "")
    .replace(/^[ \t]*<!--\s*GOAL_(?:COMPLETE|CANCELLED)\s*-->[ \t]*(?:\r?\n|$)/gim, "")
    .replace(/[ \t]*<!--\s*GOAL_(?:COMPLETE|CANCELLED)\s*-->[ \t]*/gi, "")
    .trimEnd();
  useLayoutEffect(() => { ref.current!.innerHTML = md(cleaned); wireChips(ref.current!, from); }, [cleaned, from]);
  return <div class="btw-a md" ref={ref} />;
}

export function BtwCard({ p, hide }: { p: any; hide: boolean }) {
  const list = useRef<HTMLDivElement>(null);
  const b: BtwState = (p && p.btw) || { open: false, items: [] };
  const armed = !!p && b.open;
  const open = armed && !hide;
  /* the newest answer in view */
  useEffect(() => { if (open && list.current) list.current.scrollTop = list.current.scrollHeight; }, [open, b.items.length, b.items.map((x) => x.state).join()]);
  /* a press outside the message box closes it (even while hidden behind a menu or slash list) */
  useEffect(() => {
    if (!armed) return;
    const away = (ev: MouseEvent) => { const c = document.querySelector(".composer"); if (c && !ev.composedPath().includes(c)) closeBtw(p); };
    document.addEventListener("mousedown", away, true);
    return () => document.removeEventListener("mousedown", away, true);
  }, [armed, p && p.id]);
  /* Esc, from anywhere in the chat, closes it; but a menu, the commands or a window that is open has the key first,
     and a field being typed in (rename, find) keeps it. This looks before the page's own Escape closes any menu, so
     one press never closes both. */
  useEffect(() => {
    if (!open) return;
    const esc = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape" || ev.isComposing || ev.defaultPrevented) return;
      const b = document.body.classList, t = ev.target as Element | null, c = document.querySelector(".composer");
      if (b.contains("setup") || b.contains("usage") || b.contains("pd-open")) return;
      if (C.pop || document.querySelector("#slash-wrap.on .slash, .menu.on")) return;
      if (t && t.closest && t.closest("input, select, [contenteditable]") && !(c && c.contains(t))) return;
      if (closeBtw(p)) { ev.preventDefault(); ev.stopPropagation(); }
    };
    document.addEventListener("keydown", esc, true);
    return () => document.removeEventListener("keydown", esc, true);
  }, [open, p && p.id]);
  return (
    <Sprout open={open} id="btw-wrap" cls="btw">
      <div class="btw-card" role="region" aria-label="Side questions">
        <div class="btw-head">
          <span class="btw-title">By the way</span>
          <span class="btw-sub">Answered aside. The work goes on, and none of this joins the chat.</span>
          {b.items.length > 0 && <button class="linkish" id="btw-clear" onClick={() => { b.items = []; closeBtw(p); }}>Clear</button>}
          <button class="btw-x" id="btw-close" aria-label="Close side questions" title="Close" onClick={() => closeBtw(p)}><svg width="10" height="10" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M1.5 1.5l6 6M7.5 1.5l-6 6" /></svg></button>
        </div>
        <div class="btw-list" ref={list}>
          {b.items.length === 0 ? (
            <div class="btw-empty">No side questions yet. Type after <code>/btw</code> and press Enter to ask one.</div>
          ) : b.items.map((x) => (
            <div class="btw-item" key={x.bid}>
              <div class="btw-q">{x.question}</div>
              {x.state === "asking" && <div class="btw-a wait">Thinking<span class="dots" /></div>}
              {x.state === "done" && <Answer text={x.answer || ""} from={p.id} />}
              {x.state === "failed" && <div class="btw-a err">{"No answer: " + (x.error || "something went wrong.")}</div>}
            </div>
          ))}
        </div>
      </div>
    </Sprout>
  );
}
