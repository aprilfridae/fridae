import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { cell } from "../store";
import { H } from "./host";
import { frontTl, loadOlder, tlOf, useTick, type Row } from "./chatStore";
import { revealRow } from "./Timeline";
import { holdOpen } from "./Settled";
import { changesClose } from "../changes/Changes";
import { head } from "./Head";
import { MAC, label, labelOf } from "../palette/keys";
import "./find.css";

type Want = { chat: string; near: string } | null;
export const finder = cell({ open: false, q: "", n: 0, want: null as Want });

export function findOpen(q?: string, want?: { chat: string; near: string }) {
  const f = finder.get();
  changesClose(); head.closeConv();
  finder.set({ open: true, q: q !== undefined ? q : f.q, n: f.n + 1, want: want || null });
  if (want) setTimeout(() => { const g = finder.get(); if (g.want === want) finder.set({ ...g, want: null }); }, 5000);
}
export function findClose() { const f = finder.get(); if (f.open) finder.set({ ...f, open: false, want: null }); unmark(); }

function lower(s: string) {
  const l = s.toLowerCase();
  return l.length === s.length ? l : s.replace(/[\s\S]/g, (c) => { const x = c.toLowerCase(); return x.length === c.length ? x : c; });
}
const fold = (s: string) => lower(s || "").replace(/[‘’ʼ]/g, "'").replace(/[“”]/g, '"');

function textOf(row: Row): string {
  if (row.k === "you" || row.k === "tag" || row.k === "night") return row.text || "";
  if (row.k === "turn") return (row.parts || []).map((pt: any) => (["prose", "tag", "err", "line"].includes(pt.k) ? pt.text || "" : "")).join("\n");
  if (row.k === "card") return `${row.title || ""}\n${row.text || ""}`;
  return "";
}

type Hit = { row: Row; k: number };
function hitsOf(rows: Row[], q: string): Hit[] {
  const out: Hit[] = [], fq = fold(q);
  if (!fq.trim()) return out;
  for (const row of rows) {
    const hay = fold(textOf(row));
    for (let k = 0, at = hay.indexOf(fq); at >= 0; k++, at = hay.indexOf(fq, at + fq.length)) out.push({ row, k });
  }
  return out;
}

const can = typeof CSS !== "undefined" && (CSS as any).highlights && typeof (window as any).Highlight === "function";
function unmark() { if (can) { (CSS as any).highlights.delete("fr-find"); (CSS as any).highlights.delete("fr-find-on"); } }

function walkMatches(root: Node, fq: string, visit: (r: Range, node: Text) => boolean | void) {
  const walk = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let node = walk.nextNode() as Text | null; node; node = walk.nextNode() as Text | null) {
    const hay = fold(node.data);
    for (let at = hay.indexOf(fq); at >= 0; at = hay.indexOf(fq, at + fq.length)) {
      const r = new Range(); r.setStart(node, at); r.setEnd(node, at + fq.length);
      if (visit(r, node) === true) return;
    }
  }
}

function mark(sc: HTMLElement | null, q: string, on: Hit | null) {
  if (!can) return;
  const col = sc?.querySelector(".col"), fq = fold(q);
  unmark();
  if (!col || !fq.trim()) return;
  const all: Range[] = [], mine: Range[] = [], el = (on?.row as any)?.el as HTMLElement | undefined;
  let k = 0;
  walkMatches(col, fq, (r, node) => { if (el && el.contains(node) && on && k++ === on.k) mine.push(r); else all.push(r); });
  if (el && on && !mine.length) {
    const last = all.filter((r) => el.contains(r.startContainer)).pop();
    if (last) { all.splice(all.indexOf(last), 1); mine.push(last); }
  }
  (CSS as any).highlights.set("fr-find", new (window as any).Highlight(...all));
  if (mine.length) (CSS as any).highlights.set("fr-find-on", new (window as any).Highlight(...mine));
}

function depth(el: HTMLElement, fq: string, k: number): number {
  if (!fq.trim()) return 0;
  let n = 0, last: Range | null = null, hit: Range | null = null;
  walkMatches(el, fq, (r) => { last = r; if (n++ === k) { hit = r; return true; } });
  const chosen = hit || last;
  return chosen ? chosen.getBoundingClientRect().top - el.getBoundingClientRect().top : 0;
}

const UP = <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 7.5 6 4.5l3 3" /></svg>;
const DN = <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3 4.5 6 7.5l3-3" /></svg>;
const X = <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><path d="M2 2l6 6M8 2l-6 6" /></svg>;

