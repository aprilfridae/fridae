/* Overview's Knowledge map: every note and skill the librarian can read (the app's vault and the user's Knowledge,
   in their categories and sections, and each game's notes) as a point in 3D, with a line for each [[link]] (kmap.ts
   draws it). A box finds a note by its name and flies to it; a press on a note opens it beside the map (a skill opens
   its SKILL.md), where its own [[links]] fly on to the notes they name, and "Open in editor" opens the file in the
   program that opens Markdown files. A press on a category's or section's name flies there; Escape closes the note,
   or else steps back out one level; a double-click shows everything. */
import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { at } from "../remote/route";
import { useHeadlessServers } from "../agents/servers";
import { cell, store } from "../store";
import { md } from "../chat/md";
import { wireChips } from "../chat/appTools";
import { KnowledgeMap, learned, linkKey, shown, type Graph } from "./kmap";
import { pointerMoved, useSlideOn } from "../ui/slide";
import { setMode } from "./mode";
import "../palette/palette.css";

let current: KnowledgeMap | null = null;
/* What a check may look at (fridae.overview.knowledge()): the notes, links and frames of the map, when it is open;
   knowledge(true) adds where each note and cluster is in the window; knowledge(true, "settle") first brings the
   layout to rest at once (and says how long that took) */
export function kstats(where?: boolean, how?: string) {
  if (!current) return null;
  const ms = how === "settle" ? current.settle() : undefined;
  return Object.assign(current.stats(!!where), ms === undefined ? {} : { settleMs: ms });
}

/* The note's words for the panel: its front matter, comments and quote marks left out, then the chat's markdown, then
   each [[link]] made a link that flies to the note it names (or plain words when it names no note). What each link
   names comes from the server (`targets`: {link key: note id}), which tells apart notes with the same name. */
function render(text: string, title: string, targets: Record<string, number>) {
  let t = text.replace(/\r/g, "").replace(/^---\n[\s\S]*?\n---\n/, "").replace(/<!--[\s\S]*?-->/g, "");
  /* a quote's marks go; a callout's "[!tip] Title" line is its title in bold (its kind when it has none) */
  t = t.split("\n").map((l) => l.replace(/^\s*>\s?/, "").replace(/^\[!(\w+)\][+-]?\s*(.*)$/, (_m, w: string, title: string) => "**" + (title.trim() || w.charAt(0).toUpperCase() + w.slice(1)) + "**")).join("\n");
  /* the note's own first heading says what the panel's title already says */
  t = t.replace(/^\s*#\s+(.+)\n/, (all, h: string) => (h.trim().toLowerCase() === title.trim().toLowerCase() ? "" : all));
  /* a table's "[[Note\|words]]": its "\|" is kept from the table's own "|" until the link is made */
  t = t.replace(/\[\[[^\]\n]*\]\]/g, (l) => l.replace(/\\\|/g, "\u0001"));
  const unesc = (s: string) => s.replace(/&quot;/g, '"').replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
  return md(t).split(/(<pre>[\s\S]*?<\/pre>|<code>[\s\S]*?<\/code>)/).map((part, i) => (i % 2 ? part : part.replace(/!?\[\[([^\]]+)\]\]/g, (_m, inner: string) => {
    const raw = unesc(inner).replace(/\u0001/g, "|"), shown = raw.includes("|") ? raw.split("|").slice(1).join("|") : raw.split("#")[0] || raw, key = linkKey(raw);
    const words = shown.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    const to = Object.prototype.hasOwnProperty.call(targets, key) ? Number(targets[key]) : -1;
    return to >= 0 ? '<a href="#" class="kn-link" data-to="' + to + '" title="Go to this note">' + words + "</a>" : '<span class="kn-miss" title="No note by this name">' + words + "</span>";
  }))).join("");
}

/* the server's link targets ({link key: its note number}) as numbers on the map, leaving out notes not drawn */
let onMap: Int32Array | null = null;
function mapped(t: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  if (!t || typeof t !== "object") return out;
  for (const [k, v] of Object.entries(t as Record<string, unknown>)) { const i = Number(v), j = onMap && i >= 0 && i < onMap.length ? onMap[i] : i; if (j >= 0) out[k] = j; }
  return out;
}

