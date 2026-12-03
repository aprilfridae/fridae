/* The Learned chip under a reply (docs/superpowers/specs/2026-12-02-learning-loop-design.md section 5): after the
   learning reviewer ran (app-rs/src/learning), a quiet pill says what it saved ("Learned 2 things") or, with "Ask me
   first", what waits ("2 things to learn", with a small warn dot). Pressed, the pill itself becomes the card: the card
   takes its place with the same top-left corner, its outline grows from the pill's rectangle to its own (the round
   ends easing to 12px), its fill and border go from the pill's to its own, the pill's words fade with a slight blur
   where they were while the card's heading and rows come in from that corner, and the reply below moves with its
   height (420 ms, cubic-bezier(.32,.72,0,1)). Closing runs it backwards in 340 ms and hands back to the pill, focused.
   The pill and the card never show at once. With reduced motion it simply swaps.
   Each row: what kind of thing it is, the line, the user's own words it came from, and Open with Undo (Redo once
   undone), or Save and Skip while it waits. The app keeps the event on the chat (`learned`), and a press's outcome as
   `learned_item`, so a chat opened again shows what was decided. */
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { openSetup } from "../windows";
import { touch, type Row } from "./chatStore";
import "./learned.css";

type Item = { id: string; kind: string; title: string; summary: string; because?: string; status: string; entry?: string; undo?: string; path?: string; flag?: string; why?: string; busy?: boolean };
export type Learned = { review: string; items: Item[]; by?: string; ask?: boolean; asked?: boolean; nothing?: boolean; quiet?: boolean; error?: string; source?: boolean; open?: boolean };

const EASE = "cubic-bezier(.32,.72,0,1)";
const still = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

const svg = (d: any) => <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">{d}</svg>;
const SPARK = svg(<><path d="M7 2.5l1.1 3.2 3.2 1.1-3.2 1.1L7 11.1 5.9 7.9 2.7 6.8l3.2-1.1z" /><path d="M12 10.2l.5 1.4 1.4.5-1.4.5-.5 1.4-.5-1.4-1.4-.5 1.4-.5z" /></>);
const CHEV = <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4.5 2.5L8 6l-3.5 3.5" /></svg>;
const CLOSE = <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" /></svg>;
const MARKS: Record<string, any> = {
  note: svg(<><path d="M4 2h5.5L12 4.5V14H4z" /><path d="M9.5 2v2.5H12M6 8h4M6 10.5h3" /></>),
  rule: svg(<path d="M3 4.5h10M3 8h10M3 11.5h6.5" />),
  profile: svg(<><circle cx="8" cy="5.5" r="2.5" /><path d="M3 13.5c1-2.6 2.9-3.9 5-3.9s4 1.3 5 3.9" /></>),
  skill_patch: svg(<><path d="M3 13l2.6-.6 7-7-2-2-7 7z" /><path d="M9.3 4.7l2 2" /></>),
  skill_new: SPARK,
};
const KIND: Record<string, string> = { note: "Note", rule: "Rule", profile: "About you", skill_patch: "Skill updated", skill_new: "New skill" };
const FLAG = svg(<path d="M4 14V3h7l-1.4 2.5L11 8H4" />);

const live = (it: Item) => it.status === "saved";
const waiting = (it: Item) => it.status === "pending";
const things = (n: number) => n + (n === 1 ? " thing" : " things");

/* the chip's own words */
function chipWords(l: Learned): { text: string; warn: boolean } {
  const wait = l.items.filter(waiting).length, saved = l.items.filter(live).length;
  if (wait) return { text: things(wait) + " to learn", warn: true };
  if (saved) return { text: "Learned " + things(saved), warn: false };
  if (l.items.some((it) => it.status === "undone")) return { text: "Undone", warn: false };
  return { text: "Learned from this chat", warn: false };
}
/* the line itself, without the "Note for this game:" lead the kind mark already says */
function line(it: Item) {
  const at = it.summary.indexOf(": ");
  return at > 0 ? it.summary.slice(at + 2) : it.summary || it.title;
}
function kindWord(it: Item, p: any) {
  const k = KIND[it.kind] || "Learned";
  const game = /for this game:/i.test(it.summary) && p && p.project && p.project.name;
  return game ? k + " · " + p.project.name : k;
}

