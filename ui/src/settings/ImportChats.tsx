import { useEffect, useMemo, useRef, useState } from "preact/hooks";
import { useStore } from "../store";
import { host } from "../host";
import { ago, post } from "../util";
import { Group } from "../ui/Group";
import { SettingsRow } from "../ui/SettingsRow";
import { closeSetup } from "../windows";
import { machineOf } from "../remote/route";

type Source = { id: string; name: string; there: boolean };
type Row = { id: string; name: string; origin: string; ai: string; updated: number; folder: string; imported: string | null };
type Folder = { path: string; name: string; there: boolean; project: string | null };
type Listed = { source: string; threads: Row[]; folders: Folder[]; file?: string; file_name?: string };
type Job = { running: boolean; source: string; total: number; done: number; now: string; chats: { id: string; chat: string }[]; failed: { name: string; error: string }[]; stopped: boolean };

const ABOUT: Record<string, string> = {
  claude: "Chats from the Claude desktop app and Claude Code in the terminal.",
  codex: "Chats from the ChatGPT desktop app and Codex in the terminal.",
  t3: "Threads from T3 Code.",
  opencode: "Sessions from the OpenCode app and terminal.",
  gemini: "Sessions from Gemini CLI.",
};
const FIRST = 8;
const plural = (n: number, one: string) => `${n.toLocaleString("en-US")} ${n === 1 ? one : one + "s"}`;
const importUrl = "/api/chat-import";

function Tick({ on, some, disabled, label, onChange }: { on: boolean; some?: boolean; disabled?: boolean; label: string; onChange(on: boolean): void }) {
  const box = useRef<HTMLInputElement>(null);
  useEffect(() => { if (box.current) box.current.indeterminate = !!some && !on; }, [some, on]);
  return <input ref={box} type="checkbox" class="im-tick" checked={on} disabled={disabled} aria-label={label} onChange={(e) => onChange((e.target as HTMLInputElement).checked)} />;
}

function Place({ folder, value, onPick }: { folder: Folder; value: string; onPick(v: string): void }) {
  const projects = useStore((s) => s.projects);
  const own = folder.project ? `Merge into ${folder.name}` : `New project: ${folder.name}`;
  return (
    <select class="r-sel im-place" aria-label={`Where chats from ${folder.name || "no folder"} go`} value={value} onChange={(e) => onPick((e.target as HTMLSelectElement).value)}>
      {folder.path && folder.there && <option value="own">{own}</option>}
      <option value="none">No project</option>
      {projects.filter((p) => p.path !== folder.project && !machineOf(p.path)).map((p) => <option key={p.path} value={p.path}>Merge into {p.name || p.path}</option>)}
    </select>
  );
}

