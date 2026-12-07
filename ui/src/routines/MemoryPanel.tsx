/* Unified Memory browser (`GET/POST /api/memory`): BM25 search, kind filters, add/edit/delete, server-backed memory status. */
import { useCallback, useEffect, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { at } from "../remote/route";
import { useStore } from "../store";
import { SlideTabs } from "../ui/SlideTabs";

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

const EMPTY_FORM: MemoryFormState = { open: false, editId: null, kind: "note", title: "", content: "", proj: "" };

const KIND_LABELS: Record<string, string> = {
  all: "All",
  about: "About you",
  rule: "House rules",
  note: "Notes",
  reflection: "Reflections",
};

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
  const [entries, setEntries] = useState<MemoryItem[]>([]);
  const [byKind, setByKind] = useState<Record<string, number>>({});
  const [sync, setSync] = useState<SyncInfo | null>(null);
  const [loading, setLoading] = useState(false);
  const [err, setErr] = useState("");
  const [form, setForm] = useState<MemoryFormState>(EMPTY_FORM);
  const [busy, setBusy] = useState(false);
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
      setEntries(Array.isArray(r.hits) ? r.hits : Array.isArray(r.entries) ? r.entries : []);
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

  const filtered = query.trim() && kind !== "all" ? entries.filter((e) => e.kind === kind) : entries;
  const remoteName = machine ? (serverName || machine) : (sync?.server || "");
  const onServer = !!remoteName || isServerHost;
  const syncLabel = remoteName ? `Server · ${remoteName}` : isServerHost ? "Server memory" : "Local fallback · offline";
  const syncTitle = onServer
    ? "Memory lives on the server and desktop clients read it over the network"
    : "No paired server is online right now; showing local fallback";

  return (
    <div class={"mem-panel" + (compact ? " is-compact" : "")} id="mem-panel">
      <div class="mem-top">
        <div class="mem-search-wrap">
          <input type="search" class="field mem-search" aria-label="Search unified memory"
            placeholder="Search notes, facts, rules, or guides…" value={query}
            onInput={(e) => setQuery((e.target as HTMLInputElement).value)} />
          <button type="button" class="pill main"
            onClick={() => { setErr(""); setForm(form.open ? EMPTY_FORM : { ...EMPTY_FORM, open: true }); }}>
            {form.open ? "Cancel" : "+ Remember"}
          </button>
        </div>

        <div class="mem-bar">
          <SlideTabs
            cls="compact mem-kinds"
            label="Memory categories"
            value={kind}
            onChange={setKind}
            items={(["all", "about", "rule", "note", "reflection"] as const).map((k) => {
              const count = k === "all" ? 0 : (byKind[k] ?? 0);
              return { id: k, label: KIND_LABELS[k], count: count > 0 ? count : undefined };
            })}
          />
          <span class="mem-sync-quiet" title={syncTitle}>
            <span class={"rt-dot " + (onServer ? "ok" : "warn")} aria-hidden="true"></span>
            {syncLabel}
          </span>
        </div>
      </div>

      {err && <div class="rt-err-banner" role="alert">{err}</div>}

      {form.open && (
        <form class="sg mem-form" onSubmit={handleSave}>
          <div class="mem-form-row">
            <select class="r-sel" aria-label="Memory kind" value={form.kind} disabled={!!form.editId}
              onChange={(e) => setForm((f) => ({ ...f, kind: (e.target as HTMLSelectElement).value as MemoryKind }))}>
              {FORM_KINDS.map(([v, label]) => <option key={v} value={v}>{label}</option>)}
            </select>
            <input type="text" class="field" aria-label="Memory title" placeholder="Short title" value={form.title}
              onInput={(e) => setForm((f) => ({ ...f, title: (e.target as HTMLInputElement).value }))} />
          </div>
          {form.kind === "rule" && (
            <input type="text" class="field" aria-label="Project path (optional)" placeholder="Project path (leave blank for global rule)"
              value={form.proj} onInput={(e) => setForm((f) => ({ ...f, proj: (e.target as HTMLInputElement).value }))} />
          )}
          <textarea class="field rt-textarea" aria-label="Memory content"
            placeholder="What should Fridae remember across every session and machine?" value={form.content}
            onInput={(e) => setForm((f) => ({ ...f, content: (e.target as HTMLTextAreaElement).value }))} />
          <div class="mem-form-actions">
            <span class="grow"></span>
            <button type="submit" class="pill sm main" disabled={busy}>
              {busy ? "Saving…" : form.editId ? "Save changes" : "Save memory"}
            </button>
          </div>
        </form>
      )}

      {loading && filtered.length === 0 ? (
        <p class="mem-empty">Loading unified memory…</p>
      ) : filtered.length === 0 ? (
        <p class="mem-empty">
          {query.trim() ? "No matching memories found." : "Nothing saved yet. Tell Fridae what you prefer or add a note above."}
        </p>
      ) : (
        <ul class="mem-list">
          {filtered.map((item) => (
            <li class="mem-item" key={item.id}>
              <div class="mem-item-head">
                <span class={"mem-badge is-" + item.kind}>{KIND_LABELS[item.kind] || item.kind}</span>
                <strong class="mem-title">{item.title || item.id}</strong>
                {item.readonly && <span class="rt-chip-meta">Guide</span>}
                {item.project && <span class="rt-chip-meta">{item.project.split(/[\\/]/).pop() || item.project}</span>}
                <span class="grow"></span>
                {!item.readonly && (
                  <div class="mem-actions">
                    <button type="button" class="rt-link-btn" onClick={() => {
                      setErr("");
                      setForm({
                        open: true, editId: item.id, kind: item.kind || "note",
                        title: item.title || "", content: item.content ?? item.snippet ?? "", proj: item.project || "",
                      });
                    }}>Edit</button>
                    <button type="button" class="rt-link-btn danger" disabled={busy}
                      onClick={() => void mutateMemory({ action: "delete", id: item.id }, "Could not remove memory entry.")}>Delete</button>
                  </div>
                )}
              </div>
              <p class="mem-body">{item.content ?? item.snippet ?? ""}</p>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
