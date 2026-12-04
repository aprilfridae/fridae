/* What a chat changed in its project's files: grown out of the chat bar's tab over the conversation (never in from
   the side), opened by Command+D, by the tab's "See changes?" after a turn, or from the palette. Each turn that changed
   something is one choice (named by the message that asked for it), and so is the whole chat. Each file is a fold:
   its name with how many lines were added and taken out, and under it the changes, in one column.
   A file's header also offers, when pointed at or reached by Tab: asking the chat about the change (a short quote of
   it put in the message box), showing the file in Finder or Explorer, and reverting it to how it was before (a
   confirmation that grows out of the button, then "Put it back" to undo).
   After T3 Code's diff panel (MIT; see THIRD_PARTY.md: DiffPanel.tsx): the app keeps a copy of the project before and
   after every turn (app-rs: the turn snapshots), and this asks it for the difference (/api/changes). */
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { cell } from "../store";
import { api } from "../api";
import { H } from "../chat/host";
import { useTick } from "../chat/chatStore";
import { labelOf, MAC } from "../palette/keys";
import { setText, text } from "../chat/compose";
import { machineOf } from "../remote/route";
import { findClose } from "../chat/Find";
import { head } from "../chat/Head";
import { parse, type Line } from "./diff";
import { highlight, langOf } from "../chat/highlight";
import { esc as escHtml } from "../chat/md";
import "./changes.css";

/* one turn's changes, as the chat's `changes` event said (chatStore.ts keeps them on the chat as p.changes) */
export type FileStat = { path: string; old?: string; status: string; add: number | null; del: number | null };
export type TurnChanges = { turn: number; before: string; after: string; files: FileStat[]; more?: number; ask?: string };
type FileDiff = FileStat & { binary?: boolean; big?: boolean; diff: string };

/* `pick`: a turn's index in p.changes, or -1 for the whole chat */
export const sheet = cell({ open: false, chat: "", pick: 0, n: 0 });
const listOf = (id: string): TurnChanges[] => { const p = id && H.agents ? H.agents.get(id) : null; return (p && p.changes) || []; };
export const chatHasChanges = (id: string) => listOf(id).length > 0;

export function changesOpen(chat: string, pick?: number) {
  const list = listOf(chat), s = sheet.get();
  findClose();   /* the tab's drawer holds one at a time */
  head.closeConv();
  peekGone();
  sheet.set({ open: true, chat, pick: pick !== undefined ? pick : list.length - 1, n: s.n + 1 });
}
/* whether the sheet is out over the chat in front (Head.tsx gives it the chat bar's tab to grow out of) */
export const changesShown = (s: { open: boolean; chat: string }) => s.open && s.chat === H.current && listOf(s.chat).length > 0;
/* a turn that changed files: the chat bar's tab peeks out a few seconds asking "See changes?", and pressed, grows into
   the sheet itself (Head.tsx). Only for the chat in front, and never while the sheet is already out. */
export const peek = cell({ chat: "", n: 0 });
const PEEK_MS = 5000;
let peekT = 0;
export function changesPeek(chat: string) {
  const s = sheet.get();
  /* another chat's turn must not cancel or replace the one peeking for the chat in front */
  if (chat !== H.current) return;
  if (s.open && s.chat === chat) return;
  clearTimeout(peekT);
  const n = peek.get().n + 1;
  peek.set({ chat, n });
  peekT = window.setTimeout(() => { if (peek.get().n === n) peek.set({ chat: "", n }); }, PEEK_MS);
}
export const peekShown = (k: { chat: string }) => !!k.chat && k.chat === H.current && listOf(k.chat).length > 0;
function peekGone() { clearTimeout(peekT); const k = peek.get(); if (k.chat) peek.set({ chat: "", n: k.n }); }
export function SeeChanges() {
  const k = peek.use();
  return (
    <div class="hf-peek">
      <button class="see-changes" title="Show what this turn changed" onClick={() => { const c = k.chat; peekGone(); if (c) changesOpen(c); }}>See changes?</button>
    </div>
  );
}
export function changesClose() { const s = sheet.get(); if (s.open) sheet.set({ ...s, open: false }); }
export function changesToggle() {
  const s = sheet.get(), id = H.current;
  if (s.open && s.chat === id) { changesClose(); return; }
  if (!id) return;
  if (!chatHasChanges(id)) { H.say && H.say("This chat hasn't changed any files yet."); return; }
  changesOpen(id);
}