/* ---------- the app's events ---------- */
/* a review's result: on the reply it followed (a quiet one, after a due review that found nothing, is not shown) */
export function learnedEvent(p: any, e: any) {
  if (e.quiet) return;
  const row: Row | null = p.lastTurn || p.turn;
  if (!row) return;
  const items: Item[] = (Array.isArray(e.items) ? e.items : []).map((x: any) => ({ id: String(x.id || ""), kind: String(x.kind || ""), title: String(x.title || ""), summary: String(x.summary || x.title || ""), because: x.because ? String(x.because) : "", status: String(x.status || "saved"), entry: x.entry || undefined, path: x.path || undefined, flag: x.flag || undefined }));
  row.learned = { review: String(e.review || ""), items, by: e.by || "", ask: !!e.ask, asked: !!e.asked, nothing: !!e.nothing && !items.length, error: e.error || "", source: !!e.source, open: false } as Learned;
  touch(row);
}
/* a press's outcome, from this window or another (`learned_item`) */
export function learnedItem(p: any, e: any) {
  for (const row of [p.lastTurn, ...(p.tl ? p.tl.rows : [])] as Row[]) {
    const l: Learned | undefined = row && row.learned;
    if (!l || l.review !== e.review) continue;
    const it = l.items.find((x) => x.id === e.item);
    if (!it) return;
    it.status = e.status || it.status;
    if (e.entry) it.entry = e.entry;
    if (e.undo_entry) it.undo = e.undo_entry;
    if (e.path) it.path = e.path;
    it.why = ""; touch(row);
    return;
  }
}

