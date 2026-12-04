/* Find in this chat (Command+F): a bar that comes down from the top of the conversation, the words looked for, how
   many there are ("3 of 12") and the way up and down between them. Enter goes to the next, Shift+Enter to the one
   before, Escape closes. After T3 Code's thread find (MIT; see THIRD_PARTY.md: ThreadFindBar.tsx, threadFind.ts): the
   chat's rows are searched as they are kept (most of a long chat is not drawn), the one with the match is brought into
   view, and what is drawn is marked with the browser's own highlights (CSS.highlights), so nothing on the page is
   changed to mark it. Case and curly quotes don't matter. */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { cell } from "../store";
import { H } from "./host";
import { frontTl, useTick, type Row } from "./chatStore";
import { revealRow } from "./Timeline";
import { changesClose } from "../changes/Changes";
import { head } from "./Head";
import { MAC, label, labelOf } from "../palette/keys";
import "./find.css";

/* `near`: words around the match wanted (a search result's snippet): the match in the row that has them is the first
   one gone to, once that chat is in front (`chat`) */
type Want = { chat: string; near: string } | null;
export const finder = cell({ open: false, q: "", n: 0, want: null as Want });

export function findOpen(q?: string, want?: { chat: string; near: string }) {
  const f = finder.get();
  changesClose();   /* the tab's drawer holds one at a time */
  head.closeConv();
  finder.set({ open: true, q: q !== undefined ? q : f.q, n: f.n + 1, want: want || null });
  /* a chat that could not be opened (or came back under another name) is not waited for long */
  if (want) setTimeout(() => { const g = finder.get(); if (g.want === want) finder.set({ ...g, want: null }); }, 5000);
}
export function findClose() { const f = finder.get(); if (f.open) finder.set({ ...f, open: false, want: null }); unmark(); }

/* (as long as the words it comes from: a letter that lowercases to two ("İ") is kept, so a match's place in the folded
   words is its place in the drawn ones) */
function lower(s: string) {
  const l = s.toLowerCase();
  return l.length === s.length ? l : s.replace(/[\s\S]/g, (c) => { const x = c.toLowerCase(); return x.length === c.length ? x : c; });
}
const fold = (s: string) => lower(s || "").replace(/[‘’ʼ]/g, "'").replace(/[“”]/g, '"');
/* the words a row shows, as it keeps them */
function textOf(row: Row): string {
  if (row.k === "you") return row.text || "";
  if (row.k === "turn") return (row.parts || []).map((pt: any) => (pt.k === "prose" || pt.k === "tag" || pt.k === "err" || pt.k === "line" ? pt.text || "" : "")).join("\n");
  if (row.k === "card") return (row.title || "") + "\n" + (row.text || "");
  if (row.k === "tag" || row.k === "night") return row.text || "";
  return "";
}
function count(hay: string, q: string) { let n = 0, at = hay.indexOf(q); while (at >= 0) { n++; at = hay.indexOf(q, at + q.length); } return n; }
type Hit = { row: Row; k: number };
function hitsOf(rows: Row[], q: string): Hit[] {
  const out: Hit[] = [], fq = fold(q);
  if (!fq.trim()) return out;
  for (const row of rows) { const n = count(fold(textOf(row)), fq); for (let k = 0; k < n; k++) out.push({ row, k }); }
  return out;
}

/* the browser's highlights over what is drawn: every match, and the one gone to */
const can = typeof CSS !== "undefined" && (CSS as any).highlights && typeof (window as any).Highlight === "function";
function unmark() { if (can) { (CSS as any).highlights.delete("fr-find"); (CSS as any).highlights.delete("fr-find-on"); } }
function mark(q: string, on: Hit | null) {
  if (!can) return;
  const col = document.querySelector("#scroll .col"), fq = fold(q);
  unmark();
  if (!col || !fq.trim()) return;
  const all: Range[] = [], mine: Range[] = [], el = on && ((on.row as any).el as HTMLElement | undefined);
  let k = 0;
  const walk = document.createTreeWalker(col, NodeFilter.SHOW_TEXT);
  for (let node = walk.nextNode() as Text | null; node; node = walk.nextNode() as Text | null) {
    const hay = fold(node.data);
    let at = hay.indexOf(fq);
    if (at < 0) continue;
    const inOn = !!el && el.contains(node);
    while (at >= 0) {
      const r = new Range(); r.setStart(node, at); r.setEnd(node, at + fq.length);
      if (inOn && on && k++ === on.k) mine.push(r); else all.push(r);
      at = hay.indexOf(fq, at + fq.length);
    }
  }
  /* the row's words as drawn may have fewer matches than as kept (a link, a code mark): the last one drawn then */
  if (el && on && !mine.length) { const last = all.filter((r) => el.contains(r.startContainer)).pop(); if (last) { all.splice(all.indexOf(last), 1); mine.push(last); } }
  (CSS as any).highlights.set("fr-find", new (window as any).Highlight(...all));
  if (mine.length) (CSS as any).highlights.set("fr-find-on", new (window as any).Highlight(...mine));
}

/* how far down a drawn row its k-th match is (the last one drawn when it has fewer), so a match deep in a long turn is
   the one brought into view, not the top of the turn */