const statusWord: Record<string, string> = { A: "New", M: "Changed", D: "Deleted", R: "Renamed" };
const sumOf = (files: FileStat[]) => files.reduce((s, f) => ({ add: s.add + (f.add || 0), del: s.del + (f.del || 0) }), { add: 0, del: 0 });
const quote = (s: string) => { const t = (s || "").replace(/\s+/g, " ").trim(); return t ? "“" + (t.length > 56 ? t.slice(0, 54).trimEnd() + "…" : t) + "”" : ""; };
const SHOW = 400;   /* lines of one file drawn at first; the rest behind a button */

function Num({ n }: { n?: number }) { return <span class="cd-n">{n === undefined ? "" : n}</span>; }
/* the turn (or turns) the sheet shows, and where its chat's project is: what a file's actions need */
type Range = { chat: string; before: string; after: string; whole: boolean };

/* `html`: each line's code coloured by its language (highlight.ts escapes it all, so it goes in as it is) */
function Stacked({ lines, html, ask }: { lines: Line[]; html: string[]; ask(at: number): void }) {
  return <div class="cd-rows">{lines.map((ln, i) => ln.t === "@"
    ? <div class="cd-hunk" key={i}><span dangerouslySetInnerHTML={{ __html: ln.text ? html[i] : "⋯" }} /><button class="cd-hask" onClick={() => ask(i)}>Ask about this part</button></div>
    : ln.t === "\\" ? <div class="cd-l tx" key={i}><Num /><Num /><span class="cd-s" /><code>{ln.text}</code></div>
    : <div class={"cd-l t" + (ln.t === "+" ? "a" : ln.t === "-" ? "d" : "c")} key={i}><Num n={ln.old} /><Num n={ln.neu} /><span class="cd-s">{ln.t}</span><code dangerouslySetInnerHTML={{ __html: html[i] || " " }} /></div>)}</div>;
}

/* "Ask about this change": a short quote of one part of a file's changes (the hunk starting at `at`, or the first),
   with a line of unchanged code each side at most and no more than 14 lines, for the message box */
const QUOTE_LINES = 14;
export function quoteOf(path: string, status: string, lines: Line[], at: number): string {
  const start = at >= 0 && lines[at] && lines[at].t === "@" ? at : lines.findIndex((l) => l.t === "@");
  if (start < 0) return "About " + path + " (" + (statusWord[status] || "changed").toLowerCase() + " in this chat):\n\n";
  const part: Line[] = [];
  for (let j = start + 1; j < lines.length && lines[j].t !== "@"; j++) if (lines[j].t !== "\\") part.push(lines[j]);
  const first = part.findIndex((l) => l.t !== " "), last = part.length - 1 - [...part].reverse().findIndex((l) => l.t !== " ");
  let body = first < 0 ? part : part.slice(Math.max(0, first - 1), Math.min(part.length, last + 2));
  const cut = body.length > QUOTE_LINES;
  if (cut) body = body.slice(0, QUOTE_LINES);
  /* where it is now: the new file's line numbers (the old file's only when every line was taken out) */
  const neu = body.map((l) => l.neu).filter((n): n is number => n !== undefined);
  const nums = neu.length ? neu : body.map((l) => l.old).filter((n): n is number => n !== undefined);
  const where = nums.length ? (Math.min(...nums) === Math.max(...nums) ? ", line " + nums[0] : ", lines " + Math.min(...nums) + "–" + Math.max(...nums)) : "";
  const bodyText = body.map((l) => l.t + l.text).join("\n") + (cut ? "\n…" : "");
  let fence = "```";
  while (bodyText.includes(fence)) fence += "`";
  return "About this change in " + path + where + ":\n" + fence + "diff\n" + bodyText + "\n" + fence + "\n\n";
}
/* the quote goes after whatever is already in the box, the sheet tucks away, and the box has the caret, ready to type */
function askAbout(q: string) {
  changesClose();
  requestAnimationFrame(() => { const was = text().replace(/\s+$/, ""); setText(was ? was + "\n\n" + q : q, true); });
}

