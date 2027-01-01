//! Programs that can be a Bot (`cli`): the public list of those that speak the Agent Client Protocol, kept by its makers, and
//! how one of them gets onto this computer. Each comes in the version the list names: as an archive that is checked against the
//! list's own sum, or by `npx` or `uvx`, which fetch it the first time it starts.

use std::io::copy;

use super::cli::Program;
use crate::prelude::*;

const LIST: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
const FILE: &str = "cli-list.json";
const FRESH: Duration = secs(6 * 3600);
/// The largest archive that is fetched, in bytes.
const MOST: u64 = 800 << 20;
/// What the user has here anyway, as an AI of its own.
const OWN: [&str; 6] = ["claude-acp", "codex-acp", "cursor", "opencode", "opencode-v2", "antigravity-acp"];

static KEPT: Mutex<Option<(Instant, Value)>> = Mutex::new(None);

fn file() -> PathBuf { paths::private_dir().join(FILE) }
/// The list: as it was fetched last when that is not long ago, or it cannot be fetched now.
fn list() -> Result<Value> {
    if let Some((_, v)) = lock(&KEPT).as_ref().filter(|(at, _)| at.elapsed() < FRESH) { return Ok(v.clone()); }
    let got = if cfg!(test) { None } else { rc::http_client(20).max_redirects(2).build().new_agent().get(LIST).call().ok().and_then(|r| serde_json::from_reader::<_, Value>(r.into_body().into_reader().take(8 << 20)).ok()) }.filter(|v| v["agents"].is_array());
    if let Some(v) = &got { let _ = crate::task_queue::write_private_json_700(&file(), v); }
    let v = got.or_else(|| read_json(file()).filter(|v| v["agents"].is_array())).ok_or("The list of programs could not be fetched. Check the internet connection and try again.")?;
    *lock(&KEPT) = Some((Instant::now(), v.clone()));
    Ok(v)
}
#[cfg(test)]
pub(super) fn set_for_test(v: Value) { *lock(&KEPT) = Some((Instant::now(), v)); }

fn system() -> String { format!("{}-{}", match env::consts::OS { "macos" => "darwin", o => o }, env::consts::ARCH) }
/// How one of them gets here, on this kind of computer.
enum Way<'a> { Archive(&'a Value), Npx(&'a Value), Uvx(&'a Value) }
fn way(a: &Value) -> Option<Way<'_>> {
    let d = &a["distribution"];
    let own = &d["binary"][system().as_str()];
    if own.is_object() { Some(Way::Archive(own)) } else if d["npx"].is_object() { Some(Way::Npx(&d["npx"])) } else if d["uvx"].is_object() { Some(Way::Uvx(&d["uvx"])) } else { None }
}

/// Each program's mark, by its id: a small drawing in one colour, which the page shows in its own text's. (Kept, as they hardly
/// ever change; the page never fetches anything from elsewhere.)
static MARKS: Mutex<Option<Object>> = Mutex::new(None);
const MARKS_FILE: &str = "cli-marks.json";
const MARKS_FROM: &str = "https://cdn.agentclientprotocol.com/";
fn marks<R>(f: impl FnOnce(&mut Object) -> R) -> R { f(lock(&MARKS).get_or_insert_with(|| read_json(paths::private_dir().join(MARKS_FILE)).and_then(|v| v.as_object().cloned()).unwrap_or_default())) }
pub(super) fn mark(id: &str) -> Option<String> { marks(|m| m.get(id).and_then(Value::as_str).map(str::to_string)) }
/// A drawing and nothing else: it is only ever shown as a picture's outline, so nothing in it could run anyway.
fn is_mark(s: &str) -> bool { let s = s.trim_start(); s.len() < 32 << 10 && (s.starts_with("<svg") || s.starts_with("<?xml") && s.contains("<svg")) && !s.contains("<script") }
fn fetch_marks(v: &Value) {
    if cfg!(test) { return; }
    let missing: Vec<(String, String)> = v.items("agents").filter(|a| a.text("icon").starts_with(MARKS_FROM)).map(|a| (a.text("id").to_string(), a.text("icon").to_string())).filter(|(id, _)| mark(id).is_none()).collect();
    if missing.is_empty() { return; }
    let web = rc::http_client(6).max_redirects(2).build().new_agent();
    let got: Vec<(String, String)> = thread::scope(|s| {
        let parts: Vec<_> = missing.chunks(missing.len().div_ceil(8)).map(|part| { let web = web.clone(); s.spawn(move || part.iter().filter_map(|(id, url)| {
            let mut text = String::new();
            web.get(url).call().ok()?.into_body().into_reader().take(40 << 10).read_to_string(&mut text).ok()?;
            is_mark(&text).then(|| (id.clone(), text))
        }).collect::<Vec<_>>()) }).collect();
        parts.into_iter().filter_map(|p| p.join().ok()).flatten().collect()
    });
    let all = marks(|m| { for (id, svg) in got { m.insert(id, json!(svg)); } m.clone() });
    let _ = crate::task_queue::write_private_json_700(&paths::private_dir().join(MARKS_FILE), &all);
}

