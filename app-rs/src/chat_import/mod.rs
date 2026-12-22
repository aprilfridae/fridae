use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};

use crate::{agents, chat_db::ChatDb, paths, projects};

mod claude_code;
mod codex;
mod gemini_cli;
mod opencode;
mod t3;
#[cfg(test)]
mod tests;
mod web_export;

pub use claude_code::copy as copy_claude;
pub use codex::copy as copy_codex;

const LEDGER: &str = "imported-chats.json";
const NAME_MOST: usize = 60;
const PEEK_MOST: usize = 4_000_000;
const WORKERS: usize = 6;
const OWN: &str = "own";
const NONE: &str = "none";
const SOURCES: [(&str, &str); 5] = [("claude", "Claude"), ("codex", "ChatGPT and Codex"), ("t3", "T3 Code"), ("opencode", "OpenCode"), ("gemini", "Gemini CLI")];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub ai: String,
    pub id: String,
    pub file: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub id: String,
    pub name: String,
    pub origin: String,
    pub ai: String,
    pub project: Option<String>,
    pub updated: f64,
    pub session: Option<Session>,
}

pub struct Thread {
    pub found: Found,
    pub events: Vec<Value>,
}

#[derive(Clone, Debug)]
pub struct Roots {
    pub claude: PathBuf,
    pub codex: PathBuf,
    pub t3: PathBuf,
    pub opencode: PathBuf,
    pub gemini: PathBuf,
}

impl Roots {
    fn here() -> Roots {
        let home = paths::home_dir();
        let or = |key: &str, usual: PathBuf| std::env::var_os(key).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or(usual);
        Roots {
            claude: or("CLAUDE_CONFIG_DIR", home.join(".claude")),
            codex: or("CODEX_HOME", home.join(".codex")),
            t3: or("T3CODE_HOME", home.join(".t3")),
            opencode: or("XDG_DATA_HOME", home.join(".local").join("share")).join("opencode"),
            gemini: home.join(".gemini"),
        }
    }

    fn there(&self, source: &str) -> bool {
        match source {
            "claude" => self.claude.join("projects").is_dir(),
            "codex" => self.codex.join("sessions").is_dir(),
            "t3" => !t3::databases(&self.t3).is_empty(),
            "opencode" => !opencode::databases(&self.opencode).is_empty(),
            "gemini" => gemini_cli::any(&self.gemini),
            _ => false,
        }
    }

    fn list(&self, source: &str) -> Result<Vec<Found>, String> {
        match source {
            "claude" => Ok(claude_code::list(&self.claude)),
            "codex" => Ok(codex::list(&self.codex)),
            "t3" => t3::list(&self.t3, self),
            "opencode" => opencode::list(&self.opencode),
            "gemini" => Ok(gemini_cli::list(&self.gemini)),
            _ => Err("fridae can't import from there.".into()),
        }
    }

    fn load(&self, source: &str, found: &Found) -> Result<Vec<Value>, String> {
        match source {
            "claude" => claude_code::load(found),
            "codex" => codex::load(&self.codex, found),
            "t3" => t3::load(&self.t3, &found.id),
            "opencode" => opencode::load(&self.opencode, &found.id),
            "gemini" => gemini_cli::load(&self.gemini, &found.id),
            _ => Err("fridae can't import from there.".into()),
        }
    }
}

#[derive(Default)]
pub struct Log {
    events: Vec<Value>,
}

impl Log {
    pub fn user(&mut self, text: &str, images: Vec<String>) {
        let text = text.trim();
        if text.is_empty() && images.is_empty() {
            return;
        }
        self.end_turn();
        let mut e = json!({"kind": "user", "text": text});
        if !images.is_empty() {
            e["images"] = json!(images);
        }
        self.events.push(e);
    }

    pub fn undo(&mut self, turns: u64) {
        for _ in 0..turns {
            let Some(at) = self.events.iter().rposition(|e| e["kind"] == "user") else { return };
            self.events.truncate(at);
        }
    }

    pub fn text(&mut self, text: &str) {
        if !text.trim().is_empty() {
            self.events.push(json!({"kind": "text", "text": text.trim()}));
        }
    }

    pub fn tool(&mut self, name: &str, input: &Value, call: &str) {
        if let Some(mut e) = agents::step_event(name, input, false, Some(call)) {
            e["kind"] = json!("tool");
            self.events.push(e);
        }
    }

    pub fn tool_out(&mut self, call: &str, content: &Value, error: bool) {
        if let Some(mut e) = agents::step_out_event(call, content, error) {
            e["kind"] = json!("tool_out");
            self.events.push(e);
        }
    }