function depth(el: HTMLElement, fq: string, k: number): number {
  if (!fq.trim()) return 0;
  let n = 0, last: Range | null = null;
  const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
  for (let node = walk.nextNode() as Text | null; node; node = walk.nextNode() as Text | null) {
    const hay = fold(node.data);
    for (let at = hay.indexOf(fq); at >= 0; at = hay.indexOf(fq, at + fq.length)) {
      const r = new Range(); r.setStart(node, at); r.setEnd(node, at + fq.length);
      last = r;
      if (n++ === k) return r.getBoundingClientRect().top - el.getBoundingClientRect().top;
    }
  }
  return last ? last.getBoundingClientRect().top - el.getBoundingClientRect().top : 0;
}

const UP =<svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 7.5 6 4.5l3 3" /></svg>;
const DN = <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 4.5 6 7.5l3-3" /></svg>;
const X = <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><path d="M2 2l6 6M8 2l-6 6" /></svg>;

export function FindBar() {
  useTick();
  const f = finder.use(), tl = frontTl();
  const [q, setQ] = useState(f.q), [at, setAt] = useState(-1), [v, setV] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  const hits = f.open && tl ? hitsOf(tl.rows, q) : [];
  const cur = at >= 0 && at < hits.length ? hits[at] : null;

  /* opened (again): the words asked for, the keyboard in the box with them chosen */
  useEffect(() => { if (!f.open) return; setQ(f.q); setAt(-1); requestAnimationFrame(() => { if (input.current) { input.current.focus(); input.current.select(); } }); }, [f.n]);
  /* the chat's rows changed (it grew, or another chat came to the front): counted again */
  useEffect(() => { if (!tl || !f.open) return; const on = () => setV((x) => x + 1); tl.subs.add(on); return () => { tl.subs.delete(on); }; }, [tl, f.open]);
  /* the first match gone to: the one a search result named, else the newest */
  useEffect(() => {
    if (!f.open || !tl) return;
    if (f.want && f.want.chat !== H.current) return;   /* that chat is still being opened */
    if (at >= 0 && at < hits.length) return;
    if (!hits.length) { setAt(-1); return; }
    let i = hits.length - 1;
    if (f.want) {
      const near = fold(f.want.near.replace(/…/g, "")).trim(), bit = near.slice(Math.max(0, near.length / 2 - 15), near.length / 2 + 15);
      const j = bit ? hits.findIndex((h) => fold(textOf(h.row)).replace(/\s+/g, " ").includes(bit.replace(/\s+/g, " "))) : -1;
      if (j >= 0) i = j;
      finder.set({ ...finder.get(), want: null });
    }
    setAt(i);
  }, [f.open, f.want, H.current, q, tl, v, hits.length]);
  /* gone to: brought into view, then marked once drawn */
  useLayoutEffect(() => { if (cur) { const k = cur.k, fq = fold(q); revealRow(cur.row, (el) => depth(el, fq, k)); } }, [cur && cur.row, cur && cur.k]);
  useEffect(() => {
    if (!f.open) { unmark(); return; }
    let raf = 0;
    const paint = () => { cancelAnimationFrame(raf); raf = requestAnimationFrame(() => mark(q, cur)); };
    paint(); const t = setTimeout(paint, 120);
    const sc = document.getElementById("scroll");
    if (sc) sc.addEventListener("scroll", paint, { passive: true });
    return () => { clearTimeout(t); cancelAnimationFrame(raf); if (sc) sc.removeEventListener("scroll", paint); };
  }, [f.open, q, cur, v]);
  useEffect(() => () => unmark(), []);

  if (!f.open || !H.current) return null;
  const step = (d: number) => { if (!hits.length) return; setAt(((at < 0 ? (d > 0 ? -1 : 0) : at) + d + hits.length) % hits.length); };
  const key = (e: KeyboardEvent) => {
    if (e.isComposing) return;
    if (e.key === "Enter") { e.preventDefault(); step(e.shiftKey ? -1 : 1); }
    else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); findClose(); }
  };
  const none = q.trim() && !hits.length;
  return (
    <div class="find-bar" role="search" aria-label="Find in this chat">
      <svg class="find-ico" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><circle cx="7" cy="7" r="4.5" /><path d="M10.5 10.5 14 14" /></svg>
      <input ref={input} value={q} maxLength={200} placeholder={"Find in this chat  ·  " + labelOf("searchAll") + " for every chat"} spellcheck={false} aria-label="Find in this chat"
        onInput={(e) => { setQ((e.target as HTMLInputElement).value); setAt(-1); }} onKeyDown={key} />
      <span class={"find-n" + (none ? " none" : "")} aria-live="polite">{!q.trim() ? "" : none ? "None" : (at >= 0 ? at + 1 : 0) + " of " + hits.length}</span>
      <button class="find-b" title={"Previous (" + (MAC ? "⇧↵" : "Shift+Enter") + ")"} aria-label="Previous match" disabled={!hits.length} onClick={() => step(-1)}>{UP}</button>
      <button class="find-b" title="Next (↵)" aria-label="Next match" disabled={!hits.length} onClick={() => step(1)}>{DN}</button>
      <button class="find-b" title={"Close (" + label("esc") + ")"} aria-label="Close find" onClick={findClose}>{X}</button>
          </div>
  );
}