/// The list for the page. `have`: which of them are connected.
pub(super) fn offered(have: &[String]) -> Result<Value> {
    let v = list()?;
    fetch_marks(&v);
    let mut all: Vec<Value> = v.items("agents").filter(|a| !OWN.contains(&a.text("id"))).filter_map(|a| {
        let needs = match way(a)? { Way::Npx(_) if paths::which("npx").is_none() => "Node.js", Way::Uvx(_) if paths::which("uvx").is_none() => "uv", _ => "" };
        Some(json!({"id": a["id"], "name": a["name"], "about": clamp_chars(a.text("description"), 160), "by": a["authors"][0], "mark": mark(a.text("id")), "needs": needs, "have": have.iter().any(|h| h == a.text("id"))}))
    }).collect();
    all.sort_by_key(|a| a.text("name").to_lowercase());
    Ok(json!(all))
}
/// What one of them is called, and the version the list has.
pub(super) fn named(id: &str) -> Result<(String, String)> { let v = list()?; v.items("agents").find(|a| a["id"] == id).map(|a| (clamp_chars(a.text("name"), 40), a.text("version").to_string())).ok_or_else(|| "That program is not on the list any more.".into()) }

pub(super) fn dir() -> PathBuf { crate::live::app_data_dir(&paths::home_dir(), env::var_os("XDG_DATA_HOME"), "bot-programs") }

/// `uv` (astral.sh), which starts a Python program with its libraries: the user's own, or one fetched from its releases and
/// checked against the sum that GitHub gives.
pub(super) fn uv() -> Result<PathBuf> {
    if let Some(p) = paths::which("uv") { return Ok(p); }
    let exe = if cfg!(windows) { "uv.exe" } else { "uv" };
    let own = paths::private_dir().join("tools").join(exe);
    if own.is_file() { return Ok(own); }
    let of = match (env::consts::OS, env::consts::ARCH) { ("linux", a) => format!("uv-{a}-unknown-linux-gnu"), ("macos", a) => format!("uv-{a}-apple-darwin"), (_, a) => format!("uv-{a}-pc-windows-msvc") };
    let (name, inside) = if cfg!(windows) { (format!("{of}.zip"), PathBuf::from(exe)) } else { (format!("{of}.tar.gz"), Path::new(&of).join(exe)) };
    let got = rc::http_client(30).build().new_agent().get("https://api.github.com/repos/astral-sh/uv/releases/latest").header("User-Agent", "fridae").call().map_err(|e| format!("uv, which this needs, could not be fetched: {e}"))?;
    let release: Value = serde_json::from_reader(got.into_body().into_reader()).str_err()?;
    let file = release.items("assets").find(|a| a["name"] == name.as_str()).ok_or("uv, which this needs, has no file for this computer.")?;
    let sum = file.text("digest").strip_prefix("sha256:").filter(|d| d.len() == 64).ok_or("uv's release names no checksum, so it was not fetched.")?;
    let from = unpacked(&json!({"cmd": inside.shown(), "archive": file["browser_download_url"], "sha256": sum}), &paths::private_dir().join("tools").join("uv-files"))?;
    fs::copy(&from, &own).str_err()?;
    #[cfg(unix)]
    paths::set_mode(&own, 0o700);
    let _ = fs::remove_dir_all(paths::private_dir().join("tools").join("uv-files"));
    Ok(own)
}

/// What was fetched for one goes when the user disconnects it. (Its own settings and sign-in are its own, and stay.)
pub(super) fn drop_files(id: &str) { if !id.is_empty() && id.is_plain("-_.") && !id.starts_with('.') { let _ = fs::remove_dir_all(dir().join(id)); } }

/// The other versions of one go, once it is settled that this is the one in use.
pub(super) fn tidy(p: &Program) {
    let Some(exe) = p.run.first().map(Path::new).filter(|e| !p.id.is_empty() && e.starts_with(dir().join(&p.id))) else { return };
    for e in fs::read_dir(dir().join(&p.id)).into_iter().flatten().flatten().filter(|e| !exe.starts_with(e.path())) { let _ = fs::remove_dir_all(e.path()); }
}

