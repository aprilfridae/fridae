//! Native carry: when a chat moves to another of the user's computers (agents.rs, "moving a chat to another
//! computer"), its AI's own conversation goes with it, so the AI carries on with its whole memory instead of a text
//! hand-over of the chat so far.
//!
//! - `export`, on the computer the chat leaves: the conversation's files as the AI keeps them (`Native`).
//! - The chat file on the other computer notes them (`agents::CarryWaiting`) and they wait beside it (`Native::keep`).
//! - `install`, at the chat's next message there, once the account that message runs on is known (accounts are
//!   picked per message): the files go into that account's store, for the folder the AI works in there, and the
//!   chat resumes the conversation by its id.
//!
//! Anything that does not fit (no files, a store that already has a different copy, a resume the AI refuses) leaves
//! the chat on the text hand-over it would have had anyway: nothing is ever lost, only the AI's own memory is.
//!
//! Only ever adds: the AI's folders (the user's `~/.claude`, `~/.codex`, and the app's own stores) get new files and
//! folders, never a changed or deleted one. A file that is already there is used only when it is this very copy.
//!
//! Per AI (measured on the Mac and the Debian server, 2026-11-30, unless it says assumed):
//! - Claude Code: `<config>/projects/<cwd, every character but A-Z a-z 0-9 as '-'>/<id>.jsonl`, and its side folder
//!   `<id>/` (subagents, tool results). A name longer than 200 is cut there and given `-<hash in base 36>`
//!   (Claude Code 2.1.319's own rule, read in the program). Byte for byte.
//! - Codex (`chatgpt`): `$CODEX_HOME/sessions/YYYY/MM/DD/rollout-<time>-<id>.jsonl`, whose first line
//!   (`session_meta`) names the folder it ran in: that line is rewritten for the folder here. A forked conversation
//!   (`history_base`) is not carried. Assumed from cloudroom's code: Codex is not installed on the Mac.
//! - Cursor: the app's own store, `config/chats/<md5 of the workspace>/<id>/` (a process per message) or
//!   `config/acp-sessions/<id>/` (a kept process): `meta.json` (its `cwd` rewritten) and the SQLite `store.db` as
//!   whole files, taken while the chat is idle (a move waits for that), with its `-wal` when there is one.
//! - OpenCode: the app's own server's export and import (`opencode::export_session`, `import_session`).
//! - Antigravity (`gemini`): not carried. Its conversation is a SQLite file whose workspace sits in a protobuf
//!   inside it, which the app cannot rewrite without a SQLite library; it goes over as the text hand-over.

use base64::Engine;

use crate::prelude::*;

/// The most a conversation's files may come to: a moving chat goes in one request of at most 64 MB
/// (`remote_host::BODY_LIMIT`), base64 makes these a third bigger, and the chat's own events go too.
pub const MOST: usize = 32_000_000;

/// The most files one conversation may have (Claude Code's side folder can hold many tool results).
const MOST_FILES: usize = 400;

/// The AIs whose conversations are carried.
pub const CARRIED: [&str; 4] = ["claude", "opencode", "chatgpt", "cursor"];

/// One file of a conversation: where it goes, relative to the AI's store as `install` reads it (forward slashes).
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub path: String,
    pub data: Vec<u8>,
}

/// An AI's own conversation, as it goes with a moving chat.
#[derive(Clone, Debug, PartialEq)]
pub struct Native {
    pub ai: String,
    pub session: String,
    pub files: Vec<File>,
}

impl Native {
    fn size(&self) -> usize {
        self.files.iter().map(|f| f.data.len()).sum()
    }

    /// As it goes in `move_out`'s answer: each file's bytes in base64.
    pub fn json(&self) -> Value {
        let b64 = base64::engine::general_purpose::STANDARD;
        let files: Vec<Value> = self.files.iter().map(|f| json!({"path": f.path, "data": b64.encode(&f.data)})).collect();
        json!({"ai": self.ai, "session": self.session, "files": files})
    }

    /// What came from the other computer, if it is a conversation this app would have sent: an AI that is carried,
    /// a plain id, plain relative paths (each once), and no more than `MOST` in all. Anything else is not used.
    pub fn read(v: &Value) -> Option<Native> {
        let b64 = base64::engine::general_purpose::STANDARD;
        let ai = v.str("ai").filter(|a| CARRIED.contains(a))?;
        let session = v.str("session").filter(|s| plain(s))?;
        let list = v["files"].as_array().filter(|l| !l.is_empty() && l.len() <= MOST_FILES)?;
        let mut files: Vec<File> = Vec::new();
        let mut size = 0;
        for f in list {
            let path = f.str("path").filter(|p| safe_path(p))?;
            let data = b64.decode(f.str("data")?).ok()?;
            size += data.len();
            if size > MOST || files.iter().any(|g| g.path == path) {
                return None;
            }
            files.push(File { path: path.to_string(), data });
        }
        Some(Native { ai: ai.to_string(), session: session.to_string(), files })
    }

    /// Kept in `dir` until the chat's next message (`load`): one file, replaced whole.
    pub fn keep(&self, dir: &Path) -> io::Result<()> {
        paths::write_atomic_file(&dir.join("native.json"), self.json().to_string().as_bytes(), false)
    }

    pub fn load(dir: &Path) -> Option<Native> {
        let v: Value = serde_json::from_slice(&fs::read(dir.join("native.json")).ok()?).ok()?;
        Native::read(&v)
    }
}

