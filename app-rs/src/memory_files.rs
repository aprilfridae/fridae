//! Explicit reads and revision-checked writes. Callers never choose a path or a job id.
use crate::prelude::*;

static WRITER: Mutex<()> = Mutex::new(());
const MAX_EXISTING: usize = 4 * 1024 * 1024;

pub(crate) fn safe(text: &str) -> bool {
    !text.contains('\0') && crate::learning::scan::scan(text).is_empty()
}

// The installed app holds the per-user startup lock before this runs. A source
// checkout shares that private directory, but has a different set of projects.
static PREPARATION_FAILED: AtomicBool = AtomicBool::new(false);

fn has_receipt(root: &Path) -> Result<bool> {
    let memory = root.join("memory");
    if !regular(&memory, true)? { return Ok(false); }
    let Some(raw) = load(&memory.join("markdown-ready.json"))? else { return Ok(false) };
    let saved: Value = serde_json::from_str(&raw).map_err(|_| "Invalid memory receipt.")?;
    let id = saved.text("archive");
    if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
        bail!("Invalid archive id.");
    }
    let exports = memory.join("exports");
    let archive = exports.join(id);
    let manifest = archive.join("manifest.json");
    if !regular(&exports, true)? || !regular(&archive, true)? || !regular(&manifest, false)?
        || paths::sha256_file(&manifest).ok().as_deref() != Some(id) {
        bail!("Missing or damaged memory archive.");
    }
    Ok(true)
}

fn prepare_once(root: &Path, run: impl FnOnce() -> bool) -> Result {
    if has_receipt(root)? { return Ok(()); }
    if !run() || !has_receipt(root)? { bail!("Private memory export did not finish."); }
    Ok(())
}

pub(crate) fn prepare_installation() {
    if !paths::packaged() { return; }
    let result = prepare_once(&paths::private_dir(), || {
        let mut cmd = paths::cli(&["memory-export", "--prepare"]);
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let Ok(mut child) = cmd.start() else { return false };
        paths::wait_by(&mut child, Instant::now() + secs(600), || false).is_some_and(|s| s.success())
    });
    if let Err(e) = result {
        PREPARATION_FAILED.store(true, Ordering::Release);
        eprintln!("{e} Original files retained. Check memory-export --dry-run before retrying.");
    }
}

fn local_preferences(root: &Path, args: &Value) -> Result<Value> {
    if PREPARATION_FAILED.load(Ordering::Acquire) {
        bail!("Private memory backup incomplete. Original notes are intact. Check memory-export --dry-run and restart after resolving unavailable sources.");
    }
    Document::user(root).apply(args)
}

struct Document {
    path: PathBuf,
    private: bool,
    bytes: usize,
    lines: usize,
}

fn regular(path: &Path, directory: bool) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.to_string()),
        Ok(m) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if m.file_attributes() & 0x400 != 0 { return Err("Cannot use a reparse point.".into()); }
            }
            #[cfg(unix)]
            if !directory {
                use std::os::unix::fs::MetadataExt;
                if m.nlink() > 1 { return Err("Cannot use linked notes.".into()); }
            }
            if (directory && m.is_dir()) || (!directory && m.is_file()) { Ok(true) }
            else { Err("Expected a regular file or folder without links.".into()) }
        }
    }
}

fn load(path: &Path) -> Result<Option<String>> {
    if !regular(path, false)? { return Ok(None); }
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.open(path).map_err(|e| e.to_string())?;
    if !file.metadata().is_ok_and(|m| m.is_file()) { return Err("Expected a regular file.".into()); }
    let mut data = String::new();
    file.take(MAX_EXISTING as u64 + 1).read_to_string(&mut data).map_err(|e| e.to_string())?;
    if data.len() > MAX_EXISTING { return Err("Open this large document in an editor.".into()); }
    Ok(Some(data))
}

impl Document {
    fn project(root: &Path) -> Self {
        Self { path: root.join(projects::BIBLE), private: false, bytes: 8192, lines: 100 }
    }

    fn user(root: &Path) -> Self {
        Self { path: root.join("USER.md"), private: true, bytes: 4096, lines: 40 }
    }

    /// What the master Bot keeps between talks: it has no project to keep it in.
    fn master(root: &Path) -> Self {
        Self { path: root.join("jobs").join("MASTER.md"), private: true, bytes: 8192, lines: 100 }
    }

    fn job(root: &Path, kind: &str, id: &str) -> Self {
        let key = paths::sha256(format!("{kind}/{id}"));
        Self { path: root.join("jobs").join(format!("{key}.md")), private: true, bytes: 2048, lines: 20 }
    }