/* "Learned by Fridae": the one filter on the map, beside its "?" (shown once Fridae has made something). On, the notes
   and skills the learning reviewer or an AI made stay bright and the rest fade back. */
export const learnedOnly = cell(false);
function LearnedChip({ map }: { map: KnowledgeMap }) {
  const on = learnedOnly.use();
  useEffect(() => { map.showLearned(on); }, [on, map]);
  if (!map.learnedCount) return null;
  const n = map.learnedCount, says = n + (n === 1 ? " note or skill Fridae made" : " notes and skills Fridae made");
  return (
    <button class={"kn-chip" + (on ? " on" : "")} id="kn-learned" aria-pressed={on} title={on ? "Show every note" : "Show only the " + says} onClick={() => learnedOnly.set(!on)}>
      <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.2" aria-hidden="true"><circle cx="6" cy="6" r="1.8" fill="currentColor" stroke="none" /><circle cx="6" cy="6" r="4.4" /></svg>
      <span class="kn-chip-t">Learned by Fridae</span><span class="kn-chip-n">{n}</span>
    </button>
  );
}

type MemMeta = { kind: string; title: string; project?: string; tags?: string[] };
const MEM_KINDS = new Set(["about", "rule", "note", "reflection"]);
function stripMemHeading(raw: string, title: string) {
  const norm = raw.replace(/\r/g, "");
  const m = norm.match(/^#\s+([^\n]+)\n\n([\s\S]*)$/);
  const body = m && m[1].trim().toLowerCase() === title.trim().toLowerCase() ? m[2] : norm;
  return body === "*(No content)*" ? "" : body;
}

function Panel({ map, i, go, close, reload, machine = "" }: { map: KnowledgeMap; i: number; go(i: number): void; close(): void; reload(): void; machine?: string }) {
  const note = map.g.notes[i], [text, setText] = useState<string | null>(null), targets = useRef<Record<string, number>>({}), [err, setErr] = useState(""), [said, setSaid] = useState("");
  const [editing, setEditing] = useState(false), [draft, setDraft] = useState(""), [confirmDel, setConfirmDel] = useState(false), [busy, setBusy] = useState(false);
  const body = useRef<HTMLDivElement>(null), box = useRef<HTMLElement>(null), ta = useRef<HTMLTextAreaElement>(null);
  const pathRef = useRef(note.path), memKind = useRef(""), memMeta = useRef<MemMeta | null>(null);
  pathRef.current = note.path;
  /* the map's middle moves to the part the panel leaves uncovered, so a note flown to is not behind it (none when
     the panel lies across the whole width, on a narrow window) */
  useEffect(() => {
    const el = box.current!, host = el.parentElement!;
    const put = () => { const left = el.offsetLeft, w = host.clientWidth; map.space?.setInset(left > w * 0.3 ? w - left : 0); };
    const ro = new ResizeObserver(put); ro.observe(el); ro.observe(host); put();
    return () => { ro.disconnect(); map.space?.setInset(0); };
  }, [map]);
  const linked = useMemo(() => map.near[i].slice().sort((a, b) => map.g.notes[a].title.localeCompare(map.g.notes[b].title)), [map, i]);
  useEffect(() => {
    let live = true; setText(null); setErr(""); setSaid(""); setEditing(false); setConfirmDel(false); setBusy(false); setDraft(""); memKind.current = note.kind || ""; memMeta.current = null;
    api(at(machine, "/api/knowledge-note?path=" + encodeURIComponent(note.path))).then((r) => {
      if (!live) return;
      if (r && r.ok) { targets.current = mapped(r.targets); if (typeof r.memory_kind === "string" && r.memory_kind) memKind.current = r.memory_kind; setText(r.text || ""); }
      else setErr((r && r.error) || "That note could not be read.");
    }, () => live && setErr("That note could not be read."));
    return () => { live = false; };
  }, [note.path, machine]);
  useEffect(() => { if (!editing && body.current) { body.current.innerHTML = text === null ? "" : render(text, note.title, targets.current); wireChips(body.current, ""); (body.current.parentElement as HTMLElement).scrollTop = 0; } }, [text, editing]);
  const click = (ev: MouseEvent) => {
    const a = (ev.target as HTMLElement).closest("a.kn-link") as HTMLElement | null;
    if (!a) return;
    ev.preventDefault(); go(+a.dataset.to!);
  };
  const openEditor = async () => { const r = await api("/api/knowledge-open", { path: note.path }).catch(() => null); setSaid(r && r.ok ? "" : (r && r.error) || "It could not be opened."); };
  const c = map.colour(i), place = map.place(i), skill = note.kind === "skill", isMem = note.path.startsWith("memory://"), isAbout = note.path === "memory://about/you";
  const memId = isMem ? note.path.slice("memory://".length) : "";
  const where = place.kind === "game" ? "Game: " + place.section : place.section && place.section !== "Skills" ? place.section : "";
  const startEdit = async () => {
    if (busy || text === null) return;
    setConfirmDel(false); setSaid(""); setBusy(true);
    const kindHint = MEM_KINDS.has(memKind.current) ? memKind.current : (note.kind && MEM_KINDS.has(note.kind) ? note.kind : "");
    const qs = kindHint ? "?kind=" + encodeURIComponent(kindHint) : "";
    const r: any = await api(at(machine, "/api/memory" + qs)).catch(() => null);
    if (pathRef.current !== note.path) return;
    const hit = Array.isArray(r?.entries) ? r.entries.find((e: any) => e && e.id === memId) : null;
    if (hit) {
      memMeta.current = {
        kind: typeof hit.kind === "string" && MEM_KINDS.has(hit.kind) ? hit.kind : (kindHint || "note"),
        title: typeof hit.title === "string" ? hit.title : note.title,
        project: typeof hit.project === "string" && hit.project.trim() ? hit.project : undefined,
        tags: Array.isArray(hit.tags) ? hit.tags.filter((t: unknown): t is string => typeof t === "string") : undefined,
      };
      setDraft(typeof hit.content === "string" ? hit.content : stripMemHeading(text, note.title));
    } else {
      memMeta.current = { kind: kindHint || "note", title: note.title };
      setDraft(stripMemHeading(text, note.title));
    }
    setBusy(false); setEditing(true);
    requestAnimationFrame(() => ta.current?.focus());
  };
  const saveEdit = async () => {
    if (busy) return;
    if (!draft.trim()) { setSaid("Write something to save."); return; }
    setBusy(true); setSaid("");
    const meta = memMeta.current || { kind: MEM_KINDS.has(memKind.current) ? memKind.current : "note", title: note.title };
    const title = (meta.title || note.title || "").trim() || (meta.kind === "about" ? "About you" : "Note");
    const content = draft.trimEnd();
    const payload: Record<string, unknown> = {
      action: "upsert",
      id: memId,
      kind: meta.kind,
      title,
      content,
      project: meta.project || undefined,
    };
    if (meta.tags && meta.tags.length) payload.tags = meta.tags;
    const r: any = await api(at(machine, "/api/memory"), payload).catch(() => null);
    if (pathRef.current !== note.path) return;
    setBusy(false);
    if (!r || r.ok === false) { setSaid((r && r.error) || "Could not save."); return; }
    const savedContent = r.entry && typeof r.entry.content === "string" ? r.entry.content : content;
    const savedTitle = r.entry && typeof r.entry.title === "string" && r.entry.title.trim() ? r.entry.title.trim() : title;
    setText(savedTitle ? `# ${savedTitle}\n\n${savedContent}` : savedContent);
    setEditing(false);
  };
  const doDelete = async () => {
    if (busy) return;
    setBusy(true); setSaid("");
    const r: any = await api(at(machine, "/api/memory"), { action: "delete", id: memId }).catch(() => null);
    if (pathRef.current !== note.path) return;
    if (!r || r.ok === false) { setBusy(false); setConfirmDel(false); setSaid((r && r.error) || "Could not delete."); return; }
    close(); reload();
  };
  return (
    <aside class="kn-panel" ref={box} aria-label={"The note " + note.title}>
      <header class="kn-head">
        <div class="kn-title"><h2>{note.title}</h2>
          <dl class="kn-where">
            <div><dt>Category</dt><dd><i class={skill ? "skill" : ""} style={{ background: c }} />{place.category}</dd></div>
            {where && <div><dt>Section</dt><dd>{where}</dd></div>}
            {skill && <div><dt>Kind</dt><dd>Skill</dd></div>}
            {isMem && <div><dt>Source</dt><dd>Unified memory</dd></div>}
            {learned(note) && <div><dt>Made by</dt><dd>{note.madeBy === "reviewer" ? "Fridae's reviewer" : "An AI in a chat"}{note.state === "stale" ? " · unused" : ""}</dd></div>}
          </dl></div>
        <button class="icon kn-x" aria-label="Close the note" title="Close the note" onClick={close}><svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><path d="M2.5 2.5l7 7M9.5 2.5l-7 7" /></svg></button>
      </header>
      {!editing && (
        <div class="kn-acts">
          {isAbout ? (
            <button class="pill sm" onClick={() => setMode("about")}>Edit in What Fridae knows</button>
          ) : isMem ? (
            <>
              <button class="pill sm" onClick={startEdit} disabled={busy || text === null}>Edit</button>
              {confirmDel ? (
                <span class="kn-confirm">
                  <span>Delete?</span>
                  <button class="pill sm danger" onClick={doDelete} disabled={busy}>{busy ? "Deleting…" : "Yes"}</button>
                  <button class="pill sm" onClick={() => setConfirmDel(false)} disabled={busy}>No</button>
                </span>
              ) : (
                <button class="pill sm" onClick={() => { setConfirmDel(true); setSaid(""); }} disabled={busy}>Delete</button>
              )}
            </>
          ) : !machine ? (
            <button class="pill sm" onClick={openEditor} title={note.path}>Open in editor</button>
          ) : null}
        </div>
      )}
      {said && <p class="kn-said" role="status">{said}</p>}
      {err ? <p class="kn-said" role="status">{err}</p> : text === null ? <p class="kn-wait">Opening…</p> : null}
      {editing ? (
        <div class="kn-edit" key="edit">
          <textarea
            class="kn-ta"
            ref={ta}
            aria-label={"Edit " + note.title}
            value={draft}
            disabled={busy}
            onInput={(ev) => { setDraft((ev.target as HTMLTextAreaElement).value); if (said) setSaid(""); }}
            onKeyDown={(ev) => {
              if (ev.key === "Escape" && !busy) { ev.preventDefault(); setEditing(false); setSaid(""); }
              else if ((ev.metaKey || ev.ctrlKey) && ev.key === "Enter" && !busy) { ev.preventDefault(); void saveEdit(); }
            }}
          />
          <div class="kn-edit-acts">
            <button class="pill sm" onClick={() => { setEditing(false); setSaid(""); }} disabled={busy}>Cancel</button>
            <button class="pill sm main" onClick={saveEdit} disabled={busy}>{busy ? "Saving…" : "Save"}</button>
          </div>
        </div>
      ) : (
        <div class="kn-scroll" key="view">
          {linked.length > 0 && <details class="kn-linked" open>
            <summary>{linked.length === 1 ? "1 linked note" : linked.length + " linked notes"}</summary>
            <ul>{linked.map((j) => <li key={j}><button title={"Go to " + map.g.notes[j].title} onClick={() => go(j)}><i style={{ background: map.colour(j) }} />{map.g.notes[j].title}</button></li>)}</ul>
          </details>}
          <div class="prose kn-body" ref={body} onClick={click} />
        </div>
      )}
    </aside>
  );
}

/* "Roblox · UI and UX", "Roblox · Skills", "Fridae" */
function foundWhere(map: KnowledgeMap, i: number) { const at = map.place(i); return at.section ? at.category + " · " + at.section : at.category; }

/* Find a note: Command+F on the map grows it out of the Overview's tab (Overview.tsx), as Find in a chat grows out of
   the chat's; Escape, or a note picked, puts it back. It finds notes by their name, the best linked first. */
export const noteFind = cell({ open: false, n: 0 });
export function noteFindOpen() { const f = noteFind.get(); noteFind.set({ open: true, n: f.n + 1 }); }
export function noteFindClose() { const f = noteFind.get(); if (f.open) noteFind.set({ ...f, open: false }); }
/* the map in front, handed over once it is made */
const finder = cell<{ map: KnowledgeMap; go(i: number): void } | null>(null);
export const useNoteMap = () => !!finder.use();
/* the map's categories, for Overview's list in the sidebar (OvNav.tsx): each with how many notes it holds, and the way
   to fly to it; null until the map is made */
export function useKnowCats(): { name: string; n: number; go(): void }[] | null {
  const f = finder.use(); if (!f) return null;
  const m = f.map, n = m.cats.map(() => 0);
  m.catOf.forEach((c) => { if (c >= 0 && c < n.length) n[c]++; });
  return m.cats.map((name, c) => ({ name, n: n[c], go: () => m.frameCat(c) }));
}

export function NoteFind() {
  const f = finder.use(), nf = noteFind.use();
  const [q, setQ] = useState(""), [at, setAt] = useState(0);
  const input = useRef<HTMLInputElement>(null), list = useRef<HTMLDivElement>(null), pill = useRef<HTMLDivElement>(null);
  const map = f && f.map;
  /* opened (again): the keyboard in the box, what was typed chosen */
  useEffect(() => { if (!nf.open) return; setAt(0); requestAnimationFrame(() => { if (input.current) { input.current.focus(); input.current.select(); } }); }, [nf.n]);
  /* the notes whose name holds the words (those it starts with first), the best linked first; with nothing typed,
     the best linked of all */
  const found = useMemo(() => {
    if (!map) return [] as number[];
    const w = q.trim().toLowerCase(), by = (a: number, b: number) => map.degree[b] - map.degree[a];
    if (!w) return map.g.notes.map((_, i) => i).sort(by).slice(0, 8);
    const starts: number[] = [], has: number[] = [];
    map.g.notes.forEach((x, i) => { const t = x.title.toLowerCase(); if (t.startsWith(w)) starts.push(i); else if (t.includes(w)) has.push(i); });
    return starts.sort(by).concat(has.sort(by)).slice(0, 40);
  }, [q, map]);
  const sel = Math.min(at, Math.max(0, found.length - 1));
  useSlideOn(list, pill, ".pal-row.on", sel, found);
  if (!f || !map) return null;
  const pick = (i: number) => { f.go(i); setQ(""); setAt(0); noteFindClose(); };
  const key = (ev: KeyboardEvent) => {
    if (ev.isComposing) return;
    if (ev.key === "ArrowDown" && found.length) { ev.preventDefault(); setAt((sel + 1) % found.length); }
    else if (ev.key === "ArrowUp" && found.length) { ev.preventDefault(); setAt((sel - 1 + found.length) % found.length); }
    else if (ev.key === "Enter" && found.length) { ev.preventDefault(); pick(found[sel]); }
    else if (ev.key === "Escape") { ev.preventDefault(); ev.stopPropagation(); noteFindClose(); }
  };
  return (
    <div class="pal in-drawer kn-find" role="dialog" aria-label="Find a note">
      <div class="pal-in">
        <svg width="18" height="18" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><circle cx="7" cy="7" r="4.75" /><path d="m10.6 10.6 3.4 3.4" /></svg>
        <input ref={input} placeholder="Find a note" aria-label="Find a note by its name" value={q} spellcheck={false} autocomplete="off" maxLength={200}
          role="combobox" aria-expanded="true" aria-controls="kn-found" onInput={(ev) => { setQ((ev.target as HTMLInputElement).value); setAt(0); }} onKeyDown={key} />
      </div>
      <div class="pal-list" id="kn-found" role="listbox" aria-label="Notes found" ref={list} data-fit>
        <div class="pal-inner">
          <div class="slide-hi" ref={pill} aria-hidden="true" />
          {found.length > 0 && <div class="pal-group" role="group" aria-label={q.trim() ? "Notes" : "Most linked"}>
            <h6>{q.trim() ? "Notes" : "Most linked"}</h6>
            {found.map((i, k) => (
              <button key={i} class={"pal-row" + (k === sel ? " on" : "")} role="option" aria-selected={k === sel} tabIndex={-1}
                onMouseDown={(ev) => ev.preventDefault()} onMouseMove={(ev) => { if (pointerMoved(ev) && k !== sel) setAt(k); }} onClick={() => pick(i)}>
                <span class="pal-txt"><b>{map.g.notes[i].title}</b><small>{foundWhere(map, i)}</small></span>
              </button>
            ))}
          </div>}
          {!found.length && <p class="pal-none">No note by that name</p>}
        </div>
      </div>
      <div class="pal-foot"><span><kbd>↑</kbd><kbd>↓</kbd> to move</span><span><kbd>↵</kbd> to open</span><span class="grow" /><span><kbd>esc</kbd> to close</span></div>
    </div>
  );
}

export function Knowledge() {
  const { primary, loading: serversLoading } = useHeadlessServers();
  const machine = primary ? primary.id : "";
  const host = useRef<HTMLDivElement>(null), again = useRef<() => void>(() => {});
  const [map, setMap] = useState<KnowledgeMap | null>(null), [state, setState] = useState<"loading" | "ready" | "empty" | "no3d" | "error">("loading");
  const [open, setOpen] = useState(-1), opened = useRef(open); opened.current = open;
  /* a note found again that is already open flies to it again */
  useEffect(() => {
    if (!map) return;
    finder.set({ map, go: (i) => { if (opened.current === i) map.pick(i, true); setOpen(i); } });
    return () => { finder.set(null); noteFindClose(); };
  }, [map]);
  useEffect(() => {
    if (serversLoading) return;
    let live = true, km: KnowledgeMap | null = null, begun = false, seq = 0;
    setMap(null);
    setOpen(-1);
    setState("loading");
    /* the notes are fetched from the paired server (when available) and the 3D code loaded the first time the map is in front */
    const begin = () => {
      if (begun || store.get().nav.view !== "all") return;
      begun = true;
      const my = ++seq;
      api(at(machine, "/api/knowledge-graph")).then(async (g: Graph) => {
        if (!live || my !== seq) return;
        if (!g || !Array.isArray(g.notes)) { begun = false; setState("error"); return; }
        if (!g.notes.length) { setState("empty"); return; }
        /* skills put away are not drawn at all */
        const view = shown(g); onMap = view.at;
        const next = new KnowledgeMap(host.current!, view.g, (i) => setOpen(i), () => {});
        km = current = next;
        const ok = await next.start().catch(() => false);
        if (!live || my !== seq) { next.dispose(); if (current === next) current = null; return; }
        if (!ok) { next.dispose(); km = current = null; setState("no3d"); return; }
        setMap(next); setState("ready");
      }, () => { if (live && my === seq) { begun = false; setState("error"); } });   /* (not given up on: Try again, or coming back to Overview, asks once more) */
    };
    again.current = () => {
      km?.dispose();
      if (current === km) current = null;
      km = null;
      begun = false;
      setMap(null);
      setOpen(-1);
      setState("loading");
      begin();
    };
    begin();
    /* Overview came back to the front, or went: the map looks whether it can be seen */
    let view = store.get().nav.view;
    const off = store.subscribe(() => { const v = store.get().nav.view; if (v !== view) { view = v; begin(); km?.wake(); } });
    return () => { live = false; off(); km?.dispose(); if (current === km) current = null; };
  }, [machine, serversLoading]);
  useEffect(() => { if (map) map.pick(open, open >= 0); }, [open, map]);
  /* Escape closes the note; with no note open, it steps back out one level (a section to its category, a category to
     everything) */
  useEffect(() => {
    const esc = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape" || ev.defaultPrevented || (ev.target as HTMLElement).closest?.("input, textarea, [contenteditable]")) return;
      if (store.get().settings.open || store.get().usageOpen || store.get().routinesOpen || document.body.classList.contains("pd-open") || document.querySelector(".dlg-wrap")) return;   /* overlays over the map close first */
      if (open >= 0) { setOpen(-1); return; }
      if (map && map.seen() && map.back()) ev.preventDefault();
    };
    document.addEventListener("keydown", esc); return () => document.removeEventListener("keydown", esc);
  }, [open, map]);
  const words = { loading: "Gathering your notes…", empty: "No notes yet. Notes the agents write, your own notes and the guides show up here.", no3d: "This window cannot draw the map in 3D.", error: "The map could not be made.", ready: "" }[state];
  return (
    <div class="kn">
      <div class="g3 kn-host" ref={host} role="img" aria-label={map ? "Map of " + map.g.notes.length + " notes in " + map.cats.length + (map.cats.length === 1 ? " category" : " categories") + " (" + map.cats.join(", ") + "), and " + map.g.links.length + " links between them" : "Map of your notes"} />
      {words && <p class="kn-state">{words}{state === "error" && <> <button class="linkish" onClick={() => again.current()}>Try again</button></>}</p>}
      {map && <LearnedChip map={map} />}
      {map && open >= 0 && <Panel map={map} i={open} go={(i) => setOpen(i)} close={() => setOpen(-1)} reload={() => again.current()} machine={machine} />}
    </div>
  );
}
