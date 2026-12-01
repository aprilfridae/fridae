/* What a chat changed in its project's files: grown out of the chat bar's tab over the conversation (never in from
   the side), opened by Command+D, by a turn's "Changed 3 files" line, or from the palette. Each turn that changed
   something is one choice (named by the message that asked for it), and so is the whole chat. Each file is a fold:
   its name with how many lines were added and taken out, and under it the changes, in one column or side by side.
   After T3 Code's diff panel (MIT; see THIRD_PARTY.md: DiffPanel.tsx): the app keeps a copy of the project before and
   after every turn (app-rs: the turn snapshots), and this asks it for the difference (/api/changes). */
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { cell } from "../store";
import { api } from "../api";
import { H } from "../chat/host";
import { useTick } from "../chat/chatStore";
import { labelOf } from "../palette/keys";
import { findClose } from "../chat/Find";
import { parse, pairs, type Line } from "./diff";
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
function Stacked({ lines }: { lines: Line[] }) {
  return <div class="cd-rows">{lines.map((ln, i) => ln.t === "@"
    ? <div class="cd-hunk" key={i}>{ln.text || "⋯"}</div>
    : <div class={"cd-l t" + (ln.t === "+" ? "a" : ln.t === "-" ? "d" : ln.t === "\\" ? "x" : "c")} key={i}><Num n={ln.old} /><Num n={ln.neu} /><span class="cd-s">{ln.t === "\\" ? "" : ln.t}</span><code>{ln.text || " "}</code></div>)}</div>;
}
function Split({ lines }: { lines: Line[] }) {
  const ps = pairs(lines);
  const side = (ln: Line | null, which: "l" | "r") => !ln ? <div class="cd-l te"><Num /><span class="cd-s" /><code> </code></div>
    : <div class={"cd-l t" + (ln.t === "+" ? "a" : ln.t === "-" ? "d" : ln.t === "\\" ? "x" : "c")}><Num n={which === "l" ? ln.old : ln.neu} /><span class="cd-s">{ln.t === " " || ln.t === "\\" ? "" : ln.t}</span><code>{ln.text || " "}</code></div>;
  return <div class="cd-rows split">{ps.map((p, i) => p.hunk !== undefined ? <div class="cd-hunk" key={i}>{p.hunk || "⋯"}</div> : <div class="cd-pair" key={i}>{side(p.l, "l")}{side(p.r, "r")}</div>)}</div>;
}

function FileFold({ f, split, open, toggle, id }: { f: FileDiff; split: boolean; open: boolean; toggle(): void; id: string }) {
  const [all, setAll] = useState(false);
  const lines = useMemo(() => parse(f.diff), [f.diff]);
  const shown = all ? lines : lines.slice(0, SHOW);
  const name = f.path.split("/").pop() || f.path, dir = f.path.slice(0, f.path.length - name.length);
  return (
    <section class={"cd-file" + (open ? " open" : "")} id={id}>
      <button class="cd-fh" aria-expanded={open ? "true" : "false"} onClick={toggle} title={f.old ? f.old + " → " + f.path : f.path}>
        <svg class="cd-chev" width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.5 2 6.5 5l-3 3" /></svg>
        <span class={"cd-st s" + f.status} title={statusWord[f.status] || f.status}>{f.status}</span>
        <span class="cd-path">{f.old && <span class="cd-dir">{f.old} → </span>}<span class="cd-dir">{dir}</span><b>{name}</b></span>
        <span class="cd-pm">{f.add !== null && <i class="a">+{f.add}</i>}{f.del !== null && <i class="d">−{f.del}</i>}{f.add === null && <i>picture or other file</i>}</span>
      </button>
      {open && (f.binary || f.add === null ? <p class="cd-note">This isn't a text file, so there are no lines to show.</p>
        : f.big ? <p class="cd-note">Too big to show here ({(f.add || 0) + (f.del || 0)} lines changed). Open the file in your editor to see it.</p>
        : !lines.length ? <p class="cd-note">{f.status === "D" ? "The file was deleted." : f.status === "R" ? "Only its name changed." : "Nothing to show."}</p>
        : <div class="cd-body">{split ? <Split lines={shown} /> : <Stacked lines={shown} />}
            {lines.length > SHOW && !all && <button class="linkish cd-all" onClick={() => setAll(true)}>Show the other {lines.length - SHOW} lines</button>}</div>)}
    </section>
  );
}

export function ChangesSheet() {
  useTick();
  const s = sheet.use(), list = listOf(s.chat), on = changesShown(s);
  const [split, setSplit] = useState(() => { try { return localStorage.getItem("cd-split") === "1"; } catch (e) { return false; } });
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
  useEffect(() => { try { localStorage.setItem("cd-split", split ? "1" : "0"); } catch (e) {} }, [split]);
  if (!on) return null;

  const stats = pick < 0 ? (files || []) as FileStat[] : list[pick].files, sum = sumOf(stats);
  /* fewer files open at first when there are many: the first few, the rest folded */
  const isOpen = (f: FileDiff, i: number) => (f.path in shut ? !shut[f.path] : i < 8);
  const allOpen = !!files && files.every((f, i) => isOpen(f, i));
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
        <div class="seg cd-seg" role="group" aria-label="How to show the lines">
          <button class={split ? "" : "on"} aria-pressed={split ? "false" : "true"} onClick={() => setSplit(false)}>One column</button>
          <button class={split ? "on" : ""} aria-pressed={split ? "true" : "false"} onClick={() => setSplit(true)}>Side by side</button>
        </div>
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
          : files.map((f, i) => <FileFold key={f.path} id={"cd-f" + i} f={f} split={split} open={isOpen(f, i)} toggle={() => setShut((x) => ({ ...x, [f.path]: isOpen(f, i) }))} />)}
        {pick >= 0 && list[pick].more ? <p class="cd-note">And {list[pick].more} more files.</p> : null}
      </div>
    </div>
  );
}

/* the line at the end of a turn that changed files: how many, and the way to see them */
export function ChangedLine({ p, t }: { p: any; t: TurnChanges }) {
  const sum = sumOf(t.files), n = t.files.length + (t.more || 0);
  const go = () => { const i = (p.changes || []).indexOf(t); changesOpen(p.id, i < 0 ? undefined : i); };
  return (
    <div class="cd-line">
      <svg width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 2.5h5.5L13 6v7.5H4z" /><path d="M9.5 2.5V6H13" /></svg>
      <span>Changed {n} {n === 1 ? "file" : "files"}</span>
      <span class="cd-sum"><i class="a">+{sum.add}</i> <i class="d">−{sum.del}</i></span>
      <button class="linkish" data-opens-drawer onClick={go}>Show changes</button>
    </div>
  );
}