/* "Revert this file": the button, which grows into its confirmation and, once done, into "Put it back" (kept per file across sheet reopen) */
type Rv = { k: "idle" } | { k: "ask" } | { k: "busy" } | { k: "done"; undo: string } | { k: "undoing"; undo: string };
const rvKept = new Map<string, Rv>();
const askWord: Record<string, string> = { A: "Remove this new file?", D: "Bring this file back?", R: "Give it its old name back?", M: "Undo what changed in it?" };
function Revert({ f, r, rv, setRv }: { f: FileDiff; r: Range; rv: Rv; setRv(x: Rv): void }) {
  const me = useRef<HTMLDivElement>(null), was = useRef(0), busy = useRef(false);
  /* it grows (or shrinks) from the width it had to the width of what it now holds, a little past and back */
  useLayoutEffect(() => {
    const el = me.current; if (!el) return;
    const to = el.offsetWidth, from = was.current; was.current = to;
    if (from && from !== to && !matchMedia("(prefers-reduced-motion: reduce)").matches)
      el.animate([{ width: from + "px" }, { width: to + "px" }], { duration: 260, easing: "cubic-bezier(.34,1.36,.5,1)" });
    /* the keyboard stays with it: on safe "Keep it" when confirming, on "Put it back" when reverted */
    const lost = !document.activeElement || document.activeElement === document.body;
    const sel = rv.k === "ask" ? ".cd-keep" : rv.k === "done" ? ".cd-yes" : rv.k === "idle" && lost && from ? ".cd-rvb" : "";
    const b = sel ? el.querySelector<HTMLButtonElement>(sel) : null;
    if (b) b.focus();
  }, [rv.k]);
  const go = () => {
    if (busy.current) return;
    busy.current = true;
    setRv({ k: "busy" });
    api("/api/changes/revert", { chat: r.chat, before: r.before, after: r.after, path: f.path, old: f.status === "R" ? f.old || "" : "" })
      .then((x) => { if (x && x.ok) setRv({ k: "done", undo: x.undo }); else { setRv({ k: "idle" }); H.say && H.say((x && x.error) || "That file couldn't be reverted."); } })
      .catch(() => { setRv({ k: "idle" }); H.say && H.say("The app didn't answer, so nothing was changed."); })
      .finally(() => { busy.current = false; });
  };
  const back = (undo: string) => {
    if (busy.current) return;
    busy.current = true;
    setRv({ k: "undoing", undo });
    api("/api/changes/put-back", { chat: r.chat, undo })
      .then((x) => { if (x && x.ok) setRv({ k: "idle" }); else { setRv({ k: "done", undo }); H.say && H.say((x && x.error) || "That couldn't be put back."); } })
      .catch(() => { setRv({ k: "done", undo }); H.say && H.say("The app didn't answer, so nothing was put back."); })
      .finally(() => { busy.current = false; });
  };
  /* Escape takes the question back into the button (and not the whole sheet away) */
  const esc = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || rv.k !== "ask") return;
    e.preventDefault(); e.stopPropagation(); setRv({ k: "idle" });
    requestAnimationFrame(() => { const b = me.current && me.current.querySelector<HTMLButtonElement>(".cd-rvb"); if (b) b.focus(); });
  };
  return (
    <div class={"cd-rv k-" + rv.k} ref={me} onKeyDown={esc}>
      {rv.k === "idle" ? <button class="cd-act cd-rvb" onClick={() => setRv({ k: "ask" })} title={r.whole ? "Put it back as it was before this chat" : "Put it back as it was before this turn"}>Revert this file</button>
        : rv.k === "ask" || rv.k === "busy" ? <>
            <span class="cd-q">{askWord[f.status] || askWord.M}</span>
            <button class="cd-act cd-yes" disabled={rv.k === "busy"} onClick={go}>{rv.k === "busy" ? "Reverting…" : "Revert it"}</button>
            <button class="cd-act cd-keep" disabled={rv.k === "busy"} onClick={() => setRv({ k: "idle" })}>Keep it</button>
          </>
        : <>
            <span class="cd-q">Reverted.</span>
            <button class="cd-act cd-yes" disabled={rv.k === "undoing"} onClick={() => back(rv.undo)} title="Put back what was there before the revert">{rv.k === "undoing" ? "Putting it back…" : "Put it back"}</button>
          </>}
    </div>
  );
}

