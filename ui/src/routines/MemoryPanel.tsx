/* Unified Memory browser (`GET/POST /api/memory`): BM25 search, kind filters, add/edit/delete, server-backed memory status. */
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { at } from "../remote/route";
import { useStore } from "../store";
import { SearchBar } from "../sidebar/SearchBar";
import { SlideTabs } from "../ui/SlideTabs";
import { foldHeight, morphHeight } from "../ui/MorphPane";

export type MemoryKind = "about" | "rule" | "note" | "reflection";

export type MemoryItem = {
  id: string;
  kind: MemoryKind;
  title: string;
  content?: string;
  snippet?: string;
  project?: string | null;
  tags?: string[];
  hlc_ms?: number;
  readonly?: boolean;
  score?: number;
};

type SyncInfo = {
  enabled?: boolean;
  peers_synced?: number;
  peers?: number;
  last_sync_ms?: number | null;
  last_merged?: number;
  error?: string | null;
  server?: string | null;
  source?: string | null;
};

type MemoryFormState = {
  open: boolean;
  editId: string | null;
  kind: MemoryKind;
  title: string;
  content: string;
  proj: string;
};

/* how many entries the page shows before the rest fold into their own scrolling box */
const SHOWN = 2;

const EMPTY_FORM: MemoryFormState = { open: false, editId: null, kind: "note", title: "", content: "", proj: "" };

const KIND_LABELS: Record<string, string> = {
  all: "All",
  about: "About you",
  rule: "House rules",
  note: "Notes",
  reflection: "Reflections",
};