pub fn copy_of(ai: &str, session: &str, path: &Path) -> Option<Native> {
    if !plain(session) || !path.is_file() {
        return None;
    }
    let mut data = Vec::new();
    let most = if ai == "claude" { COPY_READ_MOST } else { MOST as u64 + 1 };
    io::Read::read_to_end(&mut io::Read::take(crate::chat_import::open_lines(path).ok()?, most), &mut data).ok()?;
    if data.len() as u64 == most {
        return None;
    }
    let new = new_id();
    let (data, at) = match ai {
        "claude" => (crate::chat_import::copy_claude(&data, session, &new)?, format!("{new}.jsonl")),
        "chatgpt" => {
            let name = path.file_name()?.to_str()?;
            let name = name.strip_suffix(".zst").unwrap_or(name).strip_suffix(&format!("-{session}.jsonl"))?;
            let day: Vec<&str> = name.strip_prefix("rollout-")?.get(..10)?.split('-').collect();
            (crate::chat_import::copy_codex(&whole_lines(data), session, &new)?, format!("sessions/{}/{name}-{new}.jsonl", day.join("/")))
        }
        _ => return None,
    };
    (data.len() <= MOST && safe_path(&at)).then(|| Native { ai: ai.to_string(), session: new, files: vec![File { path: at, data }] })
}

const COPY_READ_MOST: u64 = 256_000_000;

fn new_id() -> String {
    let h = rc::random_hex(16);
    format!("{}-{}-4{}-a{}-{}", &h[..8], &h[8..12], &h[13..16], &h[17..20], &h[20..32])
}

/// An id that is safe as a file or folder name: letters, digits, '-' and '_'.
fn plain(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && s.is_plain("-_")
}

/// A relative path that stays inside the folder it is joined to, on every system.
fn safe_path(p: &str) -> bool {
    !p.is_empty() && p.len() <= 400 && !p.contains(['\\', ':', '\0']) && p.split('/').all(|c| !c.is_empty() && c != "." && c != "..")
}

// ------------------------------------------------------------------ the two ends

/// The conversation `session` of the chat's AI, as it goes to the other computer. `account`: the chat's added
/// account's name (None: the user's own). None when the AI is not carried, its files are not found, or they come to
/// more than `MOST`.
pub fn export(ai: &str, session: &str, account: Option<&str>) -> Option<Native> {
    if !plain(session) {
        return None;
    }
    let files = match ai {
        "claude" => claude_export(&claude_config(account, false)?, session),
        "chatgpt" => codex_export(&codex_config(account, false)?, session),
        "cursor" => cursor_export(&crate::cursor::config_with(session), session),
        "opencode" => opencode_export(session),
        _ => None,
    }?;
    let n = Native { ai: ai.to_string(), session: session.to_string(), files };
    (!n.files.is_empty() && n.files.len() <= MOST_FILES && n.size() <= MOST).then_some(n)
}

/// The conversation put in the AI's store on this computer, for the account the chat's message runs on (`account`,
/// None: the user's own) and the folder its AI works in (`folder`). The id to resume, or why it could not be.
pub fn install(n: &Native, account: Option<&str>, folder: &Path) -> Result<String> {
    let at = folder.shown();
    match n.ai.as_str() {
        "claude" => claude_install(&claude_config(account, true).ok_or("That Claude account isn't set up here.")?, n, folder),
        "chatgpt" => codex_install(&codex_config(account, true).ok_or("That ChatGPT account isn't set up here.")?, n, &at),
        // Cursor finds its chats by the MD5 of the folder's real path (as `project_slug` names it), links followed
        "cursor" => cursor_install(&crate::cursor::config_dir(), n, &paths::real_as_far_as_exists(folder).shown()),
        "opencode" => opencode_install(n, folder),
        _ => Err("This AI's conversations are not carried.".into()),
    }
}

// ------------------------------------------------------------------ adding files, never replacing

/// Whether a file can go to `dest`: nothing is there (New), or this very file is (Same).
#[derive(Debug, PartialEq)]
enum Fit {
    New,
    Same,
}

fn fits(dest: &Path, data: &[u8]) -> Result<Fit> {
    match fs::symlink_metadata(dest) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Fit::New),
        Ok(m) if m.is_file() && m.len() == data.len() as u64 && fs::read(dest).is_ok_and(|have| have == data) => Ok(Fit::Same),
        _ => Err(format!("{} is there already and differs, so it was left as it is.", dest.display())),
    }
}

/// The files written where they go, in their order: all of them looked at first, so none is written when one of
/// them is there already and differs. A file that is there and the same is left as it is.
fn add_all(list: &[(PathBuf, Vec<u8>)]) -> Result {
    let fit: Vec<Fit> = list.iter().map(|(dest, data)| fits(dest, data)).collect::<Result<_, _>>()?;
    for ((dest, data), fit) in list.iter().zip(fit) {
        if fit == Fit::New {
            add(dest, data)?;
        }
    }
    Ok(())
}

/// One new file: written beside it first, then linked into place, which fails rather than replace a file that
/// appeared meanwhile. (Where hard links are not to be had, it is made with "create new", which never replaces one
/// either.) Only the user can read it, as the AIs keep their conversations.
fn add(dest: &Path, data: &[u8]) -> Result {
    let dir = dest.parent().ok_or("No folder for a file.")?;
    let name = dest.file_name().ok_or("No name for a file.")?.to_string_lossy().to_string();
    fs::create_dir_all(dir).map_err(|e| format!("Couldn't make {}: {e}", dir.display()))?;
    let tmp = dir.join(format!(".{name}.fridae-carry-{}-{}", process::id(), paths::random_hex(1)));
    let written = create_new(&tmp, data);
    let placed = written.and_then(|()| match fs::hard_link(&tmp, dest) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => create_new(dest, data),
    });
    let _ = fs::remove_file(&tmp);
    match placed {
        Ok(()) => Ok(()),
        // (the same file, put there meanwhile by an earlier try of this very move)
        Err(_) if fits(dest, data) == Ok(Fit::Same) => Ok(()),
        Err(e) => Err(format!("Couldn't write {}: {e}", dest.display())),
    }
}

fn create_new(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut o = fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(path)?;
    f.write_all(data)?;
    f.sync_all()
}