function FileFold({ f, open, toggle, id, r, where }: { f: FileDiff; open: boolean; toggle(): void; id: string; r: Range; where: string }) {
  const rvKey = `${r.chat}|${r.before}|${r.after}|${f.path}`;
  const [all, setAll] = useState(false), [rv, setRvState] = useState<Rv>(() => rvKept.get(rvKey) || { k: "idle" });
  const setRv = (x: Rv) => { if (x.k === "idle" || x.k === "ask") rvKept.delete(rvKey); else rvKept.set(rvKey, x); setRvState(x); };
  useEffect(() => { setRvState(rvKept.get(rvKey) || { k: "idle" }); }, [rvKey]);
  const lines = useMemo(() => (open ? parse(f.diff) : []), [open, f.diff]);
  const shown = all ? lines : lines.slice(0, SHOW);
  const html = useMemo(() => {
    if (!open) return [];
    const lang = langOf(f.path);
    return shown.map((l, idx) => (l.t === "\\" ? "" : idx < SHOW ? highlight(l.text || " ", lang) : escHtml(l.text || " ")));
  }, [open, shown, f.path]);
  const name = f.path.split("/").pop() || f.path, dir = f.path.slice(0, f.path.length - name.length);
  const held = rv.k !== "idle", reverted = rv.k === "done" || rv.k === "undoing";
  const reveal = () => api("/api/reveal", { path: where + "/" + f.path }).then((x) => { if (!x || !x.ok) H.say && H.say("That file isn't there any more, or can't be shown here."); }, () => { H.say && H.say("Could not reach the app."); });
  return (
    <section class={"cd-file" + (open ? " open" : "") + (reverted ? " reverted" : "")} id={id}>
      <div class={"cd-fhw" + (held ? " held" : "")}>
        <button class="cd-fh" aria-expanded={open ? "true" : "false"} onClick={toggle} title={f.old ? f.old + " → " + f.path : f.path}>
          <svg class="cd-chev" width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.5 2 6.5 5l-3 3" /></svg>
          <span class={"cd-st s" + f.status} title={statusWord[f.status] || f.status}>{f.status}</span>
          <span class="cd-path">{f.old && <span class="cd-dir">{f.old} → </span>}<span class="cd-dir">{dir}</span><b>{name}</b></span>
          <span class="cd-pm">{f.add !== null && <i class="a">+{f.add}</i>}{f.del !== null && <i class="d">−{f.del}</i>}{f.add === null && <i>picture or other file</i>}</span>
        </button>
        <div class="cd-acts" role="group" aria-label={"What to do with " + name}>
          {!held && <button class="cd-act" onClick={() => askAbout(quoteOf(f.path, f.status, lines.length ? lines : parse(f.diff), -1))} title="Put a short quote of this change in the message box">Ask about this change</button>}
          {!held && where && f.status !== "D" && <button class="cd-act" onClick={reveal}>{MAC ? "Show in Finder" : "Show in folder"}</button>}
          <Revert f={f} r={r} rv={rv} setRv={setRv} />
        </div>
      </div>
      {open && (f.binary || f.add === null ? <p class="cd-note">This isn't a text file, so there are no lines to show.</p>
        : f.big ? <p class="cd-note">Too big to show here ({(f.add || 0) + (f.del || 0)} lines changed). Open the file in your editor to see it.</p>
        : !lines.length ? <p class="cd-note">{f.status === "D" ? "The file was deleted." : f.status === "R" ? "Only its name changed." : "Nothing to show."}</p>
        : <div class="cd-body"><Stacked lines={shown} html={html} ask={(at) => askAbout(quoteOf(f.path, f.status, lines, at))} />
            {lines.length > SHOW && !all && <button class="linkish cd-all" onClick={() => setAll(true)}>Show the other {lines.length - SHOW} lines</button>}</div>)}
    </section>
  );
}

