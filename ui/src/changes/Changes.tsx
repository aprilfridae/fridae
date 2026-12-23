import { Coffee } from "../ui/Coffee";
/* Per-turn and whole-chat file diff sheet (after T3 Code's DiffPanel.tsx, MIT; see THIRD_PARTY.md). */
import { createContext } from "preact";
import { useContext, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";
import { cell, useStore } from "../store";
import { api } from "../api";
import { H } from "../chat/host";
import { useTick } from "../chat/chatStore";
import { labelOf, MAC } from "../palette/keys";
import { setText, text } from "../chat/compose";
import { isHome, machineOf } from "../remote/route";
import { findClose } from "../chat/Find";
import { head } from "../chat/Head";
import { highlight, langOf } from "../chat/highlight";
import { esc as escHtml } from "../chat/md";
import { Repository, useRepository, refreshRepository, type ChangeTab } from "../project/Repository";
import { Skyline } from "../project/Skyline";
import { baseName } from "../project/kind";
import { projectBadgeFor } from "../sidebar/ProjectBar";
import { ProjectBadgeMark } from "../ui/projectIcon";
import { SlideTabs, type SlideTabItem } from "../ui/SlideTabs";
import "./changes.css";

type Line = { t: " " | "-" | "+" | "@" | "\\"; text: string; old?: number; neu?: number };
function parse(diff: string): Line[] {
  const out: Line[] = [];
  let o = 0, n = 0;
  for (const raw of (diff || "").split("\n")) {
    const h = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@ ?(.*)$/.exec(raw);
    if (h) { o = +h[1]; n = +h[2]; out.push({ t: "@", text: h[3] || "" }); continue; }
    const c = raw[0];
    if (c === "+") out.push({ t: "+", text: raw.slice(1), neu: n++ });
    else if (c === "-") out.push({ t: "-", text: raw.slice(1), old: o++ });
    else if (c === "\\") out.push({ t: "\\", text: raw.slice(1).trim() });
    else if (c === " ") out.push({ t: " ", text: raw.slice(1), old: o++, neu: n++ });
  }
  return out;
}

export type FileStat = { path: string; old?: string; status: string; add: number | null; del: number | null };
export type TurnChanges = { turn: number; before: string; after: string; files: FileStat[]; more?: number; ask?: string };
type FileDiff = FileStat & { binary?: boolean; big?: boolean; diff: string };
type Range = { chat: string; before: string; after: string; whole: boolean };

export const sheet = cell({ open: false, chat: "", pick: 0, n: 0 });
const listOf = (id: string): TurnChanges[] => (id && H.agents?.get(id)?.changes) || [];
export const chatHasChanges = (id: string) => listOf(id).length > 0;
/** Why a chat with no recorded changes may still have changed files: a turn its project folder was too slow to read. */
const missedNote = (id: string) => {
  const why = H.agents?.get(id)?.changesMissed;
  return why === "slow" ? "This chat's changes weren't recorded: its project folder took too long to read."
    : why ? "This chat's changes couldn't be recorded." : "";
};

const parseCache = new WeakMap<FileDiff, Line[]>();
function parsedOf(f: FileDiff): Line[] {
  let lines = parseCache.get(f);
  if (!lines) { lines = parse(f.diff); parseCache.set(f, lines); }
  return lines;
}

const CACHE_TTL = 120_000, CACHE_MAX_ITEMS = 8, CACHE_MAX_BYTES = 2_000_000;
const diffCache = new Map<string, { files: FileDiff[]; until: number; bytes: number }>();
const inflight = new Map<string, Promise<FileDiff[]>>();
let cacheBytes = 0;

function cacheUrl(chat: string, before: string, after: string) {
  return `/api/changes?chat=${encodeURIComponent(chat)}&before=${before}&after=${after}`;
}
function cacheGet(url: string): FileDiff[] | undefined {
  const hit = diffCache.get(url);
  if (!hit) return undefined;
  if (hit.until <= Date.now()) { diffCache.delete(url); cacheBytes -= hit.bytes; return undefined; }
  // Refresh LRU order.
  diffCache.delete(url); diffCache.set(url, hit);
  return hit.files;
}
function cachePut(url: string, files: FileDiff[]) {
  const bytes = files.reduce((n, f) => n + (f.diff?.length || 0), 0);
  if (bytes > CACHE_MAX_BYTES) return;
  const old = diffCache.get(url);
  if (old) { diffCache.delete(url); cacheBytes -= old.bytes; }
  while (diffCache.size >= CACHE_MAX_ITEMS || (diffCache.size > 0 && cacheBytes + bytes > CACHE_MAX_BYTES)) {
    const oldest = diffCache.keys().next().value;
    if (!oldest) break;
    const entry = diffCache.get(oldest)!;
    diffCache.delete(oldest); cacheBytes -= entry.bytes;
  }
  diffCache.set(url, { files, until: Date.now() + CACHE_TTL, bytes });
  cacheBytes += bytes;
}
function fetchDiff(url: string): Promise<FileDiff[]> {
  const hit = cacheGet(url);
  if (hit) return Promise.resolve(hit);
  const existing = inflight.get(url);
  if (existing) return existing;
  const req = api(url).then((r) => {
    inflight.delete(url);
    if (!r?.ok) throw new Error(r?.error || "The changes couldn't be read.");
    const files: FileDiff[] = r.files || [];
    cachePut(url, files);
    return files;
  }, (err) => {
    inflight.delete(url);
    throw err instanceof Error ? err : new Error("The app didn't answer.");
  });
  inflight.set(url, req);
  return req;
}

export function changesPrefetch(chat: string, pick?: number) {
  const list = listOf(chat);
  if (!list.length) return;
  const idx = pick !== undefined ? (pick >= list.length ? list.length - 1 : pick) : list.length - 1;
  const range = idx < 0 ? { before: list[0].before, after: list[list.length - 1].after } : list[idx] ? { before: list[idx].before, after: list[idx].after } : null;
  if (!range) return;
  const url = cacheUrl(chat, range.before, range.after);
  if (cacheGet(url) || inflight.has(url)) return;
  fetchDiff(url).catch(() => {});
}

export function changesOpen(chat: string, pick?: number) {
  const list = listOf(chat), s = sheet.get();
  const nextPick = pick !== undefined ? pick : list.length - 1;
  changesPrefetch(chat, nextPick);
  findClose(); head.closeConv(); peekGone();
  sheet.set({ open: true, chat, pick: nextPick, n: s.n + 1 });
}
export const projectPath = () => H.curProj && !isHome(H.curProj) ? H.curProj : "";
export const changesShown = (s: { open: boolean; chat: string }) => s.open && s.chat === (H.current || "") && (!!projectPath() || chatHasChanges(s.chat));

export const peek = cell({ chat: "", n: 0 });
const PEEK_MS = 5000;
let peekT = 0;
export function changesPeek(chat: string) {
  const s = sheet.get();
  if (chat !== H.current || (s.open && s.chat === chat)) return;
  clearTimeout(peekT);
  const n = peek.get().n + 1;
  peek.set({ chat, n });
  changesPrefetch(chat);
  peekT = window.setTimeout(() => { if (peek.get().n === n) peek.set({ chat: "", n }); }, PEEK_MS);
}
export const peekShown = (k: { chat: string }) => !!k.chat && k.chat === H.current && listOf(k.chat).length > 0;
function peekGone() { clearTimeout(peekT); const k = peek.get(); if (k.chat) peek.set({ chat: "", n: k.n }); }
export function SeeChanges() {
  const k = peek.use();
  return <div class="hf-peek"><button class="see-changes" title="Show what this turn changed" onPointerEnter={() => k.chat && changesPrefetch(k.chat)} onFocus={() => k.chat && changesPrefetch(k.chat)} onClick={() => { const c = k.chat; peekGone(); if (c) changesOpen(c); }}>See changes?</button></div>;
}
export function changesClose(): boolean { const s = sheet.get(); if (s.open) sheet.set({ ...s, open: false }); return s.open; }
export function changesToggle() {
  const s = sheet.get(), id = H.current || "";
  if (s.open && s.chat === id) { changesClose(); return; }
  if (!projectPath() && !chatHasChanges(id)) { H.sayTop?.(missedNote(id) || "This chat hasn't changed any files yet."); return; }
  changesOpen(id);
}

const statusWord: Record<string, string> = { A: "New", M: "Changed", D: "Deleted", R: "Renamed" };
const sumOf = (files: FileStat[]) => files.reduce((s, f) => ({ add: s.add + (f.add || 0), del: s.del + (f.del || 0) }), { add: 0, del: 0 });
const quote = (s: string) => { const t = (s || "").replace(/\s+/g, " ").trim(); return t ? `“${t.length > 56 ? t.slice(0, 54).trimEnd() + "…" : t}”` : ""; };
const SHOW = 400;
const QUOTE_LINES = 14;
// A run shares a background and four preformatted columns. Keep the full
// diff selectable without mounting a grid and components for every line.
function stacked(lines: Line[], end: number, lang: string, ask: (at: number) => void) {
  const rows = [];
  for (let i = 0; i < end;) {
    const start = i, { t, text } = lines[i++];
    if (t === "@") {
      rows.push(<div class="cd-hunk" key={start}><span dangerouslySetInnerHTML={{ __html: text ? highlight(text, lang) : "⋯" }} /><button class="cd-hask" onClick={() => ask(start)}>Ask about this part</button></div>);
      continue;
    }
    while (i < end && lines[i].t === t) i++;
    const run = lines.slice(start, i);
    const kind = t === "+" ? "a" : t === "-" ? "d" : t === " " ? "c" : "x";
    const html = run.map((line, j) => start + j < SHOW && line.text.length <= 2048 && kind !== "x" ? highlight(line.text || " ", lang) : escHtml(line.text || " ")).join("\n");
    rows.push(<div class={"cd-l t" + kind} key={start}>
      <span class="cd-n">{run.map(l => l.old ?? " ").join("\n")}</span>
      <span class="cd-n">{run.map(l => l.neu ?? " ").join("\n")}</span>
      <span class="cd-s">{run.map(() => kind === "x" ? " " : t).join("\n")}</span>
      <code dangerouslySetInnerHTML={{ __html: html }} />
    </div>);
  }
  return <div class="cd-rows">{rows}</div>;
}

export function quoteOf(path: string, status: string, lines: Line[], at: number): string {
  const start = at >= 0 && lines[at]?.t === "@" ? at : lines.findIndex((l) => l.t === "@");
  if (start < 0) return `About ${path} (${(statusWord[status] || "changed").toLowerCase()} in this chat):\n\n`;
  const part: Line[] = [];
  for (let j = start + 1; j < lines.length && lines[j].t !== "@"; j++) if (lines[j].t !== "\\") part.push(lines[j]);
  const first = part.findIndex((l) => l.t !== " "), last = part.length - 1 - [...part].reverse().findIndex((l) => l.t !== " ");
  let body = first < 0 ? part : part.slice(Math.max(0, first - 1), Math.min(part.length, last + 2));
  const cut = body.length > QUOTE_LINES;
  if (cut) body = body.slice(0, QUOTE_LINES);
  const neu = body.map((l) => l.neu).filter((n): n is number => n !== undefined);
  const nums = neu.length ? neu : body.map((l) => l.old).filter((n): n is number => n !== undefined);
  const where = nums.length ? (Math.min(...nums) === Math.max(...nums) ? ", line " + nums[0] : `, lines ${Math.min(...nums)}–${Math.max(...nums)}`) : "";
  const bodyText = body.map((l) => l.t + l.text).join("\n") + (cut ? "\n…" : "");
  let fence = "```";
  while (bodyText.includes(fence)) fence += "`";
  return `About this change in ${path}${where}:\n${fence}diff\n${bodyText}\n${fence}\n\n`;
}

const CloseChanges = createContext<() => void>(changesClose);
function askAbout(q: string, close: () => void) {
  close();
  requestAnimationFrame(() => { const was = text().replace(/\s+$/, ""); setText(was ? was + "\n\n" + q : q, true); });
}

type Rv = { k: "idle" } | { k: "ask" } | { k: "busy" } | { k: "done"; undo: string } | { k: "undoing"; undo: string };
const rvKept = new Map<string, Rv>();
const askWord: Record<string, string> = { A: "Remove this new file?", D: "Bring this file back?", R: "Give it its old name back?", M: "Undo what changed in it?" };

function Revert({ f, r, rv, setRv }: { f: FileDiff; r: Range; rv: Rv; setRv(x: Rv): void }) {
  const me = useRef<HTMLDivElement>(null), was = useRef(0), busy = useRef(false);
  useLayoutEffect(() => {
    const el = me.current; if (!el) return;
    const to = el.offsetWidth, from = was.current; was.current = to;
    if (from && from !== to && !matchMedia("(prefers-reduced-motion: reduce)").matches)
      el.animate([{ width: from + "px" }, { width: to + "px" }], { duration: 260, easing: "cubic-bezier(.34,1.36,.5,1)" });
    const lost = !document.activeElement || document.activeElement === document.body;
    const sel = rv.k === "ask" ? ".cd-keep" : rv.k === "done" ? ".cd-yes" : rv.k === "idle" && lost && from ? ".cd-rvb" : "";
    if (sel) el.querySelector<HTMLButtonElement>(sel)?.focus();
  }, [rv.k]);

  const call = (url: string, body: any, start: Rv, onOk: (x: any) => Rv, fail: Rv, errMsg: string, netMsg: string) => {
    if (busy.current) return;
    busy.current = true; setRv(start);
    api(url, body)
      .then((x) => { if (x?.ok) { setRv(onOk(x)); if (H.current === r.chat) refreshRepository(projectPath()); } else { setRv(fail); H.sayTop?.(x?.error || errMsg); } })
      .catch(() => { setRv(fail); H.sayTop?.(netMsg); })
      .finally(() => { busy.current = false; });
  };
  const go = () => call("/api/changes/revert", { chat: r.chat, before: r.before, after: r.after, path: f.path, old: f.status === "R" ? f.old || "" : "" },
    { k: "busy" }, (x) => ({ k: "done", undo: x.undo }), { k: "idle" }, "That file couldn't be reverted.", "The app didn't answer, so nothing was changed.");
  const back = (undo: string) => call("/api/changes/put-back", { chat: r.chat, undo },
    { k: "undoing", undo }, () => ({ k: "idle" }), { k: "done", undo }, "That couldn't be put back.", "The app didn't answer, so nothing was put back.");
  const esc = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || rv.k !== "ask") return;
    e.preventDefault(); e.stopPropagation(); setRv({ k: "idle" });
    requestAnimationFrame(() => me.current?.querySelector<HTMLButtonElement>(".cd-rvb")?.focus());
  };
  return (
    <div class={"cd-rv k-" + rv.k} ref={me} onKeyDown={esc}>
      {rv.k === "idle" ? <button class="cd-act cd-rvb" onClick={() => setRv({ k: "ask" })} title={r.whole ? "Put it back as it was before this chat" : "Put it back as it was before this turn"}>Revert this file</button>
        : rv.k === "ask" || rv.k === "busy" ? <><span class="cd-q">{askWord[f.status] || askWord.M}</span><button class="cd-act cd-yes" disabled={rv.k === "busy"} onClick={go}>{rv.k === "busy" ? "Reverting…" : "Revert it"}</button><button class="cd-act cd-keep" disabled={rv.k === "busy"} onClick={() => setRv({ k: "idle" })}>Keep it</button></>
        : <><span class="cd-q">Reverted.</span><button class="cd-act cd-yes" disabled={rv.k === "undoing"} onClick={() => back(rv.undo)} title="Put back what was there before the revert">{rv.k === "undoing" ? "Putting it back…" : "Put it back"}</button></>}
    </div>
  );
}

