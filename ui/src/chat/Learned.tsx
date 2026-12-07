/* The Learned chip under a reply (docs/superpowers/specs/2026-12-02-learning-loop-design.md section 5): after the
   learning reviewer ran (app-rs/src/learning), a quiet pill says what it saved ("Learned 2 things") or, with "Ask me
   first", what waits ("2 things to learn", with a small warn dot). Pressed, the pill itself morphs into the card on
   the same spring as the top bar's pull-out drawers (PullBar.tsx: STIFF/DAMP): its outline grows smoothly from the
   pill's dimensions and radius to the card's with an unbroken 1px border, the pill's words fade cleanly out as it
   grows while the card's body appears once the outline has mostly arrived (no blur or scale), and the reply below
   tracks its height in lockstep. Closing reverses the same spring (interruptible mid-flight) and hands focus back to
   the pill. With reduced motion it simply swaps.
   Each row: what kind of thing it is, the line, the user's own words it came from, and Open with Undo (Redo once
   undone), or Save and Skip while it waits. The app keeps the event on the chat (`learned`), and a press's outcome as
   `learned_item`, so a chat opened again shows what was decided. */
import { useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { openSetup } from "../windows";
import { touch, type Row } from "./chatStore";
import { STIFF, DAMP } from "./PullBar";
import { followScrollBottom, nudgeScrollBy, syncScrollIfFollowing } from "./Timeline";
import "./learned.css";

const DAMP_CLOSE = Math.ceil(2 * Math.sqrt(STIFF));

type Item = { id: string; kind: string; title: string; summary: string; because?: string; status: string; entry?: string; undo?: string; path?: string; flag?: string; why?: string; busy?: boolean };
export type Learned = { review: string; items: Item[]; by?: string; ask?: boolean; asked?: boolean; nothing?: boolean; quiet?: boolean; error?: string; source?: boolean; open?: boolean };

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
  const [closing, setClosing] = useState(false);
  const rowRef = useRef(row); rowRef.current = row;
  const sp = useRef({
    w: 0, h: 0, vw: 0, vh: 0,
    cw: 0, ch: 28, fw: 0, fh: 0, fr: 12, peak: 29, measuredKey: "",
    opening: false, closing: false, arrived: false, side: 0,
    raf: 0, running: false, pendingOpen: false, pendingPin: false, focusChip: false,
    scrollEl: null as HTMLElement | null,
    followMode: "none" as "none" | "bottom" | "reveal",
    padBot: 124,
    ghostEl: null as HTMLElement | null,
    innerEl: null as HTMLElement | null,
    offCancel: null as (() => void) | null,
  });

  const detachCancel = () => {
    const fn = sp.current.offCancel;
    if (fn) { sp.current.offCancel = null; fn(); }
  };

  const attachCancel = (sc: HTMLElement) => {
    detachCancel();
    const cancel = () => { sp.current.followMode = "none"; detachCancel(); };
    const onWheel = (e: WheelEvent) => { if (e.deltaY < 0) cancel(); };
    const onDown = (e: PointerEvent) => {
      const r = sc.getBoundingClientRect();
      if (e.clientX >= r.right - 18 && !(e.target as HTMLElement | null)?.closest?.("button,a,input,textarea")) cancel();
    };
    sc.addEventListener("wheel", onWheel, { passive: true });
    sc.addEventListener("pointerdown", onDown);
    sp.current.offCancel = () => {
      sc.removeEventListener("wheel", onWheel);
      sc.removeEventListener("pointerdown", onDown);
    };
  };

  const applyFollow = (preOverflow?: number) => {
    const s = sp.current, sc = s.scrollEl;
    if (!sc || s.followMode === "none") return;
    if (s.followMode === "bottom") {
      followScrollBottom(sc);
    } else if (typeof preOverflow === "number") {
      if (preOverflow > 0.5) nudgeScrollBy(sc, preOverflow);
    } else if (card.current) {
      const visBottom = sc.getBoundingClientRect().bottom - (s.padBot || 124);
      const overflow = card.current.getBoundingClientRect().bottom - visBottom;
      if (overflow > 0.5) nudgeScrollBy(sc, overflow);
    }
  };

  const clearInline = () => {
    const w = wrap.current, c = card.current, s = sp.current;
    if (w) w.style.height = "";
    if (c) {
      c.style.width = ""; c.style.height = ""; c.style.borderRadius = "";
      const inner = s.innerEl || c.querySelector<HTMLElement>(".lc-in"), ghost = s.ghostEl || c.querySelector<HTMLElement>(".lc-ghost");
      if (inner) { inner.style.width = ""; inner.style.opacity = ""; }
      if (ghost) ghost.style.opacity = "";
    }
    s.innerEl = null;
    s.ghostEl = null;
  };

  const drawFrame = () => {
    const w = wrap.current, c = card.current, s = sp.current;
    if (!w || !c) return;
    const tw = s.opening ? s.fw : s.cw, th = s.opening ? s.fh : s.ch;
    const dw = s.opening ? Math.max(s.cw * 0.6, s.w) : Math.max(s.cw, s.w);
    const dh = s.opening ? Math.max(s.ch * 0.6, s.h) : Math.max(s.ch, s.h);
    if (s.opening && !s.arrived) {
      const sd = Math.abs(dh - th) < 0.5 ? 0 : Math.sign(dh - th);
      if (sd === 0 || (s.side && sd !== s.side)) s.arrived = true;
      else s.side = sd;
    }
    const there = s.opening && s.arrived;
    const k = there ? 1 : Math.max(0, Math.min(1, (dh - s.ch) / Math.max(1, s.peak - s.ch)));
    const rad = s.ch / 2 + (s.fr - s.ch / 2) * k;
    /* Read rects BEFORE style writes so 120Hz frame ticks never trigger post-write forced layout. */
    let preOverflow: number | undefined;
    if (s.opening && s.followMode === "reveal" && s.scrollEl) {
      const visBottom = s.scrollEl.getBoundingClientRect().bottom - (s.padBot || 124);
      preOverflow = c.getBoundingClientRect().top + dh - visBottom;
    }
    const ghost = s.ghostEl || (s.ghostEl = c.querySelector<HTMLElement>(".lc-ghost"));
    const inner = s.innerEl || (s.innerEl = c.querySelector<HTMLElement>(".lc-in"));
    c.style.width = dw.toFixed(2) + "px";
    c.style.height = dh.toFixed(2) + "px";
    c.style.borderRadius = rad.toFixed(2) + "px";
    w.style.height = dh.toFixed(2) + "px";
    if (s.opening && s.followMode !== "none") applyFollow(preOverflow);
    else if (s.closing && s.scrollEl) syncScrollIfFollowing(s.scrollEl);
    if (ghost) ghost.style.opacity = String(Math.max(0, 1 - k * 2.5));
    if (inner) {
      const op = there ? 1 : Math.max(0, Math.min((k - 0.55) / 0.45, s.opening ? 1 - Math.max(0, dh - th) / 40 : 1));
      inner.style.width = Math.max(0, s.fw - 2) + "px";
      inner.style.opacity = String(op);
    }
  };

  const runSpring = () => {
    const s = sp.current;
    if (s.running) return;
    s.running = true;
    let then = performance.now();
    const step = (now: number) => {
      let left = Math.min(1 / 30, Math.max(0, (now - then) / 1000));
      then = now;
      const tw = s.opening ? s.fw : s.cw, th = s.opening ? s.fh : s.ch;
      const damp = s.opening ? DAMP : DAMP_CLOSE;
      while (left > 0) {
        const dt = Math.min(0.004, left);
        left -= dt;
        s.vw += (STIFF * (tw - s.w) - damp * s.vw) * dt;
        s.w += s.vw * dt;
        s.vh += (STIFF * (th - s.h) - damp * s.vh) * dt;
        s.h += s.vh * dt;
      }
      const done =
        Math.abs(tw - s.w) < 0.3 && Math.abs(th - s.h) < 0.3 &&
        Math.abs(s.vw) < 2 && Math.abs(s.vh) < 2;
      if (done) { s.w = tw; s.h = th; s.vw = 0; s.vh = 0; }
      drawFrame();
      if (!done) s.raf = requestAnimationFrame(step);
      else {
        s.running = false;
        if (s.opening) {
          clearInline();
          if (s.followMode !== "none") {
            applyFollow();
            detachCancel();
            s.followMode = "none";
          }
        } else {
          syncScrollIfFollowing(s.scrollEl);
          detachCancel();
          s.closing = false;
          s.focusChip = true;
          setClosing(false);
          if (rowRef.current.learned) { rowRef.current.learned.open = false; touch(rowRef.current); }
        }
      }
    };
    s.raf = requestAnimationFrame(step);
  };

  useEffect(() => () => {
    const s = sp.current;
    cancelAnimationFrame(s.raf);
    detachCancel();
    if (s.closing && rowRef.current.learned) rowRef.current.learned.open = false;
    s.running = false;
    s.closing = false;
  }, []);

  useLayoutEffect(() => {
    const s = sp.current, c = card.current, ch = chip.current;
    if (s.pendingOpen && c) {
      s.pendingOpen = false;
      clearInline();
      s.fw = c.offsetWidth;
      s.fh = c.offsetHeight;
      const r = parseFloat(getComputedStyle(c).borderTopLeftRadius);
      s.fr = Number.isFinite(r) ? r : 12;
      s.padBot = s.scrollEl ? parseFloat(getComputedStyle(s.scrollEl).paddingBottom) || 124 : 124;
      s.ghostEl = c.querySelector<HTMLElement>(".lc-ghost");
      s.innerEl = c.querySelector<HTMLElement>(".lc-in");
      s.peak = Math.max(s.ch + 1, s.fh);
      s.w = s.cw; s.h = s.ch; s.vw = 0; s.vh = 0;
      s.opening = true; s.arrived = false; s.side = 0;
      drawFrame();
      runSpring();
      c.focus({ preventScroll: true });
    } else if (s.pendingPin && c) {
      s.pendingPin = false;
      applyFollow();
      s.followMode = "none";
      c.focus({ preventScroll: true });
    } else if (s.focusChip && ch) {
      s.focusChip = false;
      if (wrap.current) {
        void wrap.current.offsetHeight;
        wrap.current.style.height = "";
      }
      if (s.scrollEl) syncScrollIfFollowing(s.scrollEl);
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
  const pillKey = (words.warn ? "1:" : "0:") + words.text;

  const measurePill = () => {
    const w = wrap.current, s = sp.current;
    if (s.cw > 0 && s.ch > 0 && s.measuredKey === pillKey) return;
    if (!w) { s.cw = 132; s.ch = 28; s.measuredKey = pillKey; return; }
    const probe = document.createElement("button");
    probe.className = "learn-chip";
    probe.style.position = "absolute";
    probe.style.left = "0";
    probe.style.top = "0";
    probe.style.visibility = "hidden";
    probe.style.pointerEvents = "none";
    const ghost = card.current?.querySelector(".lc-ghost");
    probe.innerHTML = ghost ? ghost.innerHTML : "";
    w.appendChild(probe);
    s.cw = probe.offsetWidth || 132;
    s.ch = probe.offsetHeight || 28;
    s.measuredKey = pillKey;
    probe.remove();
  };

  const open = () => {
    const ch = chip.current, w = wrap.current, s = sp.current;
    s.closing = false;
    const sc = w?.closest<HTMLElement>(".scroll") || null;
    const gap = sc ? sc.scrollHeight - sc.scrollTop - sc.clientHeight : Infinity;
    s.scrollEl = sc;
    s.followMode = sc ? (gap <= 96 ? "bottom" : "reveal") : "none";
    if (still() || !ch || !w) {
      s.pendingPin = s.followMode !== "none";
      l.open = true;
      touch(row);
      return;
    }
    if (sc && s.followMode !== "none") attachCancel(sc);
    s.cw = ch.offsetWidth || 132;
    s.ch = ch.offsetHeight || 28;
    s.measuredKey = pillKey;
    s.pendingOpen = true;
    l.open = true;
    touch(row);
  };
  const close = () => {
    const c = card.current, w = wrap.current, s = sp.current;
    detachCancel();
    s.followMode = "none";
    s.scrollEl = w?.closest<HTMLElement>(".scroll") || null;
    if (still() || !c || !w) {
      cancelAnimationFrame(s.raf);
      s.running = false;
      s.closing = false;
      measurePill();
      if (w) w.style.height = (s.ch || 28) + "px";
      if (c) c.style.height = (s.ch || 28) + "px";
      syncScrollIfFollowing(s.scrollEl);
      s.focusChip = true;
      setClosing(false);
      l.open = false;
      touch(row);
      return;
    }
    if (s.closing && s.running) return;
    measurePill();
    if (!s.running) {
      s.fw = c.offsetWidth;
      s.fh = c.offsetHeight;
      const r = parseFloat(getComputedStyle(c).borderTopLeftRadius);
      s.fr = Number.isFinite(r) ? r : 12;
      s.peak = Math.max(s.ch + 1, s.fh);
      s.w = s.fw; s.h = s.fh; s.vw = 0; s.vh = 0;
    }
    s.opening = false; s.closing = true; s.arrived = false; s.side = 0;
    setClosing(true);
    drawFrame();
    runSpring();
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
  const settings = () => { openSetup("memory"); setTimeout(() => { document.getElementById("st-adv-memory")?.setAttribute("open", ""); document.getElementById("set-learning")?.scrollIntoView({ block: "start", behavior: "smooth" }); }, 350); };

  const wait = l.items.some(waiting) || (l.ask && l.items.every((it) => it.status !== "saved" && it.status !== "undone"));
  const showCard = !!l.open || closing;
  return (
    <div class="learn" ref={wrap}>
      {!showCard && (
        <button class="learn-chip" ref={chip} aria-expanded="false" onClick={open} title={wait ? "See what Fridae wants to remember from this chat" : "See what Fridae learned from this chat"}>
          {words.warn ? <span class="wait" aria-hidden="true" /> : SPARK}{words.text}{CHEV}
        </button>
      )}
      {showCard && (
        <div class={"learn-card" + (closing ? " closing" : "")} ref={card} tabIndex={closing ? undefined : -1} inert={closing} role="region" aria-label="Learned from this chat" onKeyDown={(e) => { if (e.key === "Escape" && !closing) { e.stopPropagation(); close(); } }}>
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