    pub fn error(&mut self, text: &str) {
        if !text.trim().is_empty() {
            self.events.push(json!({"kind": "error", "text": text.trim()}));
        }
    }

    fn end_turn(&mut self) {
        if self.events.last().is_some_and(|e| e["kind"] != "done") {
            self.events.push(json!({"kind": "done"}));
        }
    }

    pub fn finish(mut self) -> Vec<Value> {
        self.end_turn();
        self.events
    }
}

pub fn title_from(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let words = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut cut: String = words.chars().take(NAME_MOST).collect();
    if cut.chars().count() < words.chars().count() {
        cut = format!("{}…", cut.chars().take(NAME_MOST - 1).collect::<String>().trim_end());
    }
    cut
}

pub fn name_or(name: Option<&str>, said: &str) -> String {
    let name = title_from(name.unwrap_or(""));
    if !name.is_empty() {
        return name;
    }
    let said = title_from(said);
    if said.is_empty() { "Imported chat".into() } else { said }
}

pub fn modified(path: &Path) -> f64 {
    path.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn time_of(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().map(|n| if n > 1e11 { n / 1000.0 } else { n }),
        Value::String(s) => crate::limits::iso_secs(s),
        _ => None,
    }
    .filter(|t| t.is_finite() && *t > 0.0)
}

pub fn from_fridae(text: &str) -> bool {
    text.contains("<fridae_now>") || text.contains("You are running inside the Fridae desktop app")
}

pub fn read_only(path: &Path) -> Result<Connection, String> {
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).map_err(|e| format!("Couldn't open {}: {e}", path.display()))?;
    conn.busy_timeout(std::time::Duration::from_secs(4)).map_err(|e| e.to_string())?;
    Ok(conn)
}

pub fn has_table(conn: &Connection, name: &str) -> bool {
    conn.query_row("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", [name], |_| Ok(())).is_ok()
}

pub fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> Option<R> + Sync) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let out: Mutex<Vec<(usize, R)>> = Mutex::new(Vec::new());
    thread::scope(|s| {
        for _ in 0..WORKERS.min(items.len()) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(i) else { break };
                    if let Some(r) = work(item) {
                        out.lock().unwrap_or_else(|e| e.into_inner()).push((i, r));
                    }
                }
            });
        }
    });
    let mut out = out.into_inner().unwrap_or_else(|e| e.into_inner());
    out.sort_by_key(|(i, _)| *i);
    out.into_iter().map(|(_, r)| r).collect()
}

struct Zstd {
    decoder: Option<ruzstd::decoding::StreamingDecoder<BufReader<File>, ruzstd::decoding::FrameDecoder>>,
}

impl Zstd {
    fn new(file: File) -> io::Result<Zstd> {
        Ok(Zstd { decoder: Some(ruzstd::decoding::StreamingDecoder::new(BufReader::new(file)).map_err(io::Error::other)?) })
    }
}

impl Read for Zstd {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while let Some(d) = self.decoder.as_mut() {
            let n = d.read(buf)?;
            if n > 0 {
                return Ok(n);
            }
            let mut rest = self.decoder.take().map(|d| d.into_inner()).ok_or_else(|| io::Error::other("the reader is gone"))?;
            if !rest.fill_buf()?.is_empty() {
                self.decoder = Some(ruzstd::decoding::StreamingDecoder::new(rest).map_err(io::Error::other)?);
            }
        }
        Ok(0)
    }
}

pub fn open_lines(path: &Path) -> io::Result<Box<dyn BufRead>> {
    let file = File::open(path)?;
    if path.extension().is_some_and(|e| e == "zst") {
        return Ok(Box::new(BufReader::with_capacity(1 << 16, Zstd::new(file)?)));
    }
    Ok(Box::new(BufReader::with_capacity(1 << 16, file)))
}

pub fn each_line(path: &Path, most: usize, mut take: impl FnMut(&[u8]) -> bool) -> io::Result<()> {
    let mut lines = open_lines(path)?;
    let (mut line, mut seen) = (Vec::new(), 0);
    loop {
        line.clear();
        let n = lines.read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(());
        }
        if !take(&line) {
            return Ok(());
        }
        seen += n;
        if seen >= most {
            return Ok(());
        }
    }
}

pub fn has(line: &[u8], needle: &str) -> bool {
    let needle = needle.as_bytes();
    line.len() >= needle.len() && line.windows(needle.len()).any(|w| w == needle)
}