/* ---------- the chip and its card ---------- */
export function LearnedChip({ row }: { row: Row }) {
  const l: Learned | undefined = row.learned;
  const wrap = useRef<HTMLDivElement>(null), chip = useRef<HTMLButtonElement>(null), card = useRef<HTMLDivElement>(null);
  const [, redraw] = useState(0);
  const morphing = useRef<null | { open: boolean; from: DOMRect; h0: number; pill: { bg: string; bc: string } }>(null);
  /* the morph runs once the card (or the pill) is drawn in the other's place */
  useLayoutEffect(() => {
    const m = morphing.current; morphing.current = null;
    if (!m) return;
    const w = wrap.current, c = card.current, ch = chip.current;
    if (!w) return;
    w.getAnimations({ subtree: true }).forEach((a) => a.finish());
    if (m.open && c) {
      const r = c.getBoundingClientRect(), z = r.width / (c.offsetWidth || r.width) || 1;
      const cw = m.from.width / z, chh = m.from.height / z, fw = c.offsetWidth, fh = c.offsetHeight;
      const ks = getComputedStyle(c), full = { backgroundColor: ks.backgroundColor, borderColor: ks.borderTopColor };
      const shut = `inset(0px ${Math.max(0, fw - cw)}px ${Math.max(0, fh - chh)}px 0px round ${chh / 2}px)`, wide = "inset(0px 0px 0px 0px round 12px)";
      c.animate([{ clipPath: shut, backgroundColor: m.pill.bg, borderColor: m.pill.bc }, { clipPath: wide, ...full }], { duration: 420, easing: EASE });
      w.animate([{ height: m.h0 + "px" }, { height: w.offsetHeight + "px" }], { duration: 420, easing: EASE });
      const ghost = c.querySelector<HTMLElement>(".lc-ghost"), inner = c.querySelector<HTMLElement>(".lc-in");
      if (ghost) ghost.animate([{ opacity: 1, filter: "blur(0)", transform: "none" }, { opacity: 0, filter: "blur(4px)", transform: "translateY(-3px) scale(.96)" }], { duration: 160, easing: "ease-out", fill: "forwards" });
      if (inner) inner.animate([{ opacity: 0, filter: "blur(3px)", transform: "translate(-6px, -4px) scale(.98)" }, { opacity: 1, filter: "blur(0)", transform: "none" }], { duration: 300, delay: 90, easing: EASE, fill: "backwards" });
      c.focus({ preventScroll: true });
    } else if (!m.open && ch) {
      ch.focus({ preventScroll: true });
    }
  });
  if (!l) return null;
  const p = row.p;
  if (l.nothing || (l.error && !l.items.length)) {
    if (!l.asked && !l.source) return null;
    return <div class="learn"><span class="learn-none">{SPARK}{l.error ? l.error : l.source ? "No skill was saved from that source" : "Reviewed this chat · nothing new to save"}</span></div>;
  }
  if (!l.items.length) return null;
  const words = chipWords(l);

  const open = () => {
    const ch = chip.current, w = wrap.current;
    if (still() || !ch || !w || !ch.animate) { l.open = true; touch(row); requestAnimationFrame(() => card.current?.focus({ preventScroll: true })); return; }
    const cs = getComputedStyle(ch);
    morphing.current = { open: true, from: ch.getBoundingClientRect(), h0: w.offsetHeight, pill: { bg: cs.backgroundColor, bc: cs.borderTopColor } };
    l.open = true; touch(row);
  };
  const close = () => {
    const c = card.current, w = wrap.current;
    if (still() || !c || !w || !c.animate) { l.open = false; touch(row); requestAnimationFrame(() => chip.current?.focus()); return; }
    w.getAnimations({ subtree: true }).forEach((a) => a.finish());
    /* backwards, on the card as it is: its outline shrinks to where the pill will be, then the pill takes over */
    const probe = document.createElement("button");
    probe.className = "learn-chip"; probe.style.position = "absolute"; probe.style.visibility = "hidden";
    probe.innerHTML = (chip.current?.innerHTML) || ""; w.appendChild(probe);
    const pr = probe.getBoundingClientRect(), ps = getComputedStyle(probe), pill = { backgroundColor: ps.backgroundColor, borderColor: ps.borderTopColor };
    const z = c.getBoundingClientRect().width / (c.offsetWidth || 1) || 1, cw = pr.width / z, chh = pr.height / z;
    probe.remove();
    const fw = c.offsetWidth, fh = c.offsetHeight, ks = getComputedStyle(c);
    const shut = `inset(0px ${Math.max(0, fw - cw)}px ${Math.max(0, fh - chh)}px 0px round ${chh / 2}px)`, wide = "inset(0px 0px 0px 0px round 12px)";
    const a = c.animate([{ clipPath: wide, backgroundColor: ks.backgroundColor, borderColor: ks.borderTopColor }, { clipPath: shut, ...pill }], { duration: 340, easing: EASE, fill: "forwards" });
    w.animate([{ height: w.offsetHeight + "px" }, { height: chh + "px" }], { duration: 340, easing: EASE, fill: "forwards" });
    const inner = c.querySelector<HTMLElement>(".lc-in"), ghost = c.querySelector<HTMLElement>(".lc-ghost");
    if (inner) inner.animate([{ opacity: 1, filter: "blur(0)", transform: "none" }, { opacity: 0, filter: "blur(3px)", transform: "translate(-6px, -4px) scale(.98)" }], { duration: 160, easing: "ease-in", fill: "forwards" });
    if (ghost) ghost.animate([{ opacity: 0, filter: "blur(4px)", transform: "translateY(-3px) scale(.96)" }, { opacity: 1, filter: "blur(0)", transform: "none" }], { duration: 200, delay: 140, easing: "ease-out", fill: "both" });
    a.onfinish = () => { w.getAnimations({ subtree: true }).forEach((x) => x.cancel()); morphing.current = { open: false, from: pr, h0: 0, pill: { bg: "", bc: "" } }; l.open = false; touch(row); };
  };

  /* a press on a row: Undo, Redo, Save or Skip, through the app (app-rs/src/server.rs, learning loop routes) */
  const act = async (it: Item, what: "undo" | "redo" | "save" | "skip") => {
    if (it.busy) return;
    it.busy = true; it.why = ""; redraw((n) => n + 1);
    const base = { chat: p && p.id, review: l.review, item: it.id };
    let r: any = null;
    try {
      r = what === "save" || what === "skip" ? await api("/api/learning/decide", { ...base, id: it.id, action: what })
        : await api("/api/learning/item-undo", { ...base, entry: what === "redo" ? it.undo : it.entry, redo: what === "redo" });
    } catch (e) { r = null; }
    it.busy = false;
    if (r && r.ok) {
      if (what === "undo") { it.status = "undone"; it.undo = r.undo || it.undo; }
      else if (what === "redo") { it.status = "saved"; if (r.undo) it.entry = r.undo; }
      else if (what === "save") { it.status = r.status || "saved"; if (r.entry) it.entry = r.entry; if (r.path) it.path = r.path; }
      else it.status = "rejected";
    } else {
      it.why = r && r.why === "Changed since" ? "Changed since. Open it to undo by hand." : (r && (r.why || r.error)) || "That didn't work. Try again.";
    }
    touch(row);
  };
  const openIt = (it: Item) => {
    if (it.kind === "profile") { openSetup("knowledge"); setTimeout(() => document.getElementById("set-about-you")?.scrollIntoView({ block: "start", behavior: "smooth" }), 350); return; }
    if (it.path) api("/api/reveal", { path: it.path }).then((x: any) => { if (!x || !x.ok) { it.why = "That file isn't there any more."; touch(row); } }, () => {});
  };
  const settings = () => { openSetup("knowledge"); setTimeout(() => document.getElementById("set-learning")?.scrollIntoView({ block: "start", behavior: "smooth" }), 350); };

  const wait = l.items.some(waiting) || (l.ask && l.items.every((it) => it.status !== "saved" && it.status !== "undone"));
  return (
    <div class="learn" ref={wrap}>
      {!l.open && (
        <button class="learn-chip" ref={chip} aria-expanded="false" onClick={open} title={wait ? "See what Fridae wants to remember from this chat" : "See what Fridae learned from this chat"}>
          {words.warn ? <span class="wait" aria-hidden="true" /> : SPARK}{words.text}{CHEV}
        </button>
      )}
      {l.open && (
        <div class="learn-card" ref={card} tabIndex={-1} role="region" aria-label="Learned from this chat" onKeyDown={(e) => { if (e.key === "Escape") { e.stopPropagation(); close(); } }}>
          {/* the pill's words, where they were, fading out as the card comes (and back in as it goes) */}
          <span class="lc-ghost" aria-hidden="true">{words.warn ? <span class="wait" /> : SPARK}{words.text}{CHEV}</span>
          <div class="lc-in">
            <div class="lc-head"><h4>{SPARK}{wait ? "Fridae wants to remember" : "Learned from this chat"}</h4><button class="lc-x" aria-label="Close" title="Close" onClick={close}>{CLOSE}</button></div>
            <ul class="lc-items">
              {l.items.map((it) => (
                <li class={"lc-item" + (it.status === "undone" || it.status === "rejected" ? " undone" : "")} key={it.id}>
                  <span class="lc-kind" title={KIND[it.kind] || ""}>{MARKS[it.kind] || SPARK}</span>
                  <div class="lc-text">
                    <b><span class="k">{kindWord(it, p)}</span>{line(it)}</b>
                    {it.because && <q>{it.because}</q>}
                    {it.flag && <span class="flag">{FLAG}{it.flag.replace(/^may contradict /, "May contradict “") + (it.flag.startsWith("may contradict ") ? "”" : "")}</span>}
                    {it.why && <span class="lc-why" role="status">{it.why}</span>}
                  </div>
                  <div class="lc-acts">
                    {waiting(it) ? <>
                      <button class="pill sm" disabled={it.busy} onClick={() => act(it, "skip")}>Skip</button>
                      <button class="pill sm main" disabled={it.busy} onClick={() => act(it, "save")}>Save</button>
                    </> : it.status === "rejected" ? <span class="lc-said">Skipped</span>
                      : it.status === "undone" ? <>
                        <span class="lc-said">Undone</span>
                        {it.undo && <button class="pill sm" disabled={it.busy} onClick={() => act(it, "redo")}>Redo</button>}
                      </> : <>
                        {(it.path || it.kind === "profile") && <button class="pill sm" onClick={() => openIt(it)}>Open</button>}
                        {it.entry && <button class="pill sm" disabled={it.busy} onClick={() => act(it, "undo")}>Undo</button>}
                      </>}
                  </div>
                </li>
              ))}
            </ul>
            <div class="lc-foot"><span>{l.source ? "Saved from the source you gave" : "Reviewed by " + (l.by || "the chat's AI") + (wait ? " · waits 30 days" : "")}</span><button class="linkish" onClick={settings}>Learning settings</button></div>
          </div>
        </div>
      )}
    </div>
  );
}
