import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { openSetup } from "../windows";
import { touch, type Row } from "./chatStore";
import { STIFF, DAMP, stepSpring } from "./PullBar";
import { still } from "../motion";
import { followScrollBottom, nudgeScrollBy, syncScrollIfFollowing } from "./Timeline";
import { GuideIcon } from "./ShortsMenus";
import "./learned.css";

const DAMP_CLOSE = Math.ceil(2 * Math.sqrt(STIFF));
type Item = { id: string; kind: string; title: string; summary: string; because?: string; status: string; entry?: string; undo?: string; path?: string; flag?: string; why?: string; busy?: boolean; review?: string };
export type Learned = { review: string; items: Item[]; by?: string; ask?: boolean; asked?: boolean; nothing?: boolean; quiet?: boolean; error?: string; source?: boolean; open?: boolean };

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
  style_guide: <GuideIcon size={14} />,
};
const KIND: Record<string, string> = { note: "Note", rule: "Rule", profile: "About you", skill_patch: "Skill updated", skill_new: "New skill", style_guide: "Style guide" };
const FLAG = svg(<path d="M4 14V3h7l-1.4 2.5L11 8H4" />);

const waiting = (it: Item) => it.status === "pending";
const things = (n: number) => `${n} ${n === 1 ? "thing" : "things"}`;
/* A style guide is never learned: it is saved because a chat was asked to, and its receipt says so. */
const isGuide = (it: Item) => it.kind === "style_guide";
const guideOnly = (l: Learned) => l.items.length > 0 && l.items.every(isGuide);
const guideWords = (l: Learned) => { const n = l.items.filter((it) => it.status === "saved").length; return n > 1 ? n + " style guides saved" : n ? "Style guide saved" : "Style guide removed"; };
function chipWords(l: Learned): { text: string; warn: boolean } {
  const wait = l.items.filter(waiting).length, saved = l.items.filter((it) => it.status === "saved").length;
  if (guideOnly(l) && !wait) return { text: guideWords(l), warn: false };
  return wait ? { text: things(wait) + " to learn", warn: true } : saved ? { text: "Learned " + things(saved), warn: false }
    : { text: l.items.some((it) => it.status === "undone") ? "Undone" : "Learned from this chat", warn: false };
}
const line = (it: Item) => { const at = it.summary.indexOf(": "); return at > 0 ? it.summary.slice(at + 2) : it.summary || it.title; };
const kindWord = (it: Item, p: any) => { const k = KIND[it.kind] || "Learned"; return /for this game:/i.test(it.summary) && p?.project?.name ? `${k} · ${p.project.name}` : k; };

export function learnedEvent(p: any, e: any) {
  if (e.quiet) return;
  const row: Row | null = p.lastTurn || p.turn;
  if (!row) return;
  const rev = String(e.review || "");
  const items: Item[] = (Array.isArray(e.items) ? e.items : []).map((x: any) => ({
    id: String(x.id || ""), kind: String(x.kind || ""), title: String(x.title || ""), summary: String(x.summary || x.title || ""),
    because: x.because ? String(x.because) : "", status: String(x.status || "saved"), entry: x.entry || undefined, path: x.path || undefined, flag: x.flag || undefined,
    review: rev || undefined,
  }));
  const prev = row.learned;
  const incomingGuide = !!e.style_guide_receipt || (items.length > 0 && items.every(isGuide));
  const prevGuide = !!prev && guideOnly(prev);
  if (prev && prev.items.length > 0 && (incomingGuide || prevGuide)) {
    const merged = prev.items.slice();
    for (const it of items) {
      const idx = merged.findIndex((m) => m.id === it.id && (m.review || prev.review) === (it.review || rev));
      if (idx >= 0) merged[idx] = it;
      else merged.push(it);
    }
    if (incomingGuide && !prevGuide) {
      row.learned = { ...prev, items: merged, nothing: false, open: prev.open || !!e.open };
    } else if (!incomingGuide && prevGuide) {
      row.learned = items.length
        ? { review: rev || prev.review, items: merged, by: e.by || prev.by || "", ask: !!e.ask, asked: !!e.asked, nothing: false, error: e.error || "", source: !!e.source, open: prev.open || !!e.open }
        : { ...prev, open: prev.open || !!e.open };
    } else {
      row.learned = { ...prev, review: rev || prev.review, items: merged, by: e.by || prev.by || "", asked: prev.asked || !!e.asked, nothing: false, open: prev.open || !!e.open };
    }
  } else {
    row.learned = { review: rev, items, by: e.by || "", ask: !!e.ask, asked: !!e.asked, nothing: !!e.nothing && !items.length, error: e.error || "", source: !!e.source, open: !!e.open } as Learned;
  }
  touch(row);
}