/* a note's text as the card shows it: without the file's front matter and a first heading that repeats the title */
function bodyText(item: MemoryItem): string {
  let t = String(item.content ?? item.snippet ?? "").replace(/\r\n?/g, "\n");
  const fm = /^---\n[\s\S]*?\n---\n?/.exec(t);
  if (fm) t = t.slice(fm[0].length);
  t = t.replace(/^\s*#\s+[^\n]*\n?/, "");
  return t.trim();
}

/* one memory card; --i staggers its entrance (capped so a long list does not wait on its last rows). Cards are
   keyed by memory id, so a card that is in both the old and the new list stays put and only new ones rise in. */
function Entry({ item, i, busy, onEdit, onDelete }: { item: MemoryItem; i: number; busy: boolean; onEdit(item: MemoryItem): void; onDelete(item: MemoryItem): void }) {
  return (
    <li class="mem-item" style={{ "--i": Math.min(i, 6) }}>
      <div class="mem-item-head">
        <span class={"mem-badge is-" + item.kind}>{KIND_LABELS[item.kind] || item.kind}</span>
        <strong class="mem-title">{item.title || item.id}</strong>
        {item.readonly && <span class="rt-chip-meta">Guide</span>}
        {item.project && <span class="rt-chip-meta">{item.project.split(/[\\/]/).pop() || item.project}</span>}
        <span class="grow"></span>
        {!item.readonly && (
          <div class="mem-actions">
            <button type="button" class="rt-link-btn" onClick={() => onEdit(item)}>Edit</button>
            <button type="button" class="rt-link-btn danger" disabled={busy} onClick={() => onDelete(item)}>Delete</button>
          </div>
        )}
      </div>
      <p class="mem-body">{bodyText(item)}</p>
    </li>
  );
}

const FORM_KINDS: [MemoryKind, string][] = [
  ["note", "Note"],
  ["rule", "House rule"],
  ["about", "About you"],
  ["reflection", "Reflection"],
];

export function MemoryPanel({ machine = "", serverName = "", compact = false }: { machine?: string; serverName?: string; compact?: boolean }) {
  const isServerHost = useStore((s) => !!s.status?.web_mode || !!s.status?.always_on_capable);
  const [kind, setKind] = useState("all");
  const [query, setQuery] = useState("");
  /* What the list shows and which request it answers ("k:<kind>" or "q:<search>"). It changes only when an
     answer lands: until then the old list stays put (dimmed), so a tab click never replays the old cards'
     entrance or flashes an empty state before the new ones arrive. */
  const [shown, setShown] = useState<{ key: string; entries: MemoryItem[] }>({ key: "", entries: [] });
  const shownKey = useRef(""), pane = useRef<HTMLDivElement>(null), fromH = useRef(0);
  const [byKind, setByKind] = useState<Record<string, number>>({});
  const [sync, setSync] = useState<SyncInfo | null>(null);
  const [loading, setLoading] = useState(false);
  const [err, setErr] = useState("");
  const [form, setForm] = useState<MemoryFormState>(EMPTY_FORM);
  const [busy, setBusy] = useState(false);
  /* Past the first SHOWN cards the rest open inside the same list: it grows in place up to a few cards' height
     and then scrolls as one. `folding` keeps the extra cards on it while it glides shut, then they go. */
  const [more, setMore] = useState(false);
  const [folding, setFolding] = useState(false);
  const list = useRef<HTMLUListElement>(null), listFrom = useRef(0);
  const reqSeq = useRef(0);

  const load = useCallback(async (qText = query, k = kind) => {
    const seq = ++reqSeq.current;
    setLoading(true);
    setErr("");
    try {
      const qs = new URLSearchParams();
      if (qText.trim()) {
        qs.set("q", qText.trim());
        qs.set("include_guides", "1");
        qs.set("limit", "25");
      } else {
        if (k !== "all") qs.set("kind", k);
        qs.set("limit", "60");
      }
      const r: any = await api(at(machine, "/api/memory?" + qs.toString()));
      if (seq !== reqSeq.current) return;
      if (!r || r.ok === false) { setErr((r && r.error) || "Could not load memory."); return; }
      const key = qText.trim() ? "q:" + qText.trim() : "k:" + k;
      // a new list starts folded; the height glide starts from what is on screen right now
      if (shownKey.current !== key) { setMore(false); setFolding(false); }
      shownKey.current = key;
      if (pane.current) fromH.current = pane.current.offsetHeight;
      setShown({ key, entries: Array.isArray(r.hits) ? r.hits : Array.isArray(r.entries) ? r.entries : [] });
      if (r.by_kind && typeof r.by_kind === "object") setByKind(r.by_kind);
      if (r.sync && typeof r.sync === "object") setSync(r.sync);
    } catch {
      if (seq === reqSeq.current) setErr("Could not reach unified memory.");
    } finally {
      if (seq === reqSeq.current) setLoading(false);
    }
  }, [machine, query, kind]);

  useEffect(() => {
    const t = setTimeout(() => { void load(query, kind); }, query ? 180 : 0);
    return () => clearTimeout(t);
  }, [query, kind, machine]);

  const mutateMemory = async (payload: Record<string, unknown>, fallbackErr: string, onOk?: () => void) => {
    setBusy(true);
    setErr("");
    try {
      const r: any = await api(at(machine, "/api/memory"), payload);
      if (!r || r.ok === false) { setErr((r && r.error) || fallbackErr); return; }
      onOk?.();
      await load(query, kind);
    } catch {
      setErr(fallbackErr);
    } finally {
      setBusy(false);
    }
  };

  const handleSave = async (e: Event) => {
    e.preventDefault();
    const content = form.content.trim();
    if (!content) return setErr("Write something to remember.");
    await mutateMemory(
      {
        action: "upsert",
        id: form.editId || undefined,
        kind: form.kind,
        title: form.title.trim() || (form.kind === "about" ? "About you" : "Note"),
        content,
        project: form.proj.trim() || undefined,
      },
      "Could not save memory entry.",
      () => setForm(EMPTY_FORM)
    );
  };

  const filtered = query.trim() && kind !== "all" ? shown.entries.filter((e) => e.kind === kind) : shown.entries;
  const viewKey = shown.key + (query.trim() ? "|" + kind : "");
  const waiting = !!shown.key && shown.key !== (query.trim() ? "q:" + query.trim() : "k:" + kind);
  useLayoutEffect(() => {
    const b = pane.current, from = fromH.current;
    fromH.current = 0;
    if (b && from) morphHeight(b, from);
  }, [shown, viewKey]);
  const pickKind = (k: string) => { if (pane.current) fromH.current = pane.current.offsetHeight; setKind(k); };
  /* the open list scrolls with no scrollbar of its own, so an edge it carries on past fades out softly instead
     of slicing a card in half (data-up / data-down; Preact leaves those attributes alone) */
  const edges = useCallback(() => {
    const l = list.current;
    if (!l) return;
    const open = l.classList.contains("open");
    const flag = (name: "up" | "down", on: boolean) => { if (on) l.dataset[name] = ""; else delete l.dataset[name]; };
    flag("up", open && l.scrollTop > 1);
    flag("down", open && l.scrollTop + l.clientHeight < l.scrollHeight - 1);
  }, []);
  // a window resized, zoomed or narrowed changes what the list carries on past
  const sized = useRef<ResizeObserver | null>(null);
  const listRef = useCallback((el: HTMLUListElement | null) => {
    list.current = el;
    sized.current?.disconnect();
    sized.current = el && typeof ResizeObserver === "function" ? new ResizeObserver(edges) : null;
    if (el) sized.current?.observe(el);
  }, [edges]);
  useLayoutEffect(() => {
    const l = list.current, from = listFrom.current;
    listFrom.current = 0;
    if (!l) return;
    if (from) morphHeight(l, from);
    else if (!more && !folding) { l.style.height = ""; l.classList.remove("is-morphing"); }
    edges();
  }, [more, folding, shown]);
  const openMore = () => {
    const l = list.current;
    if (l) {
      listFrom.current = l.offsetHeight;
      // opened, it never stands shorter than its first cards did (two long notes can be taller than the cap)
      if (!more && !folding) l.style.setProperty("--mem-folded", l.offsetHeight + "px");
    }
    setFolding(false); setMore(true);
  };
  const foldMore = () => {
    const l = list.current, last = l?.children[SHOWN - 1] as HTMLElement | undefined;
    setMore(false);
    if (!l || !last) return;
    // back to the first cards: the list goes to its top at once (a smooth scroll from deep down outlasts the glide and
    // ends in a jump), then its height glides down to where they end
    setFolding(true);
    l.scrollTop = 0;
    foldHeight(l, last.offsetTop + last.offsetHeight, () => setFolding(false));
  };
  const listed = more || folding;
  const edit = (item: MemoryItem) => {
    setErr("");
    setForm({ open: true, editId: item.id, kind: item.kind || "note", title: item.title || "", content: item.content ?? item.snippet ?? "", proj: item.project || "" });
  };
  const remove = (item: MemoryItem) => void mutateMemory({ action: "delete", id: item.id }, "Could not remove memory entry.");
  const remoteName = machine ? (serverName || machine) : (sync?.server || "");
  const onServer = !!remoteName || isServerHost;
  const categories = Object.entries(KIND_LABELS).map(([id, label]) => ({
    id, label, count: id !== "all" && byKind[id] > 0 ? byKind[id] : undefined,
  }));
  const syncLabel = remoteName ? `On ${remoteName}` : isServerHost ? "On this server" : "On this computer";
  const syncTitle = onServer
    ? "Memory lives on the server; every computer paired with it reads the same memory"
    : "Memory is kept on this computer. Pair an always-on server to share it between computers";

  return (
    <div class={"mem-panel" + (compact ? " is-compact" : "")} id="mem-panel">
      <div class="mem-top">
        <div class="mem-search-wrap">
          <div class="sb-morph mem-search">
            <SearchBar label="Search memory" placeholder="Search memory" value={query} onValue={setQuery} />
          </div>
          <button type="button" class={form.open ? "pill" : "pill main"} aria-controls="mem-editor" aria-expanded={form.open}
            onClick={() => { setErr(""); setForm(form.open ? EMPTY_FORM : { ...EMPTY_FORM, open: true }); }}>
            {form.open ? "Cancel" : "+ Remember"}
          </button>
        </div>

        <div class="mem-bar">
          <SlideTabs cls="compact mem-kinds" label="Memory categories" value={kind} onChange={pickKind} items={categories} />
          <select class="r-sel mem-kind-select" aria-label="Memory categories" value={kind} onChange={e => pickKind(e.currentTarget.value)}>
            {categories.map(({ id, label, count }) => <option key={id} value={id}>{count ? label + " (" + count + ")" : label}</option>)}
          </select>
          <span class="mem-sync-quiet" title={syncTitle}>
            <span class={"rt-dot " + (onServer ? "ok" : "idle")} aria-hidden="true"></span>
            {syncLabel}
          </span>
        </div>
      </div>

      {err && <div class="rt-err-banner" role="alert">{err}</div>}

      <div class={"wg-grow mem-grow" + (form.open ? " open" : "")} {...({ inert: !form.open } as any)}>
        <div class="wg-grow-in">
        <form class="mem-form" id="mem-editor" onSubmit={handleSave}>
          <div class="mem-form-row">
            <select class="r-sel" aria-label="Memory kind" value={form.kind} disabled={!!form.editId}
              onChange={(e) => setForm((f) => ({ ...f, kind: (e.target as HTMLSelectElement).value as MemoryKind }))}>
              {FORM_KINDS.map(([v, label]) => <option key={v} value={v}>{label}</option>)}
            </select>
            <input type="text" class="field" aria-label="Memory title" placeholder="Short title" value={form.title}
              onInput={(e) => setForm((f) => ({ ...f, title: (e.target as HTMLInputElement).value }))} />
          </div>
          {form.kind === "rule" && (
            <input type="text" class="field" aria-label="Project path (optional)" placeholder="Project path (optional)" title="Leave blank to apply to all projects"
              value={form.proj} onInput={(e) => setForm((f) => ({ ...f, proj: (e.target as HTMLInputElement).value }))} />
          )}
          <textarea class="field rt-textarea" aria-label="Memory content"
            placeholder="What should fridae remember?" value={form.content}
            onInput={(e) => setForm((f) => ({ ...f, content: (e.target as HTMLTextAreaElement).value }))} />
          <div class="mem-form-actions">
            <span class="grow"></span>
            <button type="submit" class="pill main" disabled={busy || !form.content.trim()}>
              {busy ? "Saving…" : form.editId ? "Save changes" : "Save memory"}
            </button>
          </div>
        </form>
        </div>
      </div>

      <div class={"mem-pane" + (waiting ? " is-wait" : "")} ref={pane} aria-busy={waiting ? "true" : undefined}>
        {!shown.key && loading ? (
          <p class="mem-empty">Loading unified memory…</p>
        ) : filtered.length === 0 ? (
          <p class="mem-empty">
            {query.trim() ? "No matching memories found." : "Nothing saved yet. Tell fridae what you prefer or add a note above."}
          </p>
        ) : (
          <>
            <ul class={"mem-list" + (listed ? " open" : "")} ref={listRef} onScroll={edges} onTransitionEnd={edges}>
              {(listed ? filtered : filtered.slice(0, SHOWN)).map((item, i) => <Entry key={item.id} item={item} i={i < SHOWN ? i : i - SHOWN} busy={busy} onEdit={edit} onDelete={remove} />)}
            </ul>
            {filtered.length > SHOWN && (
              <button type="button" class="linkish mem-more-btn" aria-expanded={more ? "true" : "false"} onClick={more ? foldMore : openMore}>
                {more ? "Show fewer" : `Show ${filtered.length - SHOWN} more`}
              </button>
            )}
          </>
        )}
      </div>
    </div>
  );
}
