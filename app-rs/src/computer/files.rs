//! Files between a Bot's computer and its chat: what its browser downloaded, and what a page is to be given.
use super::*;

/// The most one file may have: what a reply can offer as well (`attach`).
const MOST: u64 = 30_000_000;
const DOWNLOADS: &str = "/home/bot/Downloads";
const UPLOADS: &str = "/home/bot/Uploads";
/// How long one that was taken off a computer stays. A reply that offers it has a copy of its own.
const STAYS: Duration = secs(7 * 86_400);

fn plain(name: &str) -> Result<&str> {
    let fine = !name.is_empty() && name.len() <= 200 && !name.starts_with(['.', '-']) && !name.contains(['/', '\\']) && !name.chars().any(char::is_control);
    if fine { Ok(name) } else { Err("That is not a file's name. Give the name as it was listed.".into()) }
}

/// Whether a chat may give this file to a website: one of its own folder or one the user attached, and none that by its name
/// holds a secret. A page can ask for anything, so this is not left to the Bot.
fn may_leave(path: &Path, folder: Option<&Path>) -> Result<PathBuf> {
    const NO: &str = "Only a file of this chat's folder, or one attached to the chat, can be given to a website.";
    let whole = if path.is_absolute() { path.to_path_buf() } else { folder.ok_or(NO)?.join(path) };
    let real = whole.canonicalize().map_err(|_| "There is no such file.")?;
    let root = folder.and_then(|f| f.canonicalize().ok()).filter(|r| real.starts_with(r))
        .or_else(|| [paths::work("attachments"), paths::work("downloads")].iter().filter_map(|p| p.canonicalize().ok()).find(|r| real.starts_with(r))).ok_or(NO)?;
    let inside = real.strip_prefix(&root).map_err(|_| NO)?;
    let parts: Vec<String> = inside.components().map(|c| c.as_os_str().shown()).collect();
    if parts.iter().any(|p| p.starts_with('.')) || crate::chat_tree::looks_secret(&parts.join("/")) { bail!("That file may hold secrets, so it isn't given to a website."); }
    let meta = real.metadata().map_err(|_| "There is no such file.")?;
    if !meta.is_file() || meta.len() == 0 { bail!("There is no such file, or it is empty."); }
    if meta.len() > MOST { bail!("That file is larger than 30 MB."); }
    Ok(real)
}

impl Computer {
    /// What lies in its Downloads, the newest first.
    pub(super) fn downloads(&self) -> Vec<String> {
        let said = self.machine.exec(&["sh", "-c", "ls -1t --file-type \"$1\" | grep -v '/$' | head -50", "sh", DOWNLOADS], None, secs(10)).unwrap_or_default();
        said.lines().filter(|n| plain(n).is_ok() && !n.ends_with(".crdownload")).map(str::to_string).collect()
    }

    /// Takes a downloaded file off the computer: where it is now, and the words that offer it in a reply.
    pub(super) fn save_file(&self, name: &str) -> Result<Value> {
        use base64::Engine;
        let from = format!("{DOWNLOADS}/{}", plain(name)?);
        let size: u64 = self.machine.exec(&["stat", "-c", "%s", &from], None, secs(10)).ok().and_then(|s| s.trim().parse().ok()).ok_or_else(|| match self.downloads() {
            all if all.is_empty() => "Nothing has been downloaded on this computer.".to_string(),
            all => format!("There is no such download. There are: {}.", all.join(", ")),
        })?;
        if size > MOST { bail!("That file is larger than 30 MB."); }
        let data = self.machine.exec(&["base64", "-w0", &from], None, secs(60))?;
        let data = base64::engine::general_purpose::STANDARD.decode(data.trim()).ok().filter(|d| d.len() as u64 == size).ok_or("The file couldn't be read whole. Try again.")?;
        let all = paths::work("downloads");
        for old in fs::read_dir(&all).into_iter().flatten().flatten() {
            if old.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > STAYS)) { let _ = fs::remove_dir_all(old.path()); }
        }
        let dir = all.join(rc::random_hex(6));
        let to = dir.join(name);
        fs::create_dir_all(&dir).and_then(|()| fs::write(&to, data)).map_err(|e| format!("The file couldn't be kept: {e}"))?;
        Ok(json!({"path": to.shown(), "bytes": size, "show": format!("To offer it to the user, put this in your reply as it is: [{name}](<attachment:{}>)", to.shown())}))
    }

    /// Puts a file on the computer for a page to take, and says where it lies there. `name`: what the page sees it called.
    pub(super) fn bring_file(&self, path: &str, folder: Option<&Path>, name: Option<&str>) -> Result<String> {
        use base64::Engine;
        let real = may_leave(Path::new(path), folder)?;
        let name = name.map(str::to_string).nonempty().unwrap_or_else(|| real.file_name().map(|n| n.shown()).unwrap_or_default());
        let to = format!("{UPLOADS}/{}/{}", rc::random_hex(3), plain(&name)?);
        let data = fs::read(&real).map_err(|e| format!("The file couldn't be read: {e}"))?;
        // (name and place go in as arguments, never as words of the script)
        self.machine.exec(&["sh", "-c", "find \"$2\" -mindepth 1 -maxdepth 1 -mmin +1440 -exec rm -r {} + 2>/dev/null; mkdir -p \"$(dirname \"$1\")\" && base64 -d > \"$1\"", "sh", &to, UPLOADS],
            Some(base64::engine::general_purpose::STANDARD.encode(data)), secs(60))?;
        Ok(to)
    }
}

#[test]
fn only_the_chats_own_files_go_to_a_website() {
    let root = env::temp_dir().join(format!("fridae-may-leave-{}", rc::random_hex(4)));
    let (mine, other) = (root.join("mine"), root.join("other"));
    for d in [&mine, &other, &mine.join(".git"), &mine.join("docs")] { fs::create_dir_all(d).unwrap(); }
    for f in ["docs/a.pdf", ".env", ".git/config", "server.key", "credentials.json"] { fs::write(mine.join(f), "x").unwrap(); }
    fs::write(mine.join("empty"), "").unwrap();
    fs::write(other.join("b.pdf"), "x").unwrap();
    let ask = |p: &str| may_leave(Path::new(p), Some(&mine));
    assert_eq!(ask("docs/a.pdf").unwrap(), mine.join("docs/a.pdf").canonicalize().unwrap());
    assert!(ask(&mine.join("docs/a.pdf").shown()).is_ok());
    for no in ["../other/b.pdf", ".env", ".git/config", "server.key", "credentials.json", "empty", "docs", "none.pdf", "/etc/passwd"] { assert!(ask(no).is_err(), "{no}"); }
    #[cfg(unix)]
    { std::os::unix::fs::symlink(other.join("b.pdf"), mine.join("link.pdf")).unwrap(); assert!(ask("link.pdf").is_err(), "a link out of the folder"); }
    assert!(may_leave(Path::new("docs/a.pdf"), None).is_err());
    for bad in ["", "..", ".x", "a/b", "-rf", "a\nb"] { assert!(plain(bad).is_err(), "{bad:?}"); }
    assert!(plain("report (1).pdf").is_ok());
    fs::remove_dir_all(root).unwrap();
}