const FOLD_MS = 260;
function FileFold({ f, open, toggle, id, r, where }: { f: FileDiff; open: boolean; toggle(): void; id: string; r: Range; where: string }) {
  const close = useContext(CloseChanges);
  const rvKey = `${r.chat}|${r.before}|${r.after}|${f.path}`;
  const [all, setAll] = useState(false), [rv, setRvState] = useState<Rv>(() => rvKept.get(rvKey) || { k: "idle" });
  const setRv = (x: Rv) => { if (x.k === "idle" || x.k === "ask") rvKept.delete(rvKey); else rvKept.set(rvKey, x); setRvState(x); };
  // Keep the body mounted through the collapse (and mount it shut before
  // opening) so the fold animates instead of popping: same entering/open/
  // leaving pattern as ThinkingBlock in Rows.tsx. Files open on first
  // render start expanded, so the sheet itself doesn't re-animate them.
  const [foldShown, setFoldShown] = useState(open), [foldOpen, setFoldOpen] = useState(open);
  useLayoutEffect(() => {
    if (open) {
      setFoldShown(true);
      let raf2 = 0; const raf1 = requestAnimationFrame(() => { raf2 = requestAnimationFrame(() => setFoldOpen(true)); });
      return () => { cancelAnimationFrame(raf1); cancelAnimationFrame(raf2); };
    }
    if (!foldShown) return;
    setFoldOpen(false);
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) { setFoldShown(false); return; }
    const t = window.setTimeout(() => setFoldShown(false), FOLD_MS);
    return () => clearTimeout(t);
  }, [open]);
  const lines = useMemo(() => (foldShown ? parsedOf(f) : []), [foldShown, f]);
  const rows = useMemo(() => foldShown ? stacked(lines, all ? lines.length : Math.min(SHOW, lines.length), langOf(f.path),
    at => askAbout(quoteOf(f.path, f.status, lines, at), close)) : null, [lines, all, foldShown, f.path, f.status]);
  const name = f.path.split("/").pop() || f.path, dir = f.path.slice(0, f.path.length - name.length);
  const held = rv.k !== "idle", reverted = rv.k === "done" || rv.k === "undoing";
  const reveal = () => api("/api/reveal", { path: `${where}/${f.path}` }).then((x) => { if (!x?.ok) H.sayTop?.("That file isn't there any more, or can't be shown here."); }, () => { H.sayTop?.("Could not reach the app."); });
  return (
    <section class={"cd-file" + (open ? " open" : "") + (foldShown ? " shown" : "") + (reverted ? " reverted" : "")} id={id}>
      <div class={"cd-fhw" + (held ? " held" : "")}>
        <button class="cd-fh" aria-expanded={open ? "true" : "false"} onClick={toggle} title={f.old ? `${f.old} → ${f.path}` : f.path}>
          <svg class="cd-chev" width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.5 2 6.5 5l-3 3" /></svg>
          <span class={"cd-st s" + f.status} title={statusWord[f.status] || f.status}>{f.status}</span>
          <span class="cd-path">{f.old && <span class="cd-dir">{f.old} → </span>}<span class="cd-dir">{dir}</span><b>{name}</b></span>
          <span class="cd-pm">{f.add !== null && <i class="a">+{f.add}</i>}{f.del !== null && <i class="d">−{f.del}</i>}{f.add === null && <i>picture or other file</i>}</span>
        </button>
        <div class="cd-acts" role="group" aria-label={"What to do with " + name}>
          {!held && <button class="cd-act" onClick={() => askAbout(quoteOf(f.path, f.status, lines.length ? lines : parsedOf(f), -1), close)} title="Put a short quote of this change in the message box">Ask about this change</button>}
          {!held && where && f.status !== "D" && <button class="cd-act" onClick={reveal}>{MAC ? "Show in Finder" : "Show in folder"}</button>}
          <Revert f={f} r={r} rv={rv} setRv={setRv} />
        </div>
      </div>
      {foldShown && <div class={"cd-expand" + (foldOpen ? " open" : "")} inert={!foldOpen} aria-hidden={foldOpen ? undefined : "true"}><div class="cd-expand-in">
        {f.binary || f.add === null ? <p class="cd-note">This isn't a text file, so there are no lines to show.</p>
        : f.big ? <p class="cd-note">Too big to show here ({(f.add || 0) + (f.del || 0)} lines changed). Open the file in your editor to see it.</p>
        : !lines.length ? <p class="cd-note">{f.status === "D" ? "The file was deleted." : f.status === "R" ? "Only its name changed." : "Nothing to show."}</p>
        : <div class="cd-body">{rows}
            {lines.length > SHOW && !all && <button class="linkish cd-all" onClick={() => setAll(true)}>Show the other {lines.length - SHOW} lines</button>}</div>}
      </div></div>}
    </section>
  );
}