export function ChangesSheet() {
  useTick();
  const s = sheet.use(), list = listOf(s.chat), on = changesShown(s);
  const [files, setFiles] = useState<FileDiff[] | null>(null), [err, setErr] = useState(""), [shut, setShut] = useState<Record<string, boolean>>({});
  const body = useRef<HTMLDivElement>(null), me = useRef<HTMLDivElement>(null);
  const pick = s.pick >= list.length ? list.length - 1 : s.pick;
  const range = pick < 0 ? (list.length ? { before: list[0].before, after: list[list.length - 1].after } : null) : list[pick] ? { before: list[pick].before, after: list[pick].after } : null;

  useEffect(() => {
    if (!on || !range) return;
    let live = true; setFiles(null); setErr(""); setShut({});
    api("/api/changes?chat=" + encodeURIComponent(s.chat) + "&before=" + range.before + "&after=" + range.after)
      .then((r) => { if (!live) return; if (r && r.ok) setFiles(r.files || []); else setErr((r && r.error) || "The changes couldn't be read."); })
      .catch(() => { if (live) setErr("The app didn't answer."); });
    return () => { live = false; };
  }, [on, range && range.before, range && range.after, s.chat]);
  useEffect(() => { if (on && me.current) me.current.focus(); }, [s.n]);
  if (!on) return null;

  const stats = pick < 0 ? (files || []) as FileStat[] : list[pick].files, sum = sumOf(stats);
  /* fewer files open at first when there are many: the first few, the rest folded */
  const isOpen = (f: FileDiff, i: number) => (f.path in shut ? !shut[f.path] : i < 8);
  const allOpen = !!files && files.every((f, i) => isOpen(f, i));
  const r: Range = { chat: s.chat, before: range ? range.before : "", after: range ? range.after : "", whole: pick < 0 };
  /* the project's folder, for "Show in Finder": only for a chat on this computer (another's files are there, not here) */
  const pc = H.agents && H.agents.get(s.chat), where = !machineOf(s.chat) && pc && pc.project && pc.project.path ? String(pc.project.path).replace(/[\\/]+$/, "") : "";
  const goFile = (i: number) => { const f = files && files[i]; if (!f) return; setShut((x) => ({ ...x, [f.path]: false })); requestAnimationFrame(() => { const el = document.getElementById("cd-f" + i); if (el && body.current) body.current.scrollTop = el.offsetTop - 4; }); };
  return (
    <div class="cd-sheet" role="region" aria-label="What this chat changed" tabIndex={-1} ref={me}
      onKeyDown={(e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); changesClose(); } }}>
      <div class="cd-head">
        <h3>Changes</h3>
        <label class="cd-pick">
          <select value={String(pick)} onChange={(e) => sheet.set({ ...sheet.get(), pick: +(e.target as HTMLSelectElement).value })} aria-label="Which changes">
            {list.map((t, i) => ({ t, i })).reverse().map(({ t, i }) => <option value={String(i)}>{(quote(t.ask || "") || "Turn " + t.turn) + " · " + t.files.length + (t.files.length === 1 ? " file" : " files")}</option>)}
            {list.length > 1 && <option value="-1">The whole chat</option>}
          </select>
          <svg width="9" height="9" viewBox="0 0 9 9" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 3.5l2.5 2.5L7 3.5" /></svg>
        </label>
        <span class="cd-sum">{files || pick >= 0 ? <><i class="a">+{sum.add}</i> <i class="d">−{sum.del}</i></> : ""}</span>
        <span class="grow" />
        {files && files.length > 1 && <button class="linkish cd-fold" onClick={() => setShut(Object.fromEntries(files.map((f) => [f.path, allOpen])))}>{allOpen ? "Fold all" : "Open all"}</button>}
        <button class="cd-x" title={"Close (" + labelOf("changes") + ")"} aria-label="Close changes" onClick={changesClose}>
          <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true"><path d="M2 2l6 6M8 2l-6 6" /></svg>
        </button>
      </div>
      {files && files.length > 1 && (
        <ul class="cd-files" aria-label="Files">
          {files.map((f, i) => <li><button onClick={() => goFile(i)} title={f.path}><span class={"cd-st s" + f.status}>{f.status}</span>{f.path.split("/").pop()}<i class="a">{f.add ? "+" + f.add : ""}</i><i class="d">{f.del ? "−" + f.del : ""}</i></button></li>)}
        </ul>
      )}
      <div class="cd-scroll" ref={body}>
        {err ? <p class="cd-note">{err}</p>
          : !files ? <p class="cd-note cd-wait">Reading the changes…</p>
          : !files.length ? <p class="cd-note">No files changed here.</p>
          : files.map((f, i) => <FileFold key={f.path} id={"cd-f" + i} f={f} r={r} where={where} open={isOpen(f, i)} toggle={() => setShut((x) => ({ ...x, [f.path]: isOpen(f, i) }))} />)}
        {pick >= 0 && list[pick].more ? <p class="cd-note">And {list[pick].more} more files.</p> : null}
      </div>
    </div>
  );
}