    fn snapshot(&self) -> Result<(String, String, &'static str)> {
        let parent = self.path.parent().unwrap();
        if !regular(parent, true)? && !self.private { return Err("The checkout is missing.".into()); }
        let (text, source) = if let Some(s) = load(&self.path)? { (s, "current") }
        else if !self.private && let Some(s) = load(&parent.join(projects::OLD_BIBLE))? { (s, "GAME.md") }
        else { (String::new(), "missing") };
        let revision = paths::sha256(format!("{source}\n{text}"));
        Ok((text, revision, source))
    }

    fn read(&self, offset: usize) -> Result<Value> {
        let (text, revision, source) = self.snapshot()?;
        if !text.is_char_boundary(offset) { return Err("Invalid page offset. Read again.".into()); }
        let end = text.floor_char_boundary((offset + self.bytes).min(text.len()));
        Ok(json!({"ok":true, "exists":source != "missing", "source":source, "revision":revision,
            "text":&text[offset..end], "next":(end < text.len()).then_some(end),
            "bytes":text.len(), "maxBytes":self.bytes, "maxLines":self.lines}))
    }

    fn save(&self, expected: &str, text: &str) -> Result<Value> {
        if text.trim().is_empty() || text.len() > self.bytes || text.lines().count() > self.lines {
            return Err(format!("Supply a complete document up to {} bytes and {} lines. Archive older details first.", self.bytes, self.lines));
        }
        if !safe(text) {
            return Err("Remove secrets, unsafe instructions or data transfers first.".into());
        }
        let _guard = lock(&WRITER);
        let (old, revision, _) = self.snapshot()?;
        if revision != expected { return Err("Notes changed. Read again and reconcile your edits.".into()); }
        if old.len() > self.bytes || old.lines().count() > self.lines {
            return Err("Archive the longer original in an editor first. It was left intact.".into());
        }
        if self.private { rc::ensure_private_dir(self.path.parent().unwrap()).map_err(|e| e.to_string())?; }
        paths::write_atomic_file(&self.path, text.as_bytes(), self.private).map_err(|e| e.to_string())?;
        self.read(0)
    }

    fn apply(&self, args: &Value) -> Result<Value> {
        match args.text("action") {
            "read" => self.read(args.uint("offset") as usize),
            "save" => self.save(args.text("revision"), args.text("text")),
            _ => Err("Use read or save.".into()),
        }
    }
}

fn current_job(chat: &str) -> Option<Document> {
    let root = paths::private_dir();
    if crate::master::is(chat) { return Some(Document::master(&root)); }
    let moved = Document::job(&root, "move", chat);
    if moved.path.try_exists().unwrap_or(true) { return Some(moved); }
    if let Some(id) = crate::manager::job_id_for_notes(chat) { return Some(Document::job(&root, "bot", &id)); }
    if let Some(id) = crate::routines::job_id_for_notes(chat) { return Some(Document::job(&root, "routine", &id)); }
    crate::task_queue::job_id_for_notes(chat).map(|id| Document::job(&root, "task", &id))
}

pub(crate) fn personal_chat(agent: &agents::Agent) -> bool {
    agent.is_ordinary() && !crate::manager::is_manager(&agent.id)
        && !agents::is_protected_standing_chat(&agent.id) && current_job(&agent.id).is_none()
}

pub fn for_chat(agent: &agents::Agent, helper: bool, args: &Value) -> Result<Value> {
    let chat = &agent.id;
    // (the master keeps notes of its own, and what the user asks it to remember)
    if args["action"] == "save" && crate::manager::lock::locked(chat) && !crate::master::is(chat) {
        return Err("A read-only manager cannot edit notes.".into());
    }
    match args.text("scope") {
        "project" => Document::project(Path::new(&agent.work_folder().ok_or("This chat has no project.")?)).apply(args),
        "job" => current_job(chat).ok_or("This chat has no job.")?.apply(args),
        "user" if !helper && (personal_chat(agent) || crate::master::is(chat)) => user(args),
        _ => Err("This chat cannot access that file.".into()),
    }
}

// Only the owner serves this internal endpoint. A desktop never forwards a forwarded request.
pub fn canonical(args: &Value) -> Value {
    if cfg!(feature = "window") { return err_json("Use the paired server."); }
    local_preferences(&paths::private_dir(), args).unwrap_or_else(err_json)
}

pub fn preferences(args: &Value) -> Value { user(args).unwrap_or_else(err_json) }

fn offline(cache: &Value, id: &str, fp: &str, args: &Value) -> Result<Value> {
    if args["action"] != "read" || args.uint("offset") != 0 || id.is_empty() || fp.is_empty()
        || cache["id"] != id || cache["fp"] != fp || cache["page"]["ok"] != true
    {
        return Err("Reconnect to the paired server to use USER.md.".into());
    }
    let mut page = cache["page"].clone();
    page["readOnly"] = json!(true);
    page["offline"] = json!(true);
    Ok(page)
}