export function FindBar({ chatId, onClose }: { chatId?: string; onClose?: () => void }) {
  useTick();
  const regular = finder.use(), id = chatId || H.current;
  const f = chatId ? { open: true, q: "", n: 0, want: null } : regular;
  const scrollId = chatId ? "agent-scroll" : "scroll", close = onClose || findClose;
  const p = chatId && H.agents.get(chatId);
  const tl = chatId ? (p ? tlOf(p) : null) : frontTl();
  const [q, setQ] = useState(f.q), [at, setAt] = useState(-1), [v, setV] = useState(0);
  const input = useRef<HTMLInputElement>(null);
  // Search reaches the full transcript only when explicitly requested.
  const earlier = f.open && q.trim() && tl?.rows.find((r) => r.k === "earlier");
  useEffect(() => {
    if (!earlier || earlier.failed) return;
    const timer = setTimeout(() => { void loadOlder(earlier); }, 120);
    return () => clearTimeout(timer);
  }, [earlier, q]);
  const hits = f.open && tl ? hitsOf(tl.rows, q) : [], cur = at >= 0 && at < hits.length ? hits[at] : null;

  useEffect(() => { if (f.open) { setQ(f.q); setAt(-1); requestAnimationFrame(() => { input.current?.focus(); input.current?.select(); }); } }, [f.n]);
  useEffect(() => { if (!tl || !f.open) return; const on = () => setV((x) => x + 1); tl.subs.add(on); return () => { tl.subs.delete(on); }; }, [tl, f.open]);
  useEffect(() => {
    if (!f.open || !tl || (earlier && !earlier.failed) || (f.want && f.want.chat !== id) || (at >= 0 && at < hits.length)) return;
    if (!hits.length) { setAt(-1); return; }
    let i = hits.length - 1;
    if (f.want) {
      const near = fold(f.want.near.replace(/…/g, "")).trim();
      const bit = near.slice(Math.max(0, near.length / 2 - 15), near.length / 2 + 15).replace(/\s+/g, " ");
      const j = bit ? hits.findIndex((h) => fold(textOf(h.row)).replace(/\s+/g, " ").includes(bit)) : -1;
      if (j >= 0) i = j;
      finder.set({ ...finder.get(), want: null });
    }
    setAt(i);
  }, [f.open, f.want, id, q, tl, v, hits.length]);

  useLayoutEffect(() => (f.open ? holdOpen() : undefined), [f.open]);
  useLayoutEffect(() => { if (cur) { const k = cur.k, fq = fold(q); revealRow(scrollId, cur.row, (el) => depth(el, fq, k)); } }, [cur?.row, cur?.k]);
  useEffect(() => {
    if (!f.open) { unmark(); return; }
    let raf = 0;
    const sc = document.getElementById(scrollId);
    const paint = () => { cancelAnimationFrame(raf); raf = requestAnimationFrame(() => mark(sc, q, cur)); };
    paint(); const t = setTimeout(paint, 120);
    sc?.addEventListener("scroll", paint, { passive: true });
    return () => { clearTimeout(t); cancelAnimationFrame(raf); sc?.removeEventListener("scroll", paint); };
  }, [f.open, q, cur, v]);
  useEffect(() => () => unmark(), []);

  if (!f.open || !id) return null;
  const step = (d: number) => { if (hits.length) setAt(((at < 0 ? (d > 0 ? -1 : 0) : at) + d + hits.length) % hits.length); };
  const key = (e: KeyboardEvent) => {
    if (e.isComposing) return;
    if (e.key === "Enter") { e.preventDefault(); step(e.shiftKey ? -1 : 1); }
    else if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); close(); }
  };
  const none = q.trim() && !hits.length;
  return (
    <div class="find-bar" role="search" aria-label="Find in this chat">
      <svg class="find-ico" width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><circle cx="7" cy="7" r="4.5" /><path d="M10.5 10.5 14 14" /></svg>
      <input ref={input} value={q} maxLength={200} placeholder={`Find in this chat  ·  ${labelOf("searchAll")} for every chat`} spellcheck={false} aria-label="Find in this chat"
        onInput={(e) => { setQ((e.target as HTMLInputElement).value); setAt(-1); }} onKeyDown={key} />
      <span class={"find-n" + (none ? " none" : "")} aria-live="polite">{!q.trim() ? "" : earlier && !earlier.failed ? "Searching…" : none ? "None" : `${at >= 0 ? at + 1 : 0} of ${hits.length}`}</span>
      <button class="find-b" title={`Previous (${MAC ? "⇧↵" : "Shift+Enter"})`} aria-label="Previous match" disabled={!hits.length} onClick={() => step(-1)}>{UP}</button>
      <button class="find-b" title="Next (↵)" aria-label="Next match" disabled={!hits.length} onClick={() => step(1)}>{DN}</button>
      <button class="find-b" title={`Close (${label("esc")})`} aria-label="Close find" onClick={close}>{X}</button>
    </div>
  );
}