fn ledger_path() -> PathBuf {
    paths::work(LEDGER)
}

fn read_ledger() -> Result<BTreeMap<String, String>, String> {
    match std::fs::read(ledger_path()) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("Couldn't read the list of imported chats: {e}")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("Couldn't read the list of imported chats: {e}")),
    }
}

fn write_ledger(l: &BTreeMap<String, String>) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(l).map_err(|e| e.to_string())?;
    paths::write_atomic_file(&ledger_path(), &bytes, false).map_err(|e| format!("Couldn't note the imported chats: {e}"))
}

static LEDGER_LOCK: Mutex<()> = Mutex::new(());

fn note(keys: Vec<String>, chat: &str) -> Result<(), String> {
    let _one = LEDGER_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ledger = read_ledger()?;
    for k in keys {
        ledger.insert(k, chat.to_string());
    }
    write_ledger(&ledger)
}

fn store_word(ai: &str) -> &str {
    if ai == "chatgpt" { "codex" } else { ai }
}

pub fn note_copy(ai: &str, session: &str, chat: &str) {
    let _ = note(vec![copy_key(ai, session)], chat);
}

fn copy_key(ai: &str, session: &str) -> String {
    format!("copy:{}:{session}", store_word(ai))
}

pub fn keys(source: &str, f: &Found) -> Vec<String> {
    let own = if source == "export" { format!("{}-web:{}", f.origin.to_lowercase(), f.id) } else { format!("{source}:{}", f.id) };
    let mut out = vec![own];
    if let Some(s) = &f.session {
        let key = format!("{}:{}", store_word(&s.ai), s.id);
        if !out.contains(&key) {
            out.push(key);
        }
    }
    out
}

fn imported_as(ledger: &BTreeMap<String, String>, source: &str, f: &Found, here: &HashSet<String>) -> Option<String> {
    keys(source, f).iter().find_map(|k| ledger.get(k).filter(|id| here.contains(*id))).cloned()
}

fn chats_here() -> HashSet<String> {
    ChatDb::shared().list_active_ids().into_iter().map(|(id, _)| id).collect()
}

fn listing(source: &str, mut found: Vec<Found>) -> Result<Value, String> {
    let (ledger, here) = (read_ledger()?, chats_here());
    let own: HashSet<String> = ChatDb::shared().sessions();
    found.retain(|f| match &f.session {
        Some(s) if ledger.contains_key(&copy_key(&s.ai, &s.id)) => false,
        Some(s) if own.contains(&s.id) => imported_as(&ledger, source, f, &here).is_some(),
        _ => true,
    });
    found.sort_by(|a, b| b.updated.total_cmp(&a.updated));
    let mut folders: Vec<(String, Value)> = Vec::new();
    let mut rows: Vec<Value> = Vec::with_capacity(found.len());
    for f in &found {
        let folder = folder_of(f.project.as_deref());
        let key = folder.as_deref().map(folder_key).unwrap_or_default();
        let shown = match folders.iter().find(|(k, _)| *k == key) {
            Some((_, v)) => v["path"].clone(),
            None => {
                let path = folder.unwrap_or_default();
                let known = projects::saved_paths().into_iter().find(|p| projects::same(p, &path));
                let name = if path.is_empty() { String::new() } else { projects::name_of(&path) };
                let row = json!({"path": path, "name": name, "there": Path::new(&path).is_dir(), "project": known});
                let shown = row["path"].clone();
                folders.push((key, row));
                shown
            }
        };
        rows.push(json!({
            "id": f.id, "name": f.name, "origin": f.origin, "ai": f.ai, "updated": f.updated, "folder": shown,
            "imported": imported_as(&ledger, source, f, &here),
        }));
    }
    let folders: Vec<Value> = folders.into_iter().map(|(_, v)| v).collect();
    Ok(json!({"ok": true, "source": source, "threads": rows, "folders": folders}))
}

static PICKED: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);

fn pick() -> Value {
    let picked = paths::dialog::Dialog::new().title("Choose a ChatGPT or Claude export").directory(paths::home_dir().join("Downloads")).filter("Chat export", &["zip", "json"]).pick_file();
    let Some(path) = picked else { return json!({"ok": true, "cancelled": true}) };
    PICKED.lock().unwrap_or_else(|e| e.into_inner()).insert(path.clone());
    scan("export", Some(&path))
}

fn picked(path: &str) -> Option<PathBuf> {
    let path = PathBuf::from(path);
    PICKED.lock().unwrap_or_else(|e| e.into_inner()).contains(&path).then_some(path)
}