function Picker({ listed, busy, onImport }: { listed: Listed; busy: boolean; onImport(ids: string[], places: Record<string, string>): void }) {
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const [places, setPlaces] = useState<Record<string, string>>({});
  const [open, setOpen] = useState<Set<string>>(new Set());
  const [query, setQuery] = useState("");
  const projects = useStore((s) => s.projects).filter((p) => !machineOf(p.path));
  useEffect(() => { setPicked(new Set()); setPlaces({}); setOpen(new Set()); setQuery(""); }, [listed.source, listed.file]);
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const groups = useMemo(() => {
    const by = new Map<string, Row[]>();
    for (const t of listed.threads) {
      const f = listed.folders.find((x) => x.path === t.folder);
      const text = `${t.name} ${t.origin} ${f?.name || ""} ${t.folder}`.toLowerCase();
      if (!words.every((w) => text.includes(w))) continue;
      const rows = by.get(t.folder);
      if (rows) rows.push(t); else by.set(t.folder, [t]);
    }
    return listed.folders.filter((f) => by.has(f.path)).map((folder) => ({ folder, rows: by.get(folder.path)! }));
  }, [listed, query]);
  const fresh = groups.flatMap((g) => g.rows).filter((t) => !t.imported);
  const chosen = listed.threads.filter((t) => picked.has(t.id) && !t.imported);
  const set = (rows: Row[], on: boolean) => {
    const next = new Set(picked);
    for (const t of rows) if (!t.imported) { if (on) next.add(t.id); else next.delete(t.id); }
    setPicked(next);
  };
  const usual = (f: Folder) => (f.path && f.there ? "own" : "none");
  const placeOf = (f: Folder) => places[f.path] || usual(f);
  const every = listed.folders.every((f) => placeOf(f) === usual(f)) ? "own" : listed.folders.every((f) => placeOf(f) === placeOf(listed.folders[0])) ? placeOf(listed.folders[0]) : "mixed";
  const setEvery = (v: string) => setPlaces(v === "own" ? {} : Object.fromEntries(listed.folders.map((f) => [f.path, v])));
  const go = () => {
    const used = new Set(chosen.map((t) => t.folder));
    onImport(chosen.map((t) => t.id), Object.fromEntries(listed.folders.filter((f) => used.has(f.path)).map((f) => [f.path, placeOf(f)])));
  };
  const all = fresh.length > 0 && fresh.every((t) => picked.has(t.id)), some = fresh.some((t) => picked.has(t.id));
  return (
    <div class="im-pick">
      <div class="im-bar">
        <label class="im-all"><Tick on={all} some={some} disabled={busy || !fresh.length} label="Choose all chats" onChange={(on) => set(fresh, on)} />{words.length ? "Choose all found" : "Choose all"}</label>
        <input class="field" type="search" placeholder="Search chats and folders" aria-label="Search chats and folders" autocomplete="off" spellcheck={false} value={query} onInput={(e) => setQuery((e.target as HTMLInputElement).value)} />
        <button class="pill main" disabled={busy || !chosen.length} onClick={go}>{chosen.length ? `Import ${plural(chosen.length, "chat")}` : "Import"}</button>
      </div>
      {listed.threads.some((t) => !t.imported) && <label class="im-every">
        <span>Put them in</span>
        <select class="r-sel" value={every} disabled={busy} onChange={(e) => setEvery((e.target as HTMLSelectElement).value)}>
          <option value="own">A project for each folder</option>
          <option value="none">No project</option>
          {every === "mixed" && <option value="mixed" disabled>Chosen below</option>}
          {projects.map((p) => <option key={p.path} value={p.path}>Merge all into {p.name || p.path}</option>)}
        </select>
      </label>}
      <div class="im-list">
        {groups.map(({ folder, rows }) => {
          const news = rows.filter((t) => !t.imported), wide = open.has(folder.path) || words.length > 0;
          const shown = wide ? rows : rows.slice(0, FIRST);
          return (
            <section class="im-folder" key={folder.path || "-"}>
              <div class="im-head">
                <Tick on={news.length > 0 && news.every((t) => picked.has(t.id))} some={news.some((t) => picked.has(t.id))} disabled={busy || !news.length} label={`Choose all chats from ${folder.name || "no folder"}`} onChange={(on) => set(news, on)} />
                <div class="im-where">
                  <b>{folder.name || "No folder"}</b>
                  <small title={folder.path}>{folder.path ? (folder.there ? folder.path : `${folder.path} (folder is gone)`) : plural(rows.length, "chat")}</small>
                </div>
                {news.length > 0 && <Place folder={folder} value={placeOf(folder)} onPick={(v) => setPlaces({ ...places, [folder.path]: v })} />}
              </div>
              {shown.map((t) => (
                <label class={"im-row" + (t.imported ? " had" : "")} key={t.id}>
                  <Tick on={!t.imported && picked.has(t.id)} disabled={busy || !!t.imported} label={`Choose ${t.name}`} onChange={(on) => set([t], on)} />
                  <span class="im-name">{t.name}</span>
                  <small>{t.origin}{t.updated > 0 ? ` · ${ago(t.updated)}` : ""}</small>
                  {t.imported && <button class="pill sm" type="button" onClick={(e) => { e.preventDefault(); closeSetup(); host.openChatById(t.imported!); }}>Open</button>}
                </label>
              ))}
              {rows.length > shown.length && <button class="pill sm im-more" onClick={() => setOpen(new Set(open).add(folder.path))}>Show {plural(rows.length - shown.length, "more chat")}</button>}
            </section>
          );
        })}
        {!groups.length && <p class="sub">{words.length ? "No chats match that search." : "There are no chats to import here."}</p>}
      </div>
    </div>
  );
}