export function ChangesSheet() {
  useTick();
  const s = sheet.use(),
    path = projectPath(),
    hasEdits = chatHasChanges(s.chat);
  return useMemo(() => <ChangesPanel key={JSON.stringify([s.n, path])} path={path} chat={s.chat} />, [s.n, path, s.chat, hasEdits]);
}

export function ChangesPanel({ path, chat, onClose }: { path: string; chat: string; onClose?: () => void }) {
  const close = onClose || changesClose;
  const projects = useStore((s) => s.projects),
    st = useRepository(path);
  const name = projects.find((p) => p.path === path)?.name || baseName(path) || "This chat";
  const badge = projectBadgeFor(projects, path, name);
  const [choice, select] = useState<ChangeTab>(() => (!path || chatHasChanges(chat) ? "chat" : "git"));
  const tab = st && !st.repo && choice !== "chat" ? "git" : choice;
  const me = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    me.current?.focus({ preventScroll: true });
  }, []);
  const items: SlideTabItem<ChangeTab>[] = [
    { id: "chat", label: "Chat edits", domId: "changes-chat" },
    { id: "git", label: "Git", count: st?.changes?.length, domId: "changes-git" },
  ];
  if (!st || st.repo) items.push({ id: "history", label: "History", domId: "changes-history" }, { id: "remote", label: "Remote", domId: "changes-remote" });
  return (
    <div
      class="sky-panel changes-panel"
      role="region"
      aria-label="Changes"
      ref={me}
      tabIndex={-1}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          close();
        }
      }}
    >
      <Skyline>
        <ProjectBadgeMark badge={badge} size="xl" />
        <div class="sky-title">
          <h2>Changes</h2>
          <div class="sky-sub">{name}</div>
        </div>
        {onClose && (
          <button class="cd-x" title={`Close (${labelOf("changes")})`} aria-label="Close changes" onClick={close}>
            <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true">
              <path d="M2 2l6 6M8 2l-6 6" />
            </svg>
          </button>
        )}
      </Skyline>
      {path && <SlideTabs<ChangeTab> items={items} value={tab} label="Changes" onChange={select} />}
      <div hidden={tab !== "chat"}>
        {chatHasChanges(chat) ? <CloseChanges.Provider value={close}><ChatEdits localChat={onClose ? chat : undefined} /></CloseChanges.Provider> : <p class="cd-note">{missedNote(chat) || "This chat hasn’t changed any files yet."}</p>}
      </div>
      {path && <Repository path={path} tab={tab} select={select} />}
    </div>
  );
}