fn scan(source: &str, file: Option<&Path>) -> Value {
    let found = match (source, file) {
        ("export", Some(p)) => web_export::list(p),
        ("export", None) => Err("Choose the export file first.".into()),
        _ => Roots::here().list(source),
    };
    match found.and_then(|found| listing(source, found)) {
        Ok(mut out) => {
            if let Some(p) = file {
                out["file"] = json!(p.display().to_string());
                out["file_name"] = json!(p.file_name().map(|n| n.to_string_lossy().to_string()));
            }
            out
        }
        Err(e) => json!({"ok": false, "error": e}),
    }
}

#[derive(Clone, Default)]
struct Job {
    running: bool,
    source: String,
    total: usize,
    done: usize,
    now: String,
    chats: Vec<Value>,
    failed: Vec<Value>,
    stopped: bool,
}

impl Job {
    fn json(&self) -> Value {
        json!({
            "running": self.running, "source": self.source, "total": self.total, "done": self.done, "now": self.now,
            "chats": self.chats, "failed": self.failed, "stopped": self.stopped,
        })
    }
}

static JOB: LazyLock<Mutex<Job>> = LazyLock::new(Default::default);
static STOP: AtomicBool = AtomicBool::new(false);

fn job() -> std::sync::MutexGuard<'static, Job> {
    JOB.lock().unwrap_or_else(|e| e.into_inner())
}

struct Ended;

impl Drop for Ended {
    fn drop(&mut self) {
        {
            let mut j = job();
            j.running = false;
            j.now = String::new();
        }
        // The page that started it may be closed by now, and only it watched the job.
        for kind in ["projects_changed", "history_changed"] {
            agents::BUS.put(kind, json!({}));
        }
    }
}

fn start(source: &str, file: Option<PathBuf>, ids: Vec<String>, places: HashMap<String, String>) -> Value {
    if source != "export" && !SOURCES.iter().any(|(id, _)| *id == source) {
        return json!({"ok": false, "error": "fridae can't import from there."});
    }
    if source == "export" && file.is_none() {
        return json!({"ok": false, "error": "Choose the export file first."});
    }
    if ids.is_empty() {
        return json!({"ok": false, "error": "Choose at least one chat."});
    }
    {
        let mut j = job();
        if j.running {
            return json!({"ok": false, "error": "An import is already running."});
        }
        *j = Job { running: true, source: source.to_string(), total: ids.len(), ..Job::default() };
    }
    STOP.store(false, Ordering::SeqCst);
    let source = source.to_string();
    thread::spawn(move || {
        let _ended = Ended;
        if let Err(e) = run(&source, file.as_deref(), ids, &places) {
            job().failed.push(json!({"name": "Import", "error": e}));
        }
    });
    json!({"ok": true, "job": job().json()})
}

fn run(source: &str, file: Option<&Path>, ids: Vec<String>, places: &HashMap<String, String>) -> Result<(), String> {
    let mut wanted: HashSet<String> = ids.into_iter().collect();
    let (mut ledger, mut here) = (read_ledger()?, chats_here());
    let mut keep = |found: Found, events: &mut dyn FnMut() -> Result<Vec<Value>, String>| {
        job().now = found.name.clone();
        let taken = imported_as(&ledger, source, &found, &here);
        let result = match taken {
            Some(id) => Ok(id),
            None => events().and_then(|events| store(source, &found, events, places, &note)),
        };
        if let Ok(id) = &result {
            ledger.extend(keys(source, &found).into_iter().map(|k| (k, id.clone())));
            here.insert(id.clone());
        }
        let mut j = job();
        j.done += 1;
        match result {
            Ok(id) => j.chats.push(json!({"id": found.id, "chat": id})),
            Err(e) => j.failed.push(json!({"name": found.name, "error": e})),
        }
    };
    let stopped = || {
        let stop = STOP.load(Ordering::SeqCst);
        if stop {
            job().stopped = true;
        }
        stop
    };
    if source == "export" {
        let file = file.ok_or("Choose the export file first.")?;
        return web_export::each(file, &mut |found, events| {
            if wanted.is_empty() || stopped() {
                return false;
            }
            if wanted.remove(&found.id) {
                keep(found, &mut || Ok(events()));
            }
            true
        });
    }
    let roots = Roots::here();
    for found in roots.list(source)?.into_iter().filter(|f| wanted.contains(&f.id)) {
        if stopped() {
            break;
        }
        keep(found.clone(), &mut || roots.load(source, &found));
    }
    Ok(())
}