/// Gets one of them here, and says how it is started.
pub(super) fn fetch(id: &str) -> Result<Program> {
    let v = list()?;
    let a = v.items("agents").find(|a| a["id"] == id).ok_or("That program is not on the list any more.")?;
    let (version, words) = (a.text("version").to_string(), |v: &Value| v["args"].as_array().into_iter().flatten().filter_map(Value::as_str).owned().collect::<Vec<String>>());
    let of = |v: &Value, first: Vec<String>| Program { id: id.into(), version: version.clone(), run: [first, words(v)].concat(), env: v["env"].as_object().into_iter().flatten().filter_map(|(k, x)| Some((k.clone(), x.as_str()?.to_string()))).collect(), ..Default::default() };
    let found = |exe: &str, what: &str| paths::which(exe).map(|p| p.shown()).ok_or_else(|| format!("It needs {what} on this computer. Install that first, then try again."));
    match way(a).ok_or("There is none for this kind of computer.")? {
        Way::Npx(v) => Ok(of(v, vec![found("npx", "Node.js")?, "-y".into(), v.text("package").into()])),
        Way::Uvx(v) => Ok(of(v, vec![found("uvx", "uv (docs.astral.sh/uv)")?, v.text("package").into()])),
        Way::Archive(v) => {
            if !id.is_plain("-_.") || !version.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c)) || version.starts_with('.') || id.starts_with('.') { bail!("The list has it in a way fridae cannot read."); }
            let here = dir().join(id).join(&version);
            Ok(of(v, vec![unpacked(v, &here)?.shown()]))
        }
    }
}

/// The program out of its archive, in `here`.
pub(crate) fn unpacked(v: &Value, here: &Path) -> Result<PathBuf> {
    let inside = Path::new(v.text("cmd").trim_start_matches("./"));
    if inside.as_os_str().is_empty() || !inside.components().all(|c| matches!(c, std::path::Component::Normal(_))) { bail!("The list has it in a way fridae cannot read."); }
    if here.join(inside).is_file() { return Ok(here.join(inside)); }
    let part = here.with_extension("part");
    let _ = fs::remove_dir_all(&part);
    fs::create_dir_all(&part).context("Its folder could not be made")?;
    let done = (|| {
        let file = part.join("download");
        download(v.text("archive"), &file)?;
        if let Some(want) = v.str("sha256").nonempty() && !paths::sha256_file(&file).str_err()?.eq_ignore_ascii_case(want) { bail!("What was downloaded is not what the list says it should be, so it was not used."); }
        let out = part.join("out");
        fs::create_dir_all(&out).str_err()?;
        unpack(&file, &out, inside)?;
        let exe = out.join(inside);
        // (nothing in an archive may lead out of its folder)
        if !paths::real_as_far_as_exists(&exe).starts_with(paths::real_as_far_as_exists(&out)) || !exe.is_file() { bail!("The program was not in what was downloaded."); }
        #[cfg(unix)]
        paths::set_mode(&exe, 0o755);
        let _ = fs::remove_dir_all(here);
        fs::rename(&out, here).context("It could not be put in its place")
    })();
    let _ = fs::remove_dir_all(&part);
    done.map(|()| here.join(inside))
}

fn download(url: &str, to: &Path) -> Result {
    if !url.starts_with("https://") { bail!("The list has it in a way fridae cannot read."); }
    let r = rc::http_client(900).max_redirects(6).build().new_agent().get(url).call().map_err(|_| "It could not be downloaded. Check the internet connection and try again.")?;
    let mut f = fs::File::create(to).str_err()?;
    let n = copy(&mut r.into_body().into_reader().take(MOST + 1), &mut f).context("It could not be downloaded")?;
    if n > MOST { bail!("It is too large to download."); }
    Ok(())
}