/// A file's whole lines: a last line still being written when it was read is left out.
fn whole_lines(mut data: Vec<u8>) -> Vec<u8> {
    let end = data.iter().rposition(|b| *b == b'\n').map(|i| i + 1).unwrap_or(0);
    data.truncate(end);
    data
}

/// Every plain file under `dir`, by its path relative to it (forward slashes), never following a link; none when
/// there are more than `MOST_FILES`.
fn files_under(dir: &Path) -> Vec<(String, PathBuf)> {
    fn walk(dir: &Path, rel: &str, out: &mut Vec<(String, PathBuf)>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(m) = fs::symlink_metadata(e.path()) else { continue };
            let name = e.file_name().shown();
            let r = if rel.is_empty() { name } else { format!("{rel}/{name}") };
            if m.is_dir() {
                walk(&e.path(), &r, out);
            } else if m.is_file() && safe_path(&r) {
                out.push((r, e.path()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, "", &mut out);
    out.sort();
    if out.len() > MOST_FILES {
        out.clear();
    }
    out
}

/// The size of a file, or of every file under a folder.
fn size_of(path: &Path) -> u64 {
    fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// The newest of these files.
fn newest(list: impl Iterator<Item = PathBuf>) -> Option<PathBuf> {
    list.max_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok())
}

// ------------------------------------------------------------------ Claude Code

/// The Claude Code config folder of an account: an added one's (made ready for a command when `prepare`, as a turn
/// does), or the user's own.
pub(crate) fn claude_config(account: Option<&str>, prepare: bool) -> Option<PathBuf> {
    config_of("claude", account, prepare, own_claude)
}

fn config_of(ai: &str, account: Option<&str>, prepare: bool, own: fn() -> PathBuf) -> Option<PathBuf> {
    match account {
        Some(name) if prepare => accounts::prepare_of(ai, name),
        Some(name) => accounts::folder_of(ai, name),
        None => Some(own()),
    }
}

/// The user's own Claude Code config folder, as a turn on it has it (`ClaudeLaunch::command`: a testing home of
/// the app's own changes HOME, which moves `~/.claude` unless `CLAUDE_CONFIG_DIR` says otherwise).
fn own_claude() -> PathBuf {
    #[cfg(not(test))]
    if env::var_os("CLAUDE_CONFIG_DIR").is_none_or(|v| v.is_empty())
        && let Some(home) = agents::claude_home()
    {
        return home.join(".claude");
    }
    accounts::users_claude()
}

/// The folder Claude Code keeps a working folder's conversations in, under `<config>/projects`: the folder's path
/// with every UTF-16 unit that is not an ASCII letter or digit as '-' (`C:\x` is `C--x`), and one longer than 200
/// cut there and given '-' and a hash of the whole path in base 36 (Claude Code 2.1.319's own rule).
pub fn claude_project_name(path: &str) -> String {
    let name: String = path.encode_utf16().map(|u| if u < 128 && (u as u8).is_ascii_alphanumeric() { u as u8 as char } else { '-' }).collect();
    if name.len() <= 200 {
        return name;
    }
    let mut h: i32 = 0;
    for u in path.encode_utf16() {
        h = h.wrapping_shl(5).wrapping_sub(h).wrapping_add(i32::from(u));
    }
    format!("{}-{}", &name[..200], base36(i64::from(h).unsigned_abs()))
}

fn base36(mut n: u64) -> String {
    let digits = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = Vec::new();
    loop {
        out.push(digits[(n % 36) as usize]);
        n /= 36;
        if n == 0 {
            break;
        }
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// The working folder as Claude Code sees it: its real path (it names the folder by `process.cwd()`), without
/// Windows' `\\?\` prefix.
pub fn claude_cwd(folder: &Path) -> String {
    let real = fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf()).shown();
    match real.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => real.strip_prefix(r"\\?\").owned().unwrap_or(real),
    }
}

/// A Claude Code conversation: its transcript (`<id>.jsonl`, in whichever project folder it is: the newest when
/// more than one has it) and its side folder (`<id>/`). The transcript alone when the side folder would make it too
/// big; nothing when the transcript is, or does not name the conversation.
fn claude_export(config: &Path, session: &str) -> Option<Vec<File>> {
    let name = format!("{session}.jsonl");
    let found = newest(fs::read_dir(config.join("projects")).ok()?.flatten().map(|d| d.path().join(&name)).filter(|p| p.is_file()))?;
    if size_of(&found) > MOST as u64 {
        return None;
    }
    let main = whole_lines(fs::read(&found).ok()?);
    let id = format!("\"sessionId\":\"{session}\"");
    if !main.windows(id.len()).any(|w| w == id.as_bytes()) {
        return None;
    }
    let mut files = Vec::new();
    let mut size = main.len();
    let side = files_under(&found.with_file_name(session));
    if side.iter().map(|(_, p)| size_of(p) as usize).sum::<usize>() + size <= MOST {
        for (rel, p) in side {
            let Ok(data) = fs::read(&p) else { continue };
            size += data.len();
            files.push(File { path: format!("{session}/{rel}"), data });
        }
    }
    if size > MOST {
        files.clear();
    }
    files.push(File { path: name, data: main });
    Some(files)
}

/// The conversation put where Claude Code finds it for `folder`: its project folder there. The transcript goes last,
/// so the conversation is only there once all of it is.
fn claude_install(config: &Path, n: &Native, folder: &Path) -> Result<String> {
    let main = format!("{}.jsonl", n.session);
    let side = format!("{}/", n.session);
    if !n.files.iter().any(|f| f.path == main) || n.files.iter().any(|f| f.path != main && !f.path.starts_with(&side)) {
        bail!("Those aren't the files of a Claude Code conversation.");
    }
    let dir = config.join("projects").join(claude_project_name(&claude_cwd(folder)));
    let mut list: Vec<(PathBuf, Vec<u8>)> = n.files.iter().filter(|f| f.path != main).map(|f| (dir.join(&f.path), f.data.clone())).collect();
    list.extend(n.files.iter().filter(|f| f.path == main).map(|f| (dir.join(&f.path), f.data.clone())));
    add_all(&list)?;
    Ok(n.session.clone())
}

/// Deletes what an AI kept of a conversation on this computer. The caller has made sure that no chat goes on in it.
pub fn erase(ai: &str, session: &str, account: Option<&str>) {
    // (it becomes part of file names)
    if session.len() < 8 || !session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { return; }
    let gone = |p: PathBuf| { let _ = if p.is_dir() { fs::remove_dir_all(&p) } else { fs::remove_file(&p) }; };
    match ai {
        "claude" => for d in claude_config(account, false).and_then(|c| fs::read_dir(c.join("projects")).ok()).into_iter().flatten().flatten() {
            for name in [format!("{session}.jsonl"), session.to_string()] { let p = d.path().join(name); if fs::symlink_metadata(&p).is_ok() { gone(p); } }
        },
        "chatgpt" => if let Some(home) = codex_config(account, false) { rollouts(&home, session).into_iter().for_each(gone); },
        "gemini" => if let Some(home) = crate::antigravity::conversations_of(account) {
            for kind in ["brain", "conversations", "implicit"] {
                for e in fs::read_dir(home.join(kind)).into_iter().flatten().flatten() { if e.file_name().shown().split('.').next() == Some(session) { gone(e.path()); } }
            }
        },
        _ => {}
    }
}

// ------------------------------------------------------------------ Codex

/// Codex's folder (`CODEX_HOME`, else `~/.codex`): the app runs Codex with the user's own. (Tests: one of their own.)
fn codex_home() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("codex-home");
    #[allow(unreachable_code)]
    accounts::said_or_home("CODEX_HOME", ".codex")
}

/// The Codex home folder of an account: an added one's (made ready when `prepare`), or the user's own.
fn codex_config(account: Option<&str>, prepare: bool) -> Option<PathBuf> {
    config_of("chatgpt", account, prepare, codex_home)
}

pub(crate) fn codex_rollout(session: &str, codex_dir: Option<&Path>) -> Option<PathBuf> {
    let home = codex_dir.map(Path::to_path_buf).unwrap_or_else(codex_home);
    let sessions = home.join("sessions");
    newest(rollouts(&home, session).into_iter().filter(|p| p.starts_with(&sessions)))
}

/// Every saved Codex conversation with this id, active or archived (`rollout-<time>-<id>.jsonl`). Looked for by name
/// through every folder (Codex keeps one a day: `sessions/2026/11/30/`), however many conversations there are: only
/// the matches are kept, so a full history never hides one (`files_under` gives up past MOST_FILES).
fn rollouts(home: &Path, session: &str) -> Vec<PathBuf> {
    let end = format!("-{session}.jsonl");
    fn walk(dir: &Path, depth: usize, end: &str, out: &mut Vec<PathBuf>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(m) = fs::symlink_metadata(e.path()) else { continue };
            let name = e.file_name().shown();
            if m.is_dir() && depth < 6 {
                walk(&e.path(), depth + 1, end, out);
            } else if m.is_file() && name.starts_with("rollout-") && name.ends_with(end) && safe_path(&name) {
                out.push(e.path());
            }
        }
    }
    let mut out = Vec::new();
    for d in ["sessions", "archived_sessions"] {
        walk(&home.join(d), 0, &end, &mut out);
    }
    out.sort();
    out
}

/// A Codex conversation: its rollout file, under `sessions/`. Not one that is archived, a fork (it reads its
/// parents' files as well), or one whose first line does not name it.
fn codex_export(home: &Path, session: &str) -> Option<Vec<File>> {
    let sessions = home.join("sessions");
    let found = newest(rollouts(home, session).into_iter().filter(|p| p.starts_with(&sessions)))?;
    if size_of(&found) > MOST as u64 {
        return None;
    }
    let data = whole_lines(fs::read(&found).ok()?);
    let head = codex_head(&data, session)?;
    if !head["payload"]["history_base"].is_null() {
        return None;
    }
    let rel = found.strip_prefix(home).ok()?.components().map(|c| c.as_os_str().shown()).joined("/");
    Some(vec![File { path: rel, data }])
}

/// A rollout's first line, when it is the `session_meta` of this conversation.
fn codex_head(data: &[u8], session: &str) -> Option<Value> {
    let nl = data.iter().position(|b| *b == b'\n')?;
    let head: Value = serde_json::from_slice(&data[..nl]).ok()?;
    (head["type"] == "session_meta" && head["payload"]["id"] == session).then_some(head)
}

/// The conversation put in Codex's folder here, its first line saying the folder it works in now. One Codex already
/// has (by any file name) is resumed only when it is this very copy.
fn codex_install(home: &Path, n: &Native, cwd: &str) -> Result<String> {
    let [f] = n.files.as_slice() else { bail!("A Codex conversation is one file.") };
    let name = f.path.rsplit('/').next().unwrap_or("");
    if !f.path.starts_with("sessions/") || !name.starts_with("rollout-") || !name.ends_with(&format!("-{}.jsonl", n.session)) {
        bail!("That isn't the file of a Codex conversation.");
    }
    let data = codex_moved(&f.data, &n.session, cwd).ok_or("That isn't the file of a Codex conversation.")?;
    if let Some(have) = rollouts(home, &n.session).first() {
        return match fits(have, &data) {
            Ok(Fit::Same) => Ok(n.session.clone()),
            _ => Err("Codex has another copy of this conversation here, so it was left as it is.".into()),
        };
    }
    add_all(&[(home.join(&f.path), data)])?;
    Ok(n.session.clone())
}

/// A rollout with its first line moved to `cwd`: the folder it works in, its workspace roots (`moved_roots`), and
/// without the tools the other computer's process had added (`dynamic_tools`). The other lines as they were.
fn codex_moved(data: &[u8], session: &str, cwd: &str) -> Option<Vec<u8>> {
    let mut head = codex_head(data, session)?;
    let nl = data.iter().position(|b| *b == b'\n')?;
    let p = &mut head["payload"];
    let source = p.owned("cwd");
    p["cwd"] = json!(cwd);
    if let Some(o) = p.as_object_mut() {
        o.remove("dynamic_tools");
    }
    if let Some(roots) = p["runtime_workspace_roots"].as_array().cloned() {
        p["runtime_workspace_roots"] = json!(moved_roots(&roots, source.as_deref(), cwd));
    }
    let mut out = serde_json::to_vec(&head).ok()?;
    out.push(b'\n');
    out.extend_from_slice(&data[nl + 1..]);
    Some(out)
}

/// A rollout's workspace roots on the computer it moved to: the folder it worked in there becomes the one here,
/// and a root of the other kind of system (a Windows path on a Mac, say) is dropped, since Codex refuses another
/// system's roots. Never none when it had some: none would mean "no workspace". (After cloudroom's `files.py`,
/// which maps them between Windows and POSIX; here the folder is mapped between two POSIX computers too.)
fn moved_roots(roots: &[Value], source: Option<&str>, cwd: &str) -> Vec<String> {
    let posix = cwd.starts_with('/');
    let key = |p: &str| if p.starts_with('/') { p.trim_end_matches('/').to_string() } else { p.replace('/', "\\").trim_end_matches('\\').to_lowercase() };
    let mut out: Vec<String> = Vec::new();
    for root in roots.iter().filter_map(Value::as_str) {
        let root = if source.is_some_and(|s| key(s) == key(root)) {
            cwd
        } else if root.starts_with('/') == posix {
            root
        } else {
            continue;
        };
        if !out.iter().any(|r| r == root) {
            out.push(root.to_string());
        }
    }
    if out.is_empty() && !roots.is_empty() {
        out.push(cwd.to_string());
    }
    out
}

// ------------------------------------------------------------------ Cursor

/// A Cursor conversation, from the app's own store: the folder of a process per message's chat
/// (`chats/<workspace hash>/<id>/`, as "chat/...") or of a kept process's session (`acp-sessions/<id>/`, as
/// "acp/..."). Its SQLite file whole, with its write-ahead log when there is one (the shared-memory file is
/// rebuilt from that), taken while the chat is idle.
fn cursor_export(config: &Path, session: &str) -> Option<Vec<File>> {
    let per_message = fs::read_dir(config.join("chats")).into_iter().flatten().flatten().map(|h| h.path().join(session)).find(|d| d.join("store.db").is_file());
    let (dir, kind) = match per_message {
        Some(d) => (d, "chat"),
        None => {
            let d = config.join("acp-sessions").join(session);
            d.join("store.db").is_file().then_some((d, "acp"))?
        }
    };
    let list: Vec<(String, PathBuf)> = files_under(&dir).into_iter().filter(|(rel, _)| !rel.ends_with("-shm")).collect();
    if list.iter().map(|(_, p)| size_of(p)).sum::<u64>() > MOST as u64 {
        return None;
    }
    list.into_iter().map(|(rel, p)| Some(File { path: format!("{kind}/{rel}"), data: fs::read(p).ok()? })).collect()
}

/// The conversation put in the app's Cursor store, for the workspace the chat's Cursor works in here: a process per
/// message finds its chats by the MD5 of that folder's path (measured: `~/.cursor/chats/<md5("/Users/…")>`). Its
/// `meta.json` says that folder too.
fn cursor_install(config: &Path, n: &Native, workspace: &str) -> Result<String> {
    let kind = n.files.first().and_then(|f| f.path.split_once('/')).map(|(k, _)| k).unwrap_or("");
    let base = match kind {
        "chat" => config.join("chats").join(md5_hex(workspace.as_bytes())).join(&n.session),
        "acp" => config.join("acp-sessions").join(&n.session),
        _ => bail!("Those aren't the files of a Cursor conversation."),
    };
    let mut list = Vec::new();
    for f in &n.files {
        let Some(rest) = f.path.strip_prefix(kind).and_then(|r| r.strip_prefix('/')) else {
            bail!("Those aren't the files of a Cursor conversation.");
        };
        let data = if rest == "meta.json" { with_cwd(&f.data, workspace) } else { f.data.clone() };
        list.push((base.join(rest), data));
    }
    if !list.iter().any(|(p, _)| p.file_name().is_some_and(|n| n == "store.db")) {
        bail!("A Cursor conversation without its store.");
    }
    add_all(&list)?;
    Ok(n.session.clone())
}

/// A `meta.json` that says the folder it works in now (as it was, when it has no `cwd` or is not JSON).
fn with_cwd(data: &[u8], cwd: &str) -> Vec<u8> {
    match serde_json::from_slice::<Value>(data) {
        Ok(Value::Object(mut m)) if m.contains_key("cwd") => {
            m.set("cwd", json!(cwd));
            serde_json::to_vec(&Value::Object(m)).unwrap_or_else(|_| data.to_vec())
        }
        _ => data.to_vec(),
    }
}

/// MD5 (RFC 1321), as lower-case hex: how Cursor names a workspace's folder of chats. Not for anything secret.
pub fn md5_hex(input: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6,
        10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: Vec<u32> = (0..64).map(|i| ((i as f64 + 1.0).sin().abs() * 4_294_967_296.0) as u32).collect();
    let mut msg = input.to_vec();
    let bits = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_le_bytes());
    let (mut a0, mut b0, mut c0, mut d0) = (0x6745_2301u32, 0xefcd_ab89u32, 0x98ba_dcfeu32, 0x1032_5476u32);
    for chunk in msg.chunks(64) {
        let m: Vec<u32> = chunk.chunks(4).map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])).collect();
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    [a0, b0, c0, d0].iter().flat_map(|v| v.to_le_bytes()).map(|b| format!("{b:02x}")).collect()
}