function ChatEdits({localChat}: {localChat?: string}) {
  useTick();
  const global = sheet.use();
  const [localPick, setLocalPick] = useState<number | null>(null);
  const s = localChat ? { open: true, chat: localChat, pick: localPick ?? listOf(localChat).length - 1, n: 0 } : global;
  const list = listOf(s.chat), on = (!!localChat || s.chat === H.current) && list.length > 0;
  const pick = s.pick >= list.length ? list.length - 1 : s.pick;
  const range = pick < 0 ? (list.length ? { before: list[0].before, after: list[list.length - 1].after } : null) : list[pick] ? { before: list[pick].before, after: list[pick].after } : null;

  const pc = H.agents?.get(s.chat), where = !machineOf(s.chat) && pc?.project?.path ? String(pc.project.path).replace(/[\\/]+$/, "") : "";
  // Chat ticks can arrive on every token. The snapshot itself never streams.
  return useMemo(() => on && range
    ? <Snapshot key={JSON.stringify([s.chat, range.before, range.after])} setLocalPick={localChat ? setLocalPick : undefined} s={s} list={list} pick={pick} range={range} where={where} />
    : null, [on, s.chat, s.n, list, list.length, pick, range?.before, range?.after, where]);
}

function Snapshot({
  setLocalPick, s,
  list,
  pick,
  range,
  where,
}: {
  setLocalPick?: (n:number)=>void;
  s: ReturnType<typeof sheet.get>;
  list: TurnChanges[];
  pick: number;
  range: { before: string; after: string };
  where: string;
}) {
  const url = cacheUrl(s.chat, range.before, range.after);
  const [files, setFiles] = useState<FileDiff[] | null>(() => cacheGet(url) || null),
    [err, setErr] = useState(""),
    [shut, setShut] = useState<Record<string, boolean>>({});
  const body = useRef<HTMLDivElement>(null);
  const [selected, selectFile] = useState(0);
  useLayoutEffect(() => {
    const cached = cacheGet(url);
    if (cached) {
      setFiles(cached);
      return;
    }
    let live = true;
    fetchDiff(url)
      .then((result) => {
        if (live) setFiles(result);
      })
      .catch((e) => {
        if (live) setErr(e?.message || "The app didn't answer.");
      });
    return () => {
      live = false;
    };
  }, [url]);

  const stats = pick < 0 ? ((files || []) as FileStat[]) : list[pick].files,
    sum = sumOf(stats);
  const chips: FileStat[] = files || (pick >= 0 ? stats : []);
  const isOpen = (f: FileDiff) => !shut[f.path];
  const r: Range = { chat: s.chat, before: range?.before || "", after: range?.after || "", whole: pick < 0 };
  const goFile = (i: number) => {
    const f = files?.[i];
    if (!f) return;
    selectFile(i);
    setShut((x) => ({ ...x, [f.path]: false }));
    if (body.current) body.current.scrollTop = 0;
  };
  return (
    <div class="cd-sheet">
      <div class="cd-head">
        <label class="cd-pick">
          <select value={String(pick)} onChange={(e) => setLocalPick ? setLocalPick(+e.currentTarget.value) : sheet.set({ ...sheet.get(), pick: +(e.target as HTMLSelectElement).value })} aria-label="Which changes">
            {list
              .map((t, i) => ({ t, i }))
              .reverse()
              .map(({ t, i }) => (
                <option value={String(i)}>{`${quote(t.ask || "") || "Turn " + t.turn} · ${t.files.length} ${t.files.length === 1 ? "file" : "files"}`}</option>
              ))}
            {list.length > 1 && <option value="-1">The whole chat</option>}
          </select>
          <svg
            width="9"
            height="9"
            viewBox="0 0 9 9"
            fill="none"
            stroke="currentColor"
            stroke-width="1.5"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
          >
            <path d="M2 3.5l2.5 2.5L7 3.5" />
          </svg>
        </label>
        <span class="cd-sum">
          {files || pick >= 0 ? (
            <>
              <i class="a">+{sum.add}</i> <i class="d">−{sum.del}</i>
            </>
          ) : (
            ""
          )}
        </span>
        <span class="grow" />
        {files && files.length > 1 && (
          <button
            class="linkish cd-fold"
            onClick={() => {
              selectFile(selected === -1 ? 0 : -1);
              setShut({});
            }}
          >
            {selected === -1 ? "Single file" : "Show all files"}
          </button>
        )}
      </div>
      <div class="cd-split">
        <ul class="cd-files" aria-label="Files">
          {chips.map((f, i) => {
            const dir = f.path.slice(0, f.path.lastIndexOf("/") + 1);
            const prev = chips[i - 1]?.path || "";
            return (
              <li key={f.path}>
                {(i === 0 || dir !== prev.slice(0, prev.lastIndexOf("/") + 1)) && <small>{dir.slice(0, -1) || "Project root"}</small>}
                <button onClick={() => goFile(i)} title={f.path} aria-pressed={selected === i}>
                  <span class="cd-path">{f.path.slice(dir.length)}</span>
                  <i class="a">{f.add ? "+" + f.add : ""}</i>
                  <i class="d">{f.del ? "−" + f.del : ""}</i>
                </button>
              </li>
            );
          })}
        </ul>
        <div class="cd-scroll" ref={body}>
          {err ? (
            <Coffee icon="changes" title="Changes couldn’t load" body="Close this view and try again." raw={err} />
          ) : !files ? (
            <p class="cd-note cd-wait">Reading the changes…</p>
          ) : !files.length ? (
            <p class="cd-note">No files changed here.</p>
          ) : (
            files.map(
              (f, i) =>
                (i === selected || selected === -1) && (
                  <FileFold
                    key={f.path}
                    id={"cd-f" + i}
                    f={f}
                    r={r}
                    where={where}
                    open={isOpen(f)}
                    toggle={() => setShut((x) => ({ ...x, [f.path]: isOpen(f) }))}
                  />
                ),
            )
          )}
          {pick >= 0 && list[pick].more ? <p class="cd-note">And {list[pick].more} more files.</p> : null}
        </div>
      </div>
    </div>
  );
}