pub fn folder_of(folder: Option<&str>) -> Option<String> {
    let folder = folder.map(str::trim).filter(|f| paths::on_local_disk(f))?;
    let slashed = folder.replace('\\', "/");
    let end = slashed.find("/.claude/worktrees/").unwrap_or(folder.len());
    let main = folder[..end].trim_end_matches(['/', '\\']);
    let main = if cfg!(windows) { main.replace('/', "\\") } else { main.to_string() };
    let mut letters = main.chars();
    let main = match letters.next() {
        Some(c) if cfg!(windows) => format!("{}{}", c.to_ascii_uppercase(), letters.as_str()),
        _ => main,
    };
    let dir = Path::new(&main);
    let nowhere = dir.parent().is_none() || projects::same(&main, &paths::home_dir().display().to_string()) || dir.starts_with(std::env::temp_dir()) || dir.starts_with(&paths::PATHS.work) || slashed.contains("/.t3/scratch/");
    (!nowhere).then_some(main)
}

fn folder_key(folder: &str) -> String {
    if cfg!(windows) { folder.to_lowercase() } else { folder.to_string() }
}

fn project_for(folder: Option<&str>, places: &HashMap<String, String>) -> Result<Option<String>, String> {
    let folder = folder_of(folder);
    let place = places.get(&folder.as_deref().map(folder_key).unwrap_or_default()).map(String::as_str).unwrap_or(OWN);
    match place {
        NONE => Ok(None),
        OWN => {
            let Some(folder) = folder.filter(|f| Path::new(f).is_dir()) else { return Ok(None) };
            if !projects::known(&folder) {
                projects::note(&folder);
            }
            Ok(Some(folder))
        }
        other if projects::known(other) => Ok(Some(other.to_string())),
        _ => Err("The project you chose isn't in fridae any more.".into()),
    }
}

type Note<'a> = &'a dyn Fn(Vec<String>, &str) -> Result<(), String>;

fn store(source: &str, found: &Found, events: Vec<Value>, places: &HashMap<String, String>, note: Note<'_>) -> Result<String, String> {
    if !events.iter().any(|e| e["kind"] == "user") {
        return Err("There are no messages in it.".into());
    }
    let project = project_for(found.project.as_deref(), places)?;
    let session = found.session.clone().filter(|s| s.file.is_some() && s.ai == found.ai);
    let id = agents::next_chat_id();
    // Noted first: a note about a chat that isn't here is passed over, but a chat without one would be added again.
    note(keys(source, found), &id)?;
    agents::import_chat(agents::ImportedChat {
        id: id.clone(),
        name: found.name.clone(),
        ai: found.ai.clone(),
        origin: found.origin.clone(),
        project,
        updated: found.updated,
        events,
        session: session.and_then(|s| s.file.map(|f| (s.id, f.display().to_string()))),
    })?;
    Ok(id)
}

pub fn status() -> Value {
    let roots = Roots::here();
    let sources: Vec<Value> = SOURCES.iter().map(|(id, name)| json!({"id": id, "name": name, "there": roots.there(id)})).collect();
    json!({"ok": true, "sources": sources, "job": job().json()})
}

pub fn api(body: &Value) -> Value {
    let word = |k: &str| body[k].as_str().unwrap_or("").to_string();
    let source = word("source");
    match word("action").as_str() {
        "status" => status(),
        "pick" => pick(),
        "scan" => match (source.as_str(), picked(&word("file"))) {
            ("export", None) => json!({"ok": false, "error": "Choose the export file first."}),
            (_, file) => scan(&source, file.as_deref().filter(|_| source == "export")),
        },
        "import" => {
            let ids = body["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect::<HashSet<_>>();
            let places = body["places"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((folder_key(k), v.as_str()?.to_string()))).collect();
            start(&source, picked(&word("file")), ids.into_iter().collect(), places)
        }
        "stop" => {
            STOP.store(true, Ordering::SeqCst);
            json!({"ok": true, "job": job().json()})
        }
        _ => json!({"ok": false, "error": "fridae doesn't know that action."}),
    }
}

pub fn by_id(rows: Vec<Found>) -> Vec<Found> {
    let mut newest: HashMap<String, Found> = HashMap::new();
    for f in rows {
        match newest.get(&f.id) {
            Some(have) if have.updated >= f.updated => {}
            _ => {
                newest.insert(f.id.clone(), f);
            }
        }
    }
    let mut out: Vec<Found> = newest.into_values().collect();
    out.sort_by(|a, b| b.updated.total_cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
    out
}