fn user(args: &Value) -> Result<Value> {
    use crate::remote_client as remote;
    let root = paths::private_dir();
    if !cfg!(feature = "window") || cfg!(test) { return local_preferences(&root, args); }

    // Serialize cache updates so an earlier read cannot finish after a newer write.
    static SYNC: Mutex<()> = Mutex::new(());
    let _guard = lock(&SYNC);
    let path = root.join("user-cache.json");
    let cache: Value = match load(&path)? {
        Some(s) => serde_json::from_str(&s).map_err(|_| "Invalid preferences cache.")?,
        None => Value::Null,
    };
    let machines = remote::api_machines();
    let known = |id: &str| machines.items("machines").find(|m| m["paired"] == true && m["id"] == id);
    let id = match known(cache.text("id")) {
        Some(m) => m.text("id").to_string(),
        None => match crate::paired::primary_server_peer() {
            Some(server) => server.id,
            None if cache.is_null() => return local_preferences(&root, args),
            None => return Err("Pair your preferences server again.".into()),
        }
    };
    let fp = known(&id).and_then(|m| m.str("fp")).nonempty().ok_or("Pair your preferences server again.")?;
    let body = json!({"action":args["action"], "offset":args["offset"], "revision":args["revision"], "text":args["text"]});
    let answer = remote::forward(remote::book(), &id, "POST", "/api/user-file-owner",
        &[("Content-Type".into(), "application/json".into())], body.to_string().as_bytes());
    let response: Value = serde_json::from_reader(answer.body.take(128 * 1024)).map_err(|_| "Invalid preferences response.")?;
    if answer.status == 502 && response["error"] == "offline" { return offline(&cache, &id, fp, args); }
    if answer.status != 200 || response["ok"] != true {
        return Err(response.str("error").unwrap_or("Preferences unavailable.").into());
    }
    if args.uint("offset") == 0 || args["action"] == "save" {
        rc::ensure_private_dir(&root).map_err(|e| e.to_string())?;
        let data = json!({"id":id, "fp":fp, "page":response});
        paths::write_atomic_file(&path, data.to_string().as_bytes(), true).map_err(|e| e.to_string())?;
    }
    Ok(response)
}

// A moved job can start before its manager follows. Send only its checkpoint alongside
// the chat, never a private filename, preferences, or the text of the project document.
fn transfer(doc: &Document) -> Result<Value> {
    let (text, _, _) = doc.snapshot()?;
    if text.len() > doc.bytes || text.lines().count() > doc.lines {
        return Err("Shorten the job notes before moving this chat.".into());
    }
    Ok(json!({"text":text}))
}

/// Use the same path, safety checks and revision guard as an explicit edit.
pub(crate) fn checkpoint(chat: &str, job: &str, edit: impl FnOnce(&str, usize, usize) -> Option<String>) -> Result {
    let Some(doc) = current_job(chat) else { return Ok(()) };
    let (old, revision, _) = doc.snapshot()?;
    if let Some(text) = edit(&old, doc.bytes, doc.lines)
        && text != old && crate::manager::job_id_for_notes(chat).as_deref() == Some(job) {
        doc.save(&revision, &text)?;
    }
    Ok(())
}

pub fn outgoing(chat: &str) -> Result<Option<Value>> {
    crate::manager::handoff::before_move(chat);
    current_job(chat).as_ref().map(transfer).transpose()
}

fn import(root: &Path, id: &str, note: &Value) -> Result {
    let text = note.str("text").ok_or("Invalid job notes.")?;
    let dest = Document::job(root, "move", id);
    let prior = dest.read(0)?;
    if prior["exists"] == true { return Err("This chat already has a checkpoint.".into()); }
    dest.save(prior.text("revision"), if text.is_empty() { "# Job\n" } else { text })?;
    Ok(())
}