function Progress({ job, onStop }: { job: Job; onStop(): void }) {
  const added = job.chats.length;
  return (
    <div class="im-job" role="status">
      {job.running
        ? <><span class="im-track"><i style={{ width: `${job.total ? Math.round((100 * job.done) / job.total) : 0}%` }}></i></span>
          <p>{job.done} of {job.total} imported{job.now ? `. Now: ${job.now}` : ""}</p><button class="pill sm" onClick={onStop}>Stop</button></>
        : <p>{added ? `${plural(added, "chat")} imported. ${added === 1 ? "It is" : "They are"} in the sidebar.` : "Nothing was imported."}{job.stopped ? " You stopped the rest." : ""}</p>}
      {job.failed.length > 0 && <ul>{job.failed.map((f, i) => <li key={i}><b>{f.name}</b>: {f.error}</li>)}</ul>}
    </div>
  );
}

export function ImportChats() {
  const [sources, setSources] = useState<Source[]>([]), [job, setJob] = useState<Job | null>(null);
  const [listed, setListed] = useState<Listed | null>(null), [looking, setLooking] = useState(""), [error, setError] = useState<{ at: string; text: string } | null>(null);
  const alive = useRef(true), asked = useRef(0);
  const running = !!job?.running, web = useStore((s) => !!s.status.web_mode);
  const take = (r: any) => { if (alive.current && r?.job && (r.job.running || r.job.total)) setJob(r.job); };
  useEffect(() => {
    alive.current = true;
    post(importUrl, { action: "status" }).then((r) => { if (!alive.current) return; setSources(r?.sources || []); take(r); });
    return () => { alive.current = false; };
  }, []);
  const look = async (source: string, body: any) => {
    const mine = ++asked.current;
    setLooking(source); setError(null); setListed(null);
    const r = await post(importUrl, body);
    if (!alive.current || mine !== asked.current) return;
    setLooking("");
    if (r?.ok && r.threads) setListed(r); else if (!r?.cancelled) setError({ at: source, text: r?.error || "Fridae couldn't read those chats." });
  };
  const again = (l: Listed) => look(l.source, { action: "scan", source: l.source, file: l.file });
  useEffect(() => {
    if (!running) return;
    const t = setInterval(async () => {
      const r = await post(importUrl, { action: "status" });
      if (!alive.current || !r?.job) return;
      setJob(r.job);
      if (!r.job.running) { await host.loadProjects(); await host.reloadSaved(); if (alive.current && listed) again(listed); }
    }, 500);
    return () => clearInterval(t);
  }, [running, listed]);
  const start = async (ids: string[], places: Record<string, string>) => {
    if (!listed) return;
    const r = await post(importUrl, { action: "import", source: listed.source, file: listed.file, ids, places });
    if (r?.ok) take(r); else setError({ at: listed.source, text: r?.error || "The import didn't start." });
  };
  const under = (id: string) => (
    <>
      {error?.at === id && <p class="im-error" role="alert">{error.text}</p>}
      {job && job.source === id && <Progress job={job} onStop={() => post(importUrl, { action: "stop" })} />}
      {listed?.source === id && <Picker listed={listed} busy={running} onImport={start} />}
    </>
  );
  const button = (id: string, word: string, act: () => void) => (
    <button class="pill" aria-expanded={listed?.source === id} disabled={!!looking || running} onClick={() => (listed?.source === id ? setListed(null) : act())}>
      {looking === id ? "Looking…" : listed?.source === id ? "Close" : word}
    </button>
  );
  return (
    <>
    <Group id="set-import-chats" title="On this computer">
      {sources.map((s) => (
        <SettingsRow key={s.id} id={"set-import-" + s.id} title={s.name} desc={s.there ? ABOUT[s.id] : "Not found on this computer."}
          ctl={s.there ? button(s.id, "Choose chats", () => look(s.id, { action: "scan", source: s.id })) : undefined} after={under(s.id)} />
      ))}
    </Group>
    {!web && <Group title="From a file">
      <SettingsRow id="set-import-export" title="ChatGPT or Claude export file" descId="import-export-desc"
        desc={listed?.source === "export" && listed.file_name ? listed.file_name : "For chats on chatgpt.com and claude.ai. Export your data in their settings, then choose the .zip they send you."}
        ctl={button("export", "Choose file", () => look("export", { action: "pick" }))} after={under("export")} />
    </Group>}
    </>
  );
}