// ------------------------------------------------------------------ OpenCode

/// An OpenCode conversation, as the app's own OpenCode server exports it (`{info, messages}`). Never in tests,
/// which start no server.
fn opencode_export(session: &str) -> Option<Vec<File>> {
    #[cfg(test)]
    {
        let _ = session;
        None
    }
    #[cfg(not(test))]
    {
        let v = crate::opencode::export_session(session)?;
        Some(vec![File { path: "session.json".into(), data: serde_json::to_vec(&v).ok()? }])
    }
}

fn opencode_install(n: &Native, folder: &Path) -> Result<String> {
    #[cfg(test)]
    {
        let _ = (n, folder);
        Err("No OpenCode server in tests.".into())
    }
    #[cfg(not(test))]
    opencode_install_with(n, folder, &crate::opencode::import_session, &crate::opencode::export_session)
}

/// How a conversation is handed to OpenCode's server: its status and answer (`opencode::import_session`).
type Import<'a> = dyn Fn(&Value) -> Result<(u16, Value)> + 'a;

/// The conversation imported into OpenCode for `folder` (`import`: the server's answer, `saved`: its export of a
/// conversation it has). One OpenCode already has (it answers 409) is resumed only when its messages are these.
fn opencode_install_with(n: &Native, folder: &Path, import: &Import<'_>, saved: &dyn Fn(&str) -> Option<Value>) -> Result<String> {
    let wrong = || "That isn't an OpenCode conversation.".to_string();
    let [f] = n.files.as_slice() else { return Err(wrong()) };
    let mut body: Value = serde_json::from_slice(&f.data).map_err(|_| wrong())?;
    if f.path != "session.json" || body["info"]["id"] != n.session.as_str() || !body["messages"].is_array() {
        return Err(wrong());
    }
    body["location"] = json!({"directory": folder});
    match import(&body)? {
        (200..=299, v) => Ok(v["data"].str("id").filter(|id| plain(id)).unwrap_or(&n.session).to_string()),
        (409, _) => match saved(&n.session) {
            Some(have) if have["messages"] == body["messages"] => Ok(n.session.clone()),
            _ => Err("OpenCode has another copy of this conversation here, so it was left as it is.".into()),
        },
        (code, v) => Err(format!("OpenCode didn't take the conversation ({code}: {}).", clamp_chars(&v.to_string(), 200))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A test's own folder, empty.
    fn fresh(name: &str) -> PathBuf {
        let d = paths::test_dir(&format!("carry-{name}"));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(path: &Path, data: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }

    #[test]
    fn claude_names_a_folder_as_claude_code_does() {
        // (each checked against Claude Code 2.1.319's own function, run in node)
        assert_eq!(claude_project_name("/Users/user/fridae studios"), "-Users-user-fridae-studios");
        assert_eq!(claude_project_name(r"C:\Users\User\Fridae Studios\games\Odd One In é"), "C--Users-User-Fridae-Studios-games-Odd-One-In--");
        let long = format!("/srv/games/{}", "Castle Gates é ".repeat(20));
        let name = claude_project_name(&long);
        assert_eq!(name.len(), 207);
        assert!(name.ends_with("-Castle-Ga-ko76sr"), "{name}");
        assert_eq!(base36(0), "0");
        assert_eq!(base36(36 * 36 - 1), "zz");
    }

    #[test]
    fn md5_is_md5() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"The quick brown fox jumps over the lazy dog"), "9e107d9d372bb6826bd81d3542a419d6");
        // Cursor's folder for chats in /home/user
        assert_eq!(md5_hex(b"/home/user"), "172a819acda4cd9aa2f1541b25ea0a9e");
        assert_eq!(md5_hex(&[b'a'; 200]).len(), 32);
    }

    #[test]
    fn what_comes_from_the_other_computer_is_used_only_when_it_is_plain() {
        let n = Native { ai: "claude".into(), session: "abc-1".into(), files: vec![File { path: "abc-1.jsonl".into(), data: b"{}\n".to_vec() }] };
        assert_eq!(Native::read(&n.json()), Some(n.clone()));
        for bad in ["../x", "/etc/passwd", "a/../b", r"a\b", "C:x", "", "a//b", "./a"] {
            let mut v = n.json();
            v["files"][0]["path"] = json!(bad);
            assert!(Native::read(&v).is_none(), "{bad}");
        }
        let mut v = n.json();
        v["ai"] = json!("gemini");
        assert!(Native::read(&v).is_none(), "Antigravity's conversations are not carried");
        let mut v = n.json();
        v["session"] = json!("../../x");
        assert!(Native::read(&v).is_none());
        let mut v = n.json();
        v["files"] = json!([n.json()["files"][0], n.json()["files"][0]]);
        assert!(Native::read(&v).is_none(), "a path twice");
        // kept beside the chat and read back after a restart
        let d = fresh("keep");
        n.keep(&d).unwrap();
        assert_eq!(Native::load(&d), Some(n));
        assert!(Native::load(&d.join("none")).is_none());
    }

    #[test]
    fn a_file_is_only_ever_added() {
        let d = fresh("add");
        let a = d.join("x/a.jsonl");
        add_all(&[(a.clone(), b"one\n".to_vec())]).unwrap();
        assert_eq!(fs::read(&a).unwrap(), b"one\n");
        add_all(&[(a.clone(), b"one\n".to_vec())]).expect("the same file again: nothing to do");
        let b = d.join("x/b.jsonl");
        assert!(add_all(&[(b.clone(), b"new\n".to_vec()), (a.clone(), b"two\n".to_vec())]).is_err());
        assert_eq!(fs::read(&a).unwrap(), b"one\n", "never replaced");
        assert!(!b.exists(), "nothing is written when any of them differs");
        assert!(fs::read_dir(d.join("x")).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().contains("fridae-carry")), "no file left beside");
        assert_eq!(whole_lines(b"a\nb\nhalf".to_vec()), b"a\nb\n");
        assert_eq!(whole_lines(b"half".to_vec()), b"");
    }

    #[test]
    fn a_claude_conversation_goes_to_the_project_folder_of_the_new_place() {
        let (from, to) = (fresh("claude-from"), fresh("claude-to"));
        let id = "0b1c2d3e-0000-4000-8000-000000000001";
        let line = format!("{{\"type\":\"user\",\"sessionId\":\"{id}\",\"cwd\":\"/Users/a/castle\"}}\n");
        write(&from.join(format!("projects/-Users-a-castle/{id}.jsonl")), format!("{line}{line}{{\"torn").as_bytes());
        write(&from.join(format!("projects/-Users-a-castle/{id}/subagents/agent-1.jsonl")), b"{}\n");
        let files = claude_export(&from, id).expect("found in its project folder");
        assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), [format!("{id}/subagents/agent-1.jsonl"), format!("{id}.jsonl")]);
        assert_eq!(files[1].data, format!("{line}{line}").as_bytes(), "the torn last line is left out");
        assert!(claude_export(&from, "0b1c2d3e-0000-4000-8000-000000000999").is_none());
        let n = Native { ai: "claude".into(), session: id.into(), files };

        let castle = fresh("claude-castle dir");
        assert_eq!(claude_install(&to, &n, &castle), Ok(id.to_string()));
        let dir = to.join("projects").join(claude_project_name(&claude_cwd(&castle)));
        assert_eq!(fs::read(dir.join(format!("{id}.jsonl"))).unwrap(), n.files[1].data, "byte for byte");
        assert!(dir.join(format!("{id}/subagents/agent-1.jsonl")).is_file());
        assert!(!claude_cwd(&castle).contains(r"\\?\"));
        // again (the same move asked twice, or the chat came back unchanged): the same copy, resumed
        assert_eq!(claude_install(&to, &n, &castle), Ok(id.to_string()));
        // a copy there that went on without this one: left as it is, and the chat is handed over as text instead
        fs::write(dir.join(format!("{id}.jsonl")), format!("{line}{line}{line}")).unwrap();
        assert!(claude_install(&to, &n, &castle).is_err());
        assert_eq!(fs::read(dir.join(format!("{id}.jsonl"))).unwrap(), format!("{line}{line}{line}").as_bytes());
        // never a file outside the conversation's own
        let odd = Native { files: vec![n.files[1].clone(), File { path: "other.jsonl".into(), data: vec![] }], ..n.clone() };
        assert!(claude_install(&to, &odd, &castle).is_err());
        // a transcript that is not this conversation's is not sent
        write(&from.join("projects/-x/0b1c2d3e-0000-4000-8000-000000000002.jsonl"), b"{\"sessionId\":\"another\"}\n");
        assert!(claude_export(&from, "0b1c2d3e-0000-4000-8000-000000000002").is_none());
    }

    #[test]
    fn a_codex_conversation_says_the_folder_it_works_in_now() {
        let (from, to) = (fresh("codex-from"), fresh("codex-to"));
        let id = "019a0000-0000-7000-8000-00000000c0de";
        let rel = format!("sessions/2026/11/30/rollout-2026-11-30T10-00-00-{id}.jsonl");
        let head = json!({"timestamp": "t", "type": "session_meta", "payload": {"id": id, "cwd": "/Users/a/castle", "dynamic_tools": [1], "runtime_workspace_roots": ["/Users/a/castle", r"C:\other"]}});
        write(&from.join(&rel), format!("{head}\n{{\"type\":\"response_item\"}}\n").as_bytes());
        let files = codex_export(&from, id).expect("found");
        assert_eq!(files[0].path, rel);
        let n = Native { ai: "chatgpt".into(), session: id.into(), files };
        assert_eq!(codex_install(&to, &n, "/home/user/Fridae Studios/castle"), Ok(id.to_string()));
        let text = fs::read_to_string(to.join(&rel)).unwrap();
        let (first, rest) = text.split_once('\n').unwrap();
        let first: Value = serde_json::from_str(first).unwrap();
        assert_eq!(first["payload"]["cwd"], "/home/user/Fridae Studios/castle");
        assert_eq!(first["payload"]["runtime_workspace_roots"], json!(["/home/user/Fridae Studios/castle"]), "the old folder is the new one; another system's root goes");
        assert!(first["payload"].get("dynamic_tools").is_none());
        assert_eq!(rest, "{\"type\":\"response_item\"}\n", "the conversation itself as it was");
        assert_eq!(codex_install(&to, &n, "/home/user/Fridae Studios/castle"), Ok(id.to_string()), "the same copy again");
        assert!(codex_install(&to, &n, "/elsewhere").is_err(), "another copy is there: left as it is");
        // a fork reads its parents' files too: not carried
        let fork = format!("sessions/2026/11/30/rollout-2026-11-30T11-00-00-{id}f.jsonl");
        write(&from.join(&fork), format!("{}\n", json!({"type": "session_meta", "payload": {"id": format!("{id}f"), "history_base": {"thread_id": id}}})).as_bytes());
        assert!(codex_export(&from, &format!("{id}f")).is_none());
        // Windows to a Mac: the folder maps, another computer's roots of the same kind stay
        let roots = moved_roots(&[json!(r"C:\Games\Castle\"), json!("/opt/shared"), json!(r"D:\x")], Some(r"c:/games/castle"), "/Users/a/castle");
        assert_eq!(roots, ["/Users/a/castle", "/opt/shared"]);
        assert_eq!(moved_roots(&[json!(r"D:\x")], Some("/a"), "/b"), ["/b"], "never no workspace at all");
        assert!(moved_roots(&[], Some("/a"), "/b").is_empty());
    }

    #[test]
    fn a_codex_conversation_is_found_among_more_than_four_hundred() {
        let (from, to) = (fresh("codex-many-from"), fresh("codex-many-to"));
        for i in 0..(MOST_FILES + 20) {
            write(&from.join(format!("sessions/2026/11/{:02}/rollout-x-{i:05}.jsonl", i % 28 + 1)), b"{}\n");
        }
        let id = "019a0000-0000-7000-8000-00000000beef";
        let rel = format!("sessions/2026/11/30/rollout-2026-11-30T10-00-00-{id}.jsonl");
        write(&from.join(&rel), format!("{}\n", json!({"type": "session_meta", "payload": {"id": id, "cwd": "/a"}})).as_bytes());
        let files = codex_export(&from, id).expect("found among many");
        let n = Native { ai: "chatgpt".into(), session: id.into(), files };
        // and the copy already here is still found, so another copy is never put beside it
        for i in 0..(MOST_FILES + 20) {
            write(&to.join(format!("sessions/2026/10/{:02}/rollout-y-{i:05}.jsonl", i % 28 + 1)), b"{}\n");
        }
        write(&to.join(format!("sessions/2026/12/01/rollout-2026-12-01T00-00-00-{id}.jsonl")), b"{\"other\":1}\n");
        assert!(codex_install(&to, &n, "/b").is_err(), "the other copy here is seen");
    }

    #[test]
    fn a_cursor_conversation_goes_to_the_workspace_of_the_chat_here() {
        let (from, to) = (fresh("cursor-from"), fresh("cursor-to"));
        let id = "4fccfbfe-4da2-4a41-96e8-42935c7f1e82";
        let old = from.join("chats").join(md5_hex(b"/Users/a/work/cursor/chats/c1-1")).join(id);
        write(&old.join("meta.json"), br#"{"cwd":"/Users/a/work/cursor/chats/c1-1","hasConversation":true,"schemaVersion":1}"#);
        write(&old.join("store.db"), b"SQLite format 3\0...");
        write(&old.join("store.db-shm"), b"shm");
        let files = cursor_export(&from, id).expect("found");
        assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["chat/meta.json", "chat/store.db"], "not the shared-memory file");
        let n = Native { ai: "cursor".into(), session: id.into(), files };
        let ws = "/home/user/work/cursor/chats/c1-1";
        assert_eq!(cursor_install(&to, &n, ws), Ok(id.to_string()));
        let dir = to.join("chats").join(md5_hex(ws.as_bytes())).join(id);
        assert_eq!(fs::read(dir.join("store.db")).unwrap(), b"SQLite format 3\0...");
        let meta: Value = serde_json::from_slice(&fs::read(dir.join("meta.json")).unwrap()).unwrap();
        assert_eq!((meta["cwd"].as_str(), meta["hasConversation"].as_bool()), (Some(ws), Some(true)));
        assert_eq!(cursor_install(&to, &n, ws), Ok(id.to_string()), "the same again");
        fs::write(dir.join("store.db"), b"went on here").unwrap();
        assert!(cursor_install(&to, &n, ws).is_err());
        // a kept process's session
        let acp = from.join("acp-sessions").join("s-acp");
        write(&acp.join("store.db"), b"db");
        let files = cursor_export(&from, "s-acp").unwrap();
        assert_eq!(files[0].path, "acp/store.db");
        assert_eq!(cursor_install(&to, &Native { ai: "cursor".into(), session: "s-acp".into(), files }, ws), Ok("s-acp".into()));
        assert!(to.join("acp-sessions/s-acp/store.db").is_file());
        assert!(cursor_export(&from, "nothing").is_none());
    }

    #[test]
    fn an_opencode_conversation_is_imported_for_the_folder_here() {
        let id = "ses_01";
        let conv = json!({"info": {"id": id, "title": "Castle"}, "messages": [{"id": "m1"}]});
        let n = Native { ai: "opencode".into(), session: id.into(), files: vec![File { path: "session.json".into(), data: serde_json::to_vec(&conv).unwrap() }] };
        let sent = std::cell::RefCell::new(Value::Null);
        let ok = |b: &Value| {
            *sent.borrow_mut() = b.clone();
            Ok((200, json!({"data": {"id": id}})))
        };
        assert_eq!(opencode_install_with(&n, Path::new("/home/user/castle"), &ok, &|_| None), Ok(id.to_string()));
        assert_eq!(sent.borrow()["location"]["directory"], "/home/user/castle");
        assert_eq!(sent.borrow()["messages"], conv["messages"]);
        // already there: resumed only when it is the same conversation
        let exists = |_: &Value| Ok((409, Value::Null));
        assert_eq!(opencode_install_with(&n, Path::new("/x"), &exists, &|_| Some(conv.clone())), Ok(id.to_string()));
        let diverged = json!({"info": {"id": id}, "messages": [{"id": "m1"}, {"id": "m2"}]});
        assert!(opencode_install_with(&n, Path::new("/x"), &exists, &|_| Some(diverged.clone())).is_err());
        assert!(opencode_install_with(&n, Path::new("/x"), &|_| Ok((500, json!("boom"))), &|_| None).is_err());
        assert!(opencode_install_with(&n, Path::new("/x"), &|_| Err("no server".into()), &|_| None).is_err());
        let other = Native { session: "ses_02".into(), ..n.clone() };
        assert!(opencode_install_with(&other, Path::new("/x"), &ok, &|_| None).is_err(), "not the conversation it says");
    }

    #[test]
    fn what_is_not_carried_says_so() {
        assert!(export("gemini", "abc", None).is_none());
        assert!(export("claude", "../x", None).is_none());
        assert!(export("opencode", "ses_1", None).is_none(), "no server in tests");
        let n = Native { ai: "gemini".into(), session: "abc".into(), files: vec![File { path: "a.db".into(), data: vec![1] }] };
        assert!(install(&n, None, Path::new("/x")).is_err());
    }
}