pub fn incoming(id: &str, note: &Value) -> Result {
    if note.is_null() { return Ok(()); }
    import(&paths::private_dir(), id, note)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        let p = paths::test_dir(&paths::random_hex(12));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn startup_requires_both_success_and_a_verified_receipt() {
        let root = root();
        let memory = root.join("memory");
        let receipt = memory.join("markdown-ready.json");
        let bytes = b"test manifest";
        let id = paths::sha256(bytes);
        let dir = memory.join("exports").join(&id);
        fs::create_dir_all(&dir).unwrap();
        assert!(prepare_once(&root, || false).is_err());
        assert!(prepare_once(&root, || true).is_err(), "a successful process alone cannot approve cutover");
        let publish = || {
            fs::write(dir.join("manifest.json"), bytes).unwrap();
            fs::write(&receipt, json!({"archive":id,"preferences":"created"}).to_string()).unwrap();
            true
        };
        prepare_once(&root, publish).unwrap();
        prepare_once(&root, || panic!("already prepared")).unwrap();
        fs::write(dir.join("manifest.json"), b"changed").unwrap();
        assert!(prepare_once(&root, || panic!("do not replace a damaged archive")).is_err());
        fs::write(&receipt, r#"{"archive":"../outside"}"#).unwrap();
        assert!(prepare_once(&root, || panic!("invalid receipt")).is_err());
    }

    #[test]
    fn project_uses_this_checkout_and_does_not_replace_external_edits() {
        let root = root();
        fs::write(root.join("GAME.md"), "older").unwrap();
        let doc = Document::project(&root);
        let old = doc.read(0).unwrap();
        assert_eq!(old["text"], "older");
        doc.save(old.text("revision"), "new").unwrap();
        assert_eq!(fs::read_to_string(root.join("GAME.md")).unwrap(), "older");
        fs::write(root.join("PROJECT.md"), "other editor").unwrap();
        assert!(doc.save(old.text("revision"), "overwrite").is_err());
        assert_eq!(doc.read(0).unwrap()["text"], "other editor");
    }

    #[test]
    fn independent_private_jobs_and_no_path_arguments() {
        let root = root();
        let a = Document::job(&root, "bot", "../outside");
        let b = Document::job(&root, "routine", "../outside");
        assert!(a.path.starts_with(root.join("jobs")));
        assert_eq!(a.path.components().count(), root.components().count() + 2);
        a.save(a.read(0).unwrap().text("revision"), "check logs").unwrap();
        assert_eq!(b.read(0).unwrap()["exists"], false);
        assert!(a.save(a.read(0).unwrap().text("revision"), &"x".repeat(2049)).is_err());
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&a.path).unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    fn page_large_existing_notes_without_truncating_or_replacing() {
        let root = root();
        let s = "🌳".repeat(3000);
        fs::write(root.join("PROJECT.md"), &s).unwrap();
        let d = Document::project(&root);
        let first = d.read(0).unwrap();
        let second = d.read(first.uint("next") as usize).unwrap();
        assert_eq!(format!("{}{}", first.text("text"), second.text("text")), s);
        assert!(d.save(first.text("revision"), first.text("text")).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn refusing_links_protects_both_reads_and_writes() {
        let root = root();
        std::os::unix::fs::symlink("/etc/passwd", root.join("PROJECT.md")).unwrap();
        let d = Document::project(&root);
        assert!(d.read(0).is_err());
        assert!(d.save("", "update").is_err());
        std::os::unix::fs::symlink(&root, root.join("jobs")).unwrap();
        assert!(Document::job(&root, "bot", "x").read(0).is_err());
    }

    #[test]
    fn cache_is_read_only_offline_and_bound_to_the_current_pairing() {
        let cache = json!({"id":"box","fp":"one","page":{"ok":true,"text":"short","revision":"r"}});
        let args = json!({"action":"read"});
        assert_eq!(offline(&cache, "box", "one", &args).unwrap()["text"], "short");
        assert_eq!(offline(&cache, "box", "one", &args).unwrap()["readOnly"], true);
        assert!(offline(&cache, "box", "new", &args).is_err());
        assert!(offline(&cache, "other", "one", &args).is_err());
        assert!(offline(&cache, "box", "one", &json!({"action":"save"})).is_err());
    }

    #[test]
    fn moving_job_uses_a_fresh_private_copy_and_keeps_the_source() {
        let root = root();
        let src = Document::job(&root, "bot", "example");
        src.save(src.read(0).unwrap().text("revision"), "Run tests").unwrap();
        let note = transfer(&src).unwrap();
        import(&root, "receiver", &note).unwrap();
        let dest = Document::job(&root, "move", "receiver");
        let first = dest.read(0).unwrap();
        assert_eq!(first["text"], "Run tests");
        dest.save(first.text("revision"), "Tests passed").unwrap();
        assert!(import(&root, "receiver", &note).is_err());
        assert_eq!(src.read(0).unwrap()["text"], "Run tests");
        assert_eq!(dest.read(0).unwrap()["text"], "Tests passed");
    }

    #[test]
    fn helpers_cannot_use_personal_notes_or_select_jobs() {
        let _turn = crate::app_mcp::tools::testing::serial();
        let a = crate::app_mcp::test_chat("claude");
        assert!(for_chat(&a, true, &json!({"scope":"user","action":"read"})).is_err());
        assert!(for_chat(&a, false, &json!({"scope":"job","action":"read","job":"elsewhere"})).is_err());
        crate::app_mcp::drop_chat(&a);
    }
}
