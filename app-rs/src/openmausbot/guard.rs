//! What keeps the apps a user connected in the user's hands. Three things, and apps can only be connected while all three hold:
//!
//! - **The key is out of a Bot's sight.** The engine keeps Composio's key in a file of its settings, and a Bot's program runs as the
//!   same user. So those programs, and the commands of a routine's script, are started in a view of the files of their own, in which
//!   the files at the top of the engine's data and of fridae's private folder are not there (`hide`). It takes no root, and what is
//!   started in it has no right to undo it.
//! - **A Bot may use the apps it was given, and no others.** To the engine a Bot without a list may use all of them, also one that
//!   another Bot just made. Here no list means none.
//! - **Nothing is deleted without a yes.** The engine asks before a Bot sends, posts, shares or pays. To delete is not on its list.
//!
//! The last two are a few words in the engine's program (`CHANGES`). That program is one fixed version, so the words are where they
//! are, and when one is not, nothing is connected.
use crate::prelude::*;

/// In which file, what is there, and what belongs there.
const CHANGES: [(&str, &str, &str); 5] = [
    ("chunk-MEKZHDML.js", r#""PURCHASE","DIAL"]),CREATE_VERBS"#, r#""PURCHASE","DIAL","DELETE","DELETES","DELETION","TRASH","REMOVE","ERASE","PURGE","DESTROY","CLEAR","EMPTY","WIPE","REVOKE","UNSEND"]),CREATE_VERBS"#),
    // (by its first word "find and delete" only reads)
    ("chunk-MEKZHDML.js", "return tokens.length>0&&READ_VERBS.has(tokens[0])}", r#"return tokens.length>0&&READ_VERBS.has(tokens[0])&&!tokens.some(t=>["DELETE","REMOVE","ERASE","PURGE","DESTROY","WIPE"].includes(t))}"#),
    ("chunk-CCHSKJYS.js", "if(!scopes)return{ok:!0};for(let call", "scopes??={apps:{}};for(let call"),
    ("chunk-CCHSKJYS.js", "function isReadOnlyAction(slug,toolkit){", r#"function isReadOnlyAction(slug,toolkit){if(/_(DELETE|REMOVE|ERASE|PURGE|DESTROY|WIPE)(_|$)/i.test(slug))return!1;"#),
    ("index.js", r#"{command:"/bin/sh",args:script=>["-c",script]}"#, r#"{command:process.env.FRIDAE_SH||"/bin/sh",args:script=>["-c",script]}"#),
];
/// What lets a Bot run on an account that was picked for it (`accounts`). The engine doesn't choose such an account by itself, for a new
/// Bot, one that has none yet or as what takes over. And it can be told of one with its folders, which it has ways of its own for with
/// Claude only. It is told where its own way for Antigravity is, with what that has at hand.
const ACCOUNTS: [(&str, &str, &str); 2] = [
    ("index.js", "&&context.refusal?.(instance)===void 0&&!signedOut(instance)}", r#"&&context.refusal?.(instance)===void 0&&!signedOut(instance)&&!/^fridae-/.test(instance.instanceId)}"#),
    ("index.js", "function createAntigravityAccountRoutes(deps){return async({req,res,path:path5,method,json:json4,readBody:readBody2})=>{",
        r#"function createAntigravityAccountRoutes(deps){return async({req,res,path:path5,method,json:json4,readBody:readBody2})=>{if(method==="POST"&&path5==="/api/instances/fridae"){let b=await readBody2(req,16384),id=String(b?.instanceId);if(!/^fridae-[a-z0-9-]+$/.test(id))return json4(res,400,{error:"Not an account of fridae's."});return deps.exclusive(async()=>{let all=deps.instances();if(b.entry)all[id]=b.entry;else delete all[id];await deps.persist(id,all);return json4(res,200,{ok:!0})})??json4(res,409,{error:"provider settings are already being updated"})}"#),
];
/// The programs that Bots run on.
const PROGRAMS: [&str; 6] = ["claude", "codex", "opencode", "agy", "antigravity", "cursor-agent"];
/// Folders of the engine's that a program may need, and that have to be there before the first one is started.
const FOLDERS: [&str; 12] = ["attachments", "bots", "codex-instructions", "hook-tokens", "native", "prompt-split", "providers", "skill-state", "task-workspaces", "tool-results", "vm-homes", "workspaces"];

/// Why apps can't be connected on this server, or None.
static WHY: Mutex<Option<String>> = Mutex::new(None);
pub fn why_not() -> Option<String> { lock(&WHY).clone() }
/// Whether accounts can't be picked for Bots, because the engine is not the one that is known here.
static NO_ACCOUNTS: AtomicBool = AtomicBool::new(false);
pub(super) fn accounts_off() -> bool { NO_ACCOUNTS.load(Ordering::SeqCst) }

/// The engine's settings and its older copies of them, in which Composio's key is: no chat of fridae's may read them either.
pub fn key_files() -> Vec<PathBuf> {
    let data = super::dir().join("data");
    let mut all: Vec<PathBuf> = fs::read_dir(&data).into_iter().flatten().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("config.json")).map(|e| e.path()).collect();
    if !cfg!(windows) { all.push(data.join("config.json")); }
    all.sort();
    all.dedup();
    all
}

/// Before each start of the engine.
pub(super) fn prepare(base: &Path, program: &Path) {
    let at = program.with_file_name("dist-server");
    let accounts = change_to(&at, &ACCOUNTS, "This version of the engine can't be given accounts for its Bots.");
    if let Err(e) = &accounts { eprintln!("[openmausbot] accounts: {e}"); }
    NO_ACCOUNTS.store(accounts.is_err(), Ordering::SeqCst);
    let done = change(&at).and_then(|()| {
        for f in FOLDERS { fs::create_dir_all(base.join("data").join(f)).context("The engine's folders could not be made")?; }
        wrap(base)
    });
    if let Err(e) = &done { eprintln!("[openmausbot] connected apps: {e}"); }
    *lock(&WHY) = done.err().map(Into::into);
}
fn change(at: &Path) -> Result { change_to(at, &CHANGES, "This version of the engine can't be made to ask before a Bot deletes something.") }
fn change_to(at: &Path, changes: &[(&str, &str, &str)], no: &str) -> Result {
    for (file, was, is) in changes {
        let file = at.join(file);
        let text = fs::read_to_string(&file).context("The engine's program could not be read")?;
        match (text.matches(is).count(), text.matches(was).count()) {
            (1, _) => {}
            (0, 1) => paths::write_atomic_file(&file, text.replacen(was, is, 1).as_bytes(), false).context("The engine's program could not be changed")?,
            _ => bail!("{no}"),
        }
    }
    Ok(())
}

pub(super) fn quoted(t: &str) -> String { format!("'{}'", t.replace('\'', "'\\''")) }
/// Runs a program where the files at the top of `dirs` are not there. Their folders are, as they stand when it starts. Should any of
/// it fail, the program is not started at all.
fn hide(dirs: &[PathBuf]) -> String {
    let dirs = dirs.iter().map(|d| quoted(&d.shown())).joined(" ");
    format!(r#"#!/bin/sh
exec unshare --user --map-current-user --mount --keep-caps --propagation private /bin/sh -c '
set -e
at=$(pwd)
while [ "$1" != -- ]; do
  d=$1; shift
  [ -d "$d" ] || continue
  t=$(mktemp -d)
  mount --rbind "$d" "$t"
  mount -t tmpfs -o mode=700,size=64k fridae "$d"
  for s in "$t"/*/; do n=$(basename "$s"); [ -d "$t/$n" ] || continue; mkdir "$d/$n"; mount --rbind "$t/$n" "$d/$n"; done
  umount -l "$t"; rmdir "$t"
done
shift
cd "$at"
exec setpriv --inh-caps=-all --ambient-caps=-all --bounding-set=-all "$@"' sh {dirs} -- "$@"
"#)
}
fn put(file: &Path, text: &str) -> Result {
    paths::write_atomic_file(file, text.as_bytes(), true).context("The Bots' programs could not be prepared")?;
    #[cfg(unix)]
    paths::set_mode(file, 0o700);
    Ok(())
}
/// The programs' stand-ins, first on the engine's PATH. Where the view can't be made they start the program as it is.
fn wrap(base: &Path) -> Result {
    let bin = base.join("bin");
    fs::create_dir_all(&bin).str_err()?;
    let (hider, seen) = (bin.join("hide"), tried(&bin));
    if seen.is_ok() { put(&hider, &hide(&[paths::private_dir(), base.join("data")]))?; put(&bin.join("sh-hidden"), &format!("#!/bin/sh\nexec {} /bin/sh \"$@\"\n", quoted(&hider.shown())))?; }
    for name in PROGRAMS {
        let file = bin.join(name);
        // (the engine takes no script for agy, unless it is told of one and that is called antigravity: `accounts` tells it)
        let Some(real) = (if name == "antigravity" { paths::which("agy") } else { None }).or_else(|| paths::which(name)).filter(|r| !r.starts_with(&bin)) else { let _ = fs::remove_file(&file); continue };
        let set = if name == "opencode" { format!("if [ -z \"$FRIDAE_ACCOUNT\" ]; then\n{}fi\n", super::opencode_env(&real)) } else { String::new() };
        // (OpenCode's is always there: it is signed in elsewhere)
        if seen.is_err() && set.is_empty() { let _ = fs::remove_file(&file); continue; }
        put(&file, &format!("#!/bin/sh\n{set}exec {}{} \"$@\"\n", if seen.is_ok() { quoted(&hider.shown()) + " " } else { String::new() }, quoted(&real.shown())))?;
    }
    seen
}
/// agy for the accounts that fridae adds, where it does not see the key either. "": this system can't do that, and then there is none.
pub(super) fn agy(base: &Path) -> String { Some(base.join("bin/antigravity")).filter(|f| f.is_file()).map(|f| f.shown()).unwrap_or_default() }
/// The command that a routine's script is run with.
pub(super) fn shell(base: &Path) -> Option<PathBuf> { Some(base.join("bin/sh-hidden")).filter(|f| why_not().is_none() && f.is_file()) }
/// Whether this system lets a program have such a view: some forbid it.
fn tried(bin: &Path) -> Result {
    const NO: &str = "This server doesn't let fridae keep the sign-in out of your Bots' reach, so no apps can be connected here. It needs unprivileged user namespaces, which some systems switch off.";
    let (at, file) = (env::temp_dir().join(format!("fridae-hide-{}", paths::random_hex(6))), bin.join("hide-try"));
    fs::create_dir_all(at.join("in")).str_err()?;
    fs::write(at.join("key"), "x").str_err()?;
    put(&file, &hide(std::slice::from_ref(&at)))?;
    let mut cmd = Command::new(&file);
    cmd.args(["/bin/sh", "-c", "test ! -e \"$1/key\" && test -d \"$1/in\" && ! umount \"$1\" 2>/dev/null && echo hidden", "sh"]).arg(&at).stdin(Stdio::null());
    let ok = cmd.run_output().is_ok_and(|o| o.status.success() && o.stdout.starts_with(b"hidden"));
    let _ = (fs::remove_dir_all(&at), fs::remove_file(&file));
    if ok { Ok(()) } else { Err(NO.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn place() -> PathBuf { let d = env::temp_dir().join(format!("fridae-guard-{}", paths::random_hex(4))); fs::create_dir_all(&d).unwrap(); d }

    #[test]
    fn the_engine_is_changed_once_and_only_where_it_is_known() {
        let d = place();
        let all = |f: fn(&(&str, &str, &str)) -> String| for name in ["chunk-MEKZHDML.js", "chunk-CCHSKJYS.js", "index.js"] { fs::write(d.join(name), CHANGES.iter().filter(|c| c.0 == name).map(f).joined(";\n")).unwrap(); };
        all(|c| format!("a({})", c.1));
        change(&d).unwrap();
        let after = |name: &str| fs::read_to_string(d.join(name)).unwrap();
        for (file, _, is) in CHANGES { assert_eq!(after(file).matches(is).count(), 1, "{is}"); }
        fs::write(d.join("index.js"), after("index.js") + &format!("function f(){{return a{};{}}}}}", ACCOUNTS[0].1, ACCOUNTS[1].1)).unwrap();
        for _ in 0..2 { change_to(&d, &ACCOUNTS, "no").unwrap(); change(&d).unwrap(); }
        assert!(ACCOUNTS.iter().all(|c| after("index.js").matches(c.2).count() == 1) && after("index.js").matches(CHANGES[4].2).count() == 1, "the two don't get in each other's way");
        assert!(change_to(&d, &[("index.js", "not there", "nor this")], "no").unwrap_err().contains("no"));
        let first = after("index.js");
        change(&d).unwrap();
        assert_eq!(first, after("index.js"), "a second start changes nothing");
        // another version, or the words twice
        fs::write(d.join("index.js"), "nothing of it").unwrap();
        assert!(change(&d).is_err());
        fs::write(d.join("index.js"), format!("{0} {0}", CHANGES[4].1)).unwrap();
        assert!(change(&d).is_err());
        let _ = fs::remove_dir_all(&d);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_sees_the_folders_and_none_of_the_files_above_them() {
        let d = place();
        if tried(&d).is_err() { let _ = fs::remove_dir_all(&d); return; }   // (not on every system, and then nothing is connected)
        let data = d.join("it's data");
        fs::create_dir_all(data.join("ws/b1")).unwrap();
        fs::write(data.join("config.json"), "uak_key").unwrap();
        fs::write(data.join("ws/b1/note"), "mine").unwrap();
        put(&d.join("hide"), &hide(&[data.clone(), d.join("not there")])).unwrap();
        let out = Command::new(d.join("hide")).args(["/bin/sh", "-c", "cat note; echo new > made; cat ../../config.json \"$1/config.json\" /proc/self/cwd/../../config.json; umount \"$1\"; grep CapEff /proc/self/status", "sh"]).arg(&data).current_dir(data.join("ws/b1")).run_output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(said.starts_with("mine") && !said.contains("uak_key") && said.contains("0000000000000000"), "{said}");
        assert!(fs::read_to_string(data.join("ws/b1/made")).unwrap() == "new\n" && data.join("config.json").is_file(), "what it writes stays, and nothing is gone for the others");
        let _ = fs::remove_dir_all(&d);
    }
}