/// By what the file itself says it is: a link's ending says nothing for some.
fn unpack(file: &Path, out: &Path, inside: &Path) -> Result {
    let mut head = [0u8; 4];
    let n = fs::File::open(file).and_then(|mut f| f.read(&mut head)).str_err()?;
    match &head[..n] {
        [b'P', b'K', ..] => {
            let mut z = zip::ZipArchive::new(fs::File::open(file).str_err()?).map_err(|e| format!("It could not be unpacked: {e}"))?;
            for i in 0..z.len() {
                let mut e = z.by_index(i).map_err(|e| format!("It could not be unpacked: {e}"))?;
                let Some(to) = e.enclosed_name().map(|p| out.join(p)) else { continue };
                if e.is_dir() { fs::create_dir_all(&to).str_err()?; continue; }
                if let Some(up) = to.parent() { fs::create_dir_all(up).str_err()?; }
                copy(&mut e, &mut fs::File::create(&to).str_err()?).context("It could not be unpacked")?;
                #[cfg(unix)]
                if e.unix_mode().is_some_and(|m| m & 0o111 != 0) { paths::set_mode(&to, 0o755); }
            }
            Ok(())
        }
        [0x1f, 0x8b, ..] | [b'B', b'Z', b'h', _] | [0xfd, b'7', b'z', b'X'] => {
            let mut cmd = Command::new("tar");
            cmd.arg("-xf").arg(file).arg("-C").arg(out);
            match crate::live::run_captured(&mut cmd, secs(300), false) { Some((_, true)) => Ok(()), _ => bail!("It could not be unpacked. That needs the program tar on this computer.") }
        }
        // the program itself
        _ => { let to = out.join(inside); if let Some(up) = to.parent() { fs::create_dir_all(up).str_err()?; } fs::rename(file, to).str_err() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(more: Value) -> Value { json!({"agents": [{"id": "goose", "name": "goose", "version": "1.0", "description": "An agent", "authors": ["Block"], "distribution": more}, {"id": "claude-acp", "name": "Claude", "version": "1", "distribution": {"npx": {"package": "x@1"}}}]}) }

    #[test]
    #[cfg(unix)]
    fn a_program_comes_out_of_its_archive_and_only_out_of_it() {
        let d = paths::test_dir("shelf").join(paths::random_hex(4));
        let src = d.join("src");
        fs::create_dir_all(src.join("bin")).unwrap();
        fs::write(src.join("bin/tool"), "#!/bin/sh\necho hi\n").unwrap();
        for (name, args) in [("a.tar.gz", "-czf"), ("a.tar.bz2", "-cjf")] {
            let file = d.join(name);
            if !Command::new("tar").arg(args).arg(&file).arg("-C").arg(&src).arg("bin").status().unwrap().success() { continue; }
            let out = d.join(format!("out-{name}"));
            fs::create_dir_all(&out).unwrap();
            unpack(&file, &out, Path::new("bin/tool")).unwrap();
            assert_eq!(fs::read_to_string(out.join("bin/tool")).unwrap(), "#!/bin/sh\necho hi\n", "{name}");
        }
        // one that is the program itself
        let (raw, out) = (d.join("raw"), d.join("out-raw"));
        fs::write(&raw, "\u{7f}ELF...").unwrap();
        fs::create_dir_all(&out).unwrap();
        unpack(&raw, &out, Path::new("tool")).unwrap();
        assert!(out.join("tool").is_file());
        for cmd in ["../evil", "/bin/sh", "a/../../b", ""] { assert!(unpacked(&json!({"cmd": cmd, "archive": "https://example.com/x"}), &d.join("v")).unwrap_err().contains("cannot read"), "{cmd}"); }
        assert!(download("http://example.com/x", &d.join("x")).is_err(), "never without https");
    }

    #[test]
    fn an_update_that_does_not_work_leaves_the_version_that_does() {
        let id = format!("tidy-{}", paths::random_hex(1));
        let at = |v: &str| dir().join(&id).join(v);
        for v in ["1.0", "1.1"] { fs::create_dir_all(at(v)).unwrap(); fs::write(at(v).join("tool"), "x").unwrap(); }
        let of = |run: String| Program { id: id.clone(), run: vec![run], ..Default::default() };
        // (one that `npx` starts has no files here, and one of the user's own is never touched)
        tidy(&of("/usr/bin/npx".into()));
        tidy(&Program { run: vec!["/usr/bin/tool".into()], ..Default::default() });
        assert!(at("1.0").exists() && at("1.1").exists());
        tidy(&of(at("1.0").join("tool").shown()));
        assert!(at("1.0").join("tool").is_file() && !at("1.1").exists());
        drop_files(&id);
        assert!(!dir().join(&id).exists());
    }

    #[test]
    fn the_list_leaves_out_what_the_user_has_as_an_ai_and_what_is_not_for_this_computer() {
        let _s = crate::app_mcp::tools::testing::serial();
        set_for_test(listed(json!({"binary": {system(): {"archive": "https://example.com/g.tar.gz", "cmd": "./goose", "args": ["acp"]}}})));
        let all = offered(&["goose".into()]).unwrap();
        assert_eq!((all.as_array().unwrap().len(), &all[0]["id"], &all[0]["have"], &all[0]["needs"]), (1, &json!("goose"), &json!(true), &json!("")));
        set_for_test(listed(json!({"binary": {"plan9-mips": {"archive": "https://example.com/g", "cmd": "./goose"}}})));
        assert!(offered(&[]).unwrap().as_array().unwrap().is_empty());
        assert_eq!(fetch("goose").unwrap_err(), "There is none for this kind of computer.");
        assert!(is_mark("<svg xmlns=\"x\"><path d=\"M0 0\"/></svg>") && !is_mark("<html>") && !is_mark("<svg><script>1</script></svg>"));
        assert!(fetch("nobody").is_err());
    }
}