export function learnedItem(p: any, e: any) {
  for (const row of [p.lastTurn, ...(p.tl?.rows || [])] as Row[]) {
    const l: Learned | undefined = row?.learned;
    if (!l) continue;
    const it = l.items.find((x) => x.id === e.item && (x.review || l.review) === e.review);
    if (!it) continue;
    it.status = e.status || it.status;
    if (e.entry) it.entry = e.entry; if (e.undo_entry) it.undo = e.undo_entry; if (e.path) it.path = e.path;
    it.why = ""; touch(row); return;
  }
}

export function LearnedChip({ row }: { row: Row }) {
  const l: Learned | undefined = row.learned;
  const wrap = useRef<HTMLDivElement>(null), chip = useRef<HTMLButtonElement>(null), card = useRef<HTMLDivElement>(null);
  const [, redraw] = useState(0), [closing, setClosing] = useState(false), rowRef = useRef(row); rowRef.current = row;
  const sp = useRef({
    w: 0, h: 0, vw: 0, vh: 0, cw: 0, ch: 28, fw: 0, fh: 0, fr: 16, peak: 29,
    opening: false, closing: false, arrived: false, side: 0, raf: 0, running: false,
    pendingOpen: false, pendingPin: false, focusChip: false,
    scrollEl: null as HTMLElement | null, followMode: "none" as "none" | "bottom" | "reveal", padBot: 124,
    innerEl: null as HTMLElement | null, offCancel: null as (() => void) | null,
  });

  const detachCancel = () => { const fn = sp.current.offCancel; if (fn) { sp.current.offCancel = null; fn(); } };
  const attachCancel = (sc: HTMLElement) => {
    detachCancel();
    const cancel = () => { sp.current.followMode = "none"; detachCancel(); };
    const onWheel = (e: WheelEvent) => { if (e.deltaY < 0) cancel(); }, onDown = (e: PointerEvent) => {
      const r = sc.getBoundingClientRect();
      if (e.clientX >= r.right - 18 && !(e.target as HTMLElement | null)?.closest?.("button,a,input,textarea")) cancel();
    };
    sc.addEventListener("wheel", onWheel, { passive: true }); sc.addEventListener("pointerdown", onDown);
    sp.current.offCancel = () => { sc.removeEventListener("wheel", onWheel); sc.removeEventListener("pointerdown", onDown); };
  };
  const applyFollow = (preOverflow?: number) => {
    const s = sp.current, sc = s.scrollEl;
    if (!sc || s.followMode === "none") return;
    if (s.followMode === "bottom") followScrollBottom(sc);
    else {
      const ov = typeof preOverflow === "number" ? preOverflow : card.current ? card.current.getBoundingClientRect().bottom - (sc.getBoundingClientRect().bottom - (s.padBot || 124)) : 0;
      if (ov > 0.5) nudgeScrollBy(sc, ov);
    }
  };
  const clearInline = () => {
    const w = wrap.current, c = card.current, s = sp.current;
    if (w) w.style.height = "";
    if (c) {
      c.style.width = c.style.height = c.style.borderRadius = "";
      const inner = s.innerEl || c.querySelector<HTMLElement>(".lc-in");
      if (inner) inner.style.width = inner.style.opacity = "";
      if (chip.current) chip.current.style.opacity = "";
    }
    s.innerEl = null;
  };
  const measureCard = (c: HTMLElement) => {
    const s = sp.current, r = parseFloat(getComputedStyle(c).borderTopLeftRadius);
    const rect = c.getBoundingClientRect();
    s.fw = rect.width; s.fh = rect.height; s.fr = Number.isFinite(r) ? r : 16; s.peak = Math.max(s.ch + 1, s.fh);
  };

  const drawFrame = () => {
    const w = wrap.current, c = card.current, s = sp.current;
    if (!w || !c) return;
    const th = s.opening ? s.fh : s.ch, dw = Math.max(s.opening ? s.cw * 0.6 : s.cw, s.w), dh = Math.max(s.opening ? s.ch * 0.6 : s.ch, s.opening ? s.h : s.ch + Math.round(s.h - s.ch));
    if (s.opening && !s.arrived) { const sd = Math.abs(dh - th) < 0.5 ? 0 : Math.sign(dh - th); if (sd === 0 || (s.side && sd !== s.side)) s.arrived = true; else s.side = sd; }
    const there = s.opening && s.arrived, k = there ? 1 : Math.max(0, Math.min(1, (dh - s.ch) / Math.max(1, s.peak - s.ch)));
    const preOverflow = s.opening && s.followMode === "reveal" && s.scrollEl ? c.getBoundingClientRect().top + dh - (s.scrollEl.getBoundingClientRect().bottom - (s.padBot || 124)) : undefined;
    const inner = s.innerEl || (s.innerEl = c.querySelector<HTMLElement>(".lc-in"));
    Object.assign(c.style, { width: dw.toFixed(2) + "px", height: dh.toFixed(2) + "px", borderRadius: (s.fr * (1 + k) / 2).toFixed(2) + "px" });
    w.style.height = dh.toFixed(2) + "px";
    if (s.opening && s.followMode !== "none") applyFollow(preOverflow);
    else if (s.closing && s.scrollEl) syncScrollIfFollowing(s.scrollEl);
    if (chip.current) chip.current.style.opacity = String(Math.max(0, 1 - k * 2.5));
    if (inner) {
      inner.style.width = Math.max(0, s.fw - 2) + "px";
      inner.style.opacity = String(there ? 1 : Math.max(0, Math.min((k - 0.55) / 0.45, s.opening ? 1 - Math.max(0, dh - th) / 40 : 1)));
    }
  };

  const runSpring = () => {
    const s = sp.current;
    if (s.running) return;
    s.running = true;
    let then = performance.now();
    const step = (now: number) => {
      let left = Math.min(1 / 30, Math.max(0, (now - then) / 1000)); then = now;
      const tw = s.opening ? s.fw : s.cw, th = s.opening ? s.fh : s.ch, damp = s.opening ? DAMP : DAMP_CLOSE;
      while (left > 0) { const dt = Math.min(0.004, left); left -= dt; stepSpring(s, tw, th, STIFF, damp, dt); }
      const done = Math.abs(tw - s.w) < 0.3 && Math.abs(th - s.h) < 0.3 && Math.abs(s.vw) < 2 && Math.abs(s.vh) < 2;
      if (done) Object.assign(s, { w: tw, h: th, vw: 0, vh: 0 });
      drawFrame();
      if (!done) { s.raf = requestAnimationFrame(step); return; }
      s.running = false;
      if (s.opening) { clearInline(); if (s.followMode !== "none") { applyFollow(); detachCancel(); s.followMode = "none"; } }
      else { syncScrollIfFollowing(s.scrollEl); detachCancel(); s.closing = false; s.focusChip = true; setClosing(false); if (rowRef.current.learned) { rowRef.current.learned.open = false; touch(rowRef.current); } }
    };
    s.raf = requestAnimationFrame(step);
  };

  useEffect(() => () => {
    const s = sp.current; cancelAnimationFrame(s.raf); detachCancel();
    if (s.closing && rowRef.current.learned) rowRef.current.learned.open = false;
    s.running = s.closing = false;
  }, []);

  useLayoutEffect(() => {
    const s = sp.current, c = card.current, ch = chip.current;
    if (s.pendingOpen && c) {
      s.pendingOpen = false; clearInline(); measureCard(c);
      s.padBot = s.scrollEl ? parseFloat(getComputedStyle(s.scrollEl).paddingBottom) || 124 : 124;
      s.innerEl = c.querySelector<HTMLElement>(".lc-in");
      Object.assign(s, { w: s.cw, h: s.ch, vw: 0, vh: 0, opening: true, arrived: false, side: 0 });
      drawFrame(); runSpring(); c.focus({ preventScroll: true });
    } else if (s.pendingPin && c) {
      s.pendingPin = false; applyFollow(); s.followMode = "none"; c.focus({ preventScroll: true });
    } else if (s.focusChip && ch) {
      s.focusChip = false; ch.style.opacity = ""; if (wrap.current) { void wrap.current.offsetHeight; wrap.current.style.height = ""; }
      syncScrollIfFollowing(s.scrollEl); ch.focus({ preventScroll: true });
    }
  });

  if (!l) return null;
  const p = row.p;
  if (l.nothing || (l.error && !l.items.length)) {
    if (!l.asked && !l.source) return null;
    return <div class="learn"><span class="learn-none">{SPARK}{l.error || (l.source ? "No skill was saved from that source" : "Reviewed this chat · nothing new to save")}</span></div>;
  }
  if (!l.items.length) return null;

  const words = chipWords(l);
  const measureChip = () => {
    const rect = chip.current?.getBoundingClientRect();
    sp.current.cw = rect?.width || 132;
    sp.current.ch = rect?.height || 28;
  };

  const open = () => {
    const ch = chip.current, w = wrap.current, s = sp.current, sc = w?.closest<HTMLElement>(".scroll") || null;
    s.closing = false; s.scrollEl = sc; s.followMode = sc ? (sc.scrollHeight - sc.scrollTop - sc.clientHeight <= 96 ? "bottom" : "reveal") : "none";
    if (still() || !ch || !w) { s.pendingPin = s.followMode !== "none"; l.open = true; touch(row); return; }
    if (sc && s.followMode !== "none") attachCancel(sc);
    measureChip(); s.pendingOpen = true;
    l.open = true; touch(row);
  };

  const close = () => {
    const c = card.current, w = wrap.current, s = sp.current;
    detachCancel(); s.followMode = "none"; s.scrollEl = w?.closest<HTMLElement>(".scroll") || null;
    if (still() || !c || !w) {
      cancelAnimationFrame(s.raf); s.running = s.closing = false; measureChip();
      if (w) w.style.height = (s.ch || 28) + "px"; if (c) c.style.height = (s.ch || 28) + "px";
      syncScrollIfFollowing(s.scrollEl); s.focusChip = true; setClosing(false); l.open = false; touch(row); return;
    }
    if (s.closing && s.running) return;
    measureChip();
    if (!s.running) { measureCard(c); Object.assign(s, { w: s.fw, h: s.fh, vw: 0, vh: 0 }); }
    Object.assign(s, { opening: false, closing: true, vw: 0, vh: 0, arrived: false, side: 0 });
    setClosing(true); drawFrame(); runSpring();
  };

  const act = async (it: Item, what: "undo" | "redo" | "save" | "skip") => {
    if (it.busy) return;
    it.busy = true; it.why = ""; redraw((n) => n + 1);
    const base = { chat: p?.id, review: it.review || l.review, item: it.id };
    const r = await (what === "save" || what === "skip"
      ? api("/api/learning/decide", { ...base, id: it.id, action: what })
      : api("/api/learning/item-undo", { ...base, entry: what === "redo" ? it.undo : it.entry, redo: what === "redo" })).catch(() => null);
    it.busy = false;
    if (r?.ok) {
      if (what === "undo") { it.status = "undone"; it.undo = r.undo || it.undo; }
      else if (what === "redo") { it.status = "saved"; if (r.undo) it.entry = r.undo; }
      else if (what === "save") { it.status = r.status || "saved"; if (r.entry) it.entry = r.entry; if (r.path) it.path = r.path; }
      else it.status = "rejected";
    } else it.why = r?.why === "Changed since" ? "Changed since. Open it to undo by hand." : (r?.why || r?.error || "That didn't work. Try again.");
    touch(row);
  };

  const openIt = (it: Item) => {
    if (it.kind === "profile") { openSetup("profile"); return; }
    if (it.path) api("/api/reveal", { path: it.path }).then((x: any) => { if (!x?.ok) { it.why = "That file isn't there any more."; touch(row); } }, () => {});
  };
  const settings = () => openSetup("learning");

  const wait = l.items.some(waiting) || (l.ask && l.items.every((it) => it.status !== "saved" && it.status !== "undone")), showCard = !!l.open || closing;
  /* a receipt for a style guide the chat was asked to save: what was saved and a way back, nothing about learning */
  const guide = guideOnly(l) && !wait, mark = guide ? <GuideIcon size={14} /> : SPARK;
  const head = guide ? guideWords(l) : wait ? "fridae wants to remember" : "Learned from this chat";
  return (
    <div class="learn" ref={wrap}>
      {/* Keep the label on one element so glyphs never swap layers at rest. */}
      <button class="learn-chip" ref={chip} inert={showCard} aria-expanded={showCard} onClick={open} title={guide ? "See the style guide this chat saved" : wait ? "See what fridae wants to remember from this chat" : "See what fridae learned from this chat"}>
          {words.warn ? <span class="wait" aria-hidden="true" /> : mark}{words.text}{CHEV}
      </button>
      {showCard && (
        <div class={"learn-card" + (closing ? " closing" : "")} ref={card} tabIndex={closing ? undefined : -1} inert={closing} role="region" aria-label={guide ? head : "Learned from this chat"} onKeyDown={(e) => { if (e.key === "Escape" && !closing) { e.stopPropagation(); close(); } }}>
          <div class="lc-in">
            <div class="lc-head"><h4>{mark}{head}</h4><button class="lc-x" aria-label="Close" title="Close" onClick={close}>{CLOSE}</button></div>
            <ul class="lc-items">
              {l.items.map((it) => (
                <li class={"lc-item" + (guide ? " plain" : "") + (it.status === "undone" || it.status === "rejected" ? " undone" : "")} key={it.id}>
                  {!guide && <span class="lc-kind" title={KIND[it.kind] || ""}>{MARKS[it.kind] || SPARK}</span>}
                  <div class="lc-text">
                    {isGuide(it) ? <><b>{!guide && <span class="k">{KIND.style_guide}</span>}{it.title}</b>{it.summary && it.summary !== it.title && <span class="lc-sum">{it.summary}</span>}</>
                      : <><b><span class="k">{kindWord(it, p)}</span>{line(it)}</b>{it.because && <q>{it.because}</q>}</>}
                    {it.flag && <span class="flag">{FLAG}{it.flag.replace(/^may contradict /, "May contradict “") + (it.flag.startsWith("may contradict ") ? "”" : "")}</span>}
                    {it.why && <span class="lc-why" role="status">{it.why}</span>}
                  </div>
                  <div class="lc-acts">
                    {waiting(it) ? <><button class="pill sm" disabled={it.busy} onClick={() => void act(it, "skip")}>Skip</button><button class="pill sm main" disabled={it.busy} onClick={() => void act(it, "save")}>Save</button></>
                      : it.status === "rejected" ? <span class="lc-said">Skipped</span>
                      : it.status === "undone" ? <><span class="lc-said">Undone</span>{it.undo && <button class="pill sm" disabled={it.busy} onClick={() => void act(it, "redo")}>Redo</button>}</>
                      : <>{(it.path || it.kind === "profile") && <button class="pill sm" onClick={() => openIt(it)}>Open</button>}{it.entry && <button class="pill sm" disabled={it.busy} onClick={() => void act(it, "undo")}>Undo</button>}</>}
                  </div>
                </li>
              ))}
            </ul>
            {guide ? <div class="lc-foot"><span>{l.asked ? "Saved because you asked" : `Saved by ${l.by || "the chat's AI"}`}</span></div>
              : <div class="lc-foot"><span>{l.source ? "Saved from the source you gave" : `Reviewed by ${l.by || "the chat's AI"}${wait ? " · waits 30 days" : ""}`}</span><button class="linkish" onClick={settings}>Learning settings</button></div>}
          </div>
        </div>
      )}
    </div>
  );
}
