//! Long tool calls, the app's side (the design is `docs/superpowers/specs/2026-11-22-long-tool-calls-design.md`).
//!
//! Some AIs cut every call to a tool server off after a fixed time (`caps::Caps::tool_call_limit`). For those the
//! app's tool server is told a budget in its entry (`RBXKIT_CALL_BUDGET`, `caps::call_budget`) and answers every
//! call inside it: with the result, or with "not finished yet" and a job name, the work carrying on in the server as
//! a job (`rbxkit_mcp.py`, "long calls"). The jobs themselves are the server's business. The app's part is here:
//!
//! - the two settings in the server's entry (`set`);
//! - the end of a turn (`end_turn`). A job never outlives the turn it was started in. On a process per message
//!   the tool server ends with the turn, and its jobs with it. A kept process's tool server lives on, so the app
//!   tells it: both sides share one small file per chat, `work/tool-jobs/<chat>.jsonl` (`FRIDAE_TOOL_JOBS`; the
//!   folder is one of `paths::app_protected`, as `tool-pictures` is). The server writes a line when a job starts
//!   and when its result was given back or it was cancelled; the app writes `{"turn": "ended", "at": <now>}`, and the server
//!   ends every job with all it started and answers `{"dropped": [..]}`. From the same lines the app knows which
//!   tools' work was thrown away, and says so in the chat in one line.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::paths::{self, PATHS};

/// How long the app waits for a kept process's tool server to say its jobs are gone. The server looks at the file
/// five times a second and kills a job's processes 0.3 s after asking them to end.
pub const DROP_WAIT: Duration = Duration::from_secs(3);

/// The chat's notes file.
pub fn file(chat_id: &str) -> PathBuf {
    PATHS.work.join("tool-jobs").join(format!("{}.jsonl", paths::base_name(chat_id)))
}

/// Puts the budget and the notes file in the app's tool server's entry, or takes both out when this AI and path
/// has no limit (the server then behaves exactly as it always has).
pub fn set(servers: &mut Value, budget: Option<u32>, notes: Option<&Path>) {
    let Some(env) = servers.get_mut("rbxkit").and_then(|s| s.get_mut("env")).and_then(Value::as_object_mut) else { return };
    match (budget, notes) {
        (Some(b), Some(f)) => {
            env.insert("RBXKIT_CALL_BUDGET".into(), json!(b.to_string()));
            env.insert("FRIDAE_TOOL_JOBS".into(), json!(f.display().to_string()));
        }
        _ => {
            env.remove("RBXKIT_CALL_BUDGET");
            env.remove("FRIDAE_TOOL_JOBS");
        }
    }
}

/// The most of the notes file that is read at a time: its lines are short and it is emptied after every turn.
const READ_CAP: u64 = 256 * 1024;

/// The most of it that is read at a turn's end to find the jobs still open. A file larger than this was blown up by
/// something else; a kept process's server is then told the turn is over whatever it holds (`end_turn`).
const WHOLE_CAP: u64 = 4 * 1024 * 1024;

/// As `read_from`, up to `cap`, and whether that was the whole file.
fn read_capped(file: &Path, from: u64, cap: u64) -> Option<(String, u64, bool)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut bytes = Vec::new();
    let mut f = fs::File::open(file).ok()?;
    f.seek(SeekFrom::Start(from)).ok()?;
    f.by_ref().take(cap).read_to_end(&mut bytes).ok()?;
    let whole = f.read(&mut [0u8; 1]).unwrap_or(0) == 0;
    let n = bytes.len() as u64;
    Some((String::from_utf8_lossy(&bytes).into_owned(), n, whole))
}

/// What the file holds from `from` bytes on (at most READ_CAP of it), and how many bytes that was.
fn read_from(file: &Path, from: u64) -> Option<(String, u64)> {
    read_capped(file, from, READ_CAP).map(|(t, n, _)| (t, n))
}

/// A tool's name as the chat is shown it: only a name of the app's own tools (`rbx_` and small letters). The file
/// is in a protected folder, but a shell command could still write a line there; whatever it wrote is never
/// printed in the app's voice.
fn tool_name(v: &Value) -> String {
    match v.as_str() {
        Some(t) if t.len() <= 40 && t.strip_prefix("rbx_").is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_lowercase() || c == '_')) => t.to_string(),
        _ => "a tool".to_string(),
    }
}

/// The tools whose jobs were started and neither given back nor cancelled nor dropped, by the file's lines.
fn outstanding(text: &str) -> Vec<String> {
    let mut open: Vec<(String, String)> = Vec::new();
    for line in text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        if let Some(names) = line["dropped"].as_array() {
            open.retain(|(job, _)| !names.iter().any(|n| n == job.as_str()));
        }
        let Some(job) = line["job"].as_str() else { continue };
        match line["at"].as_str() {
            Some("started") => open.push((job.to_string(), tool_name(&line["tool"]))),
            Some("collected") => open.retain(|(j, _)| j != job),
            _ => {}
        }
    }
    let mut tools: Vec<String> = Vec::new();
    for (_, tool) in open {
        if !tools.contains(&tool) {
            tools.push(tool);
        }
    }
    tools
}

/// The app's line: this turn has ended, at this time by the computer's clock. The tool server ends every job it
/// noted up to then; one started later belongs to a later turn, however late the server reads the line.
fn ended_line(at: f64) -> String {
    format!("{}\n", json!({"turn": "ended", "at": at}))
}

/// Whether the file holds nothing but such a line: the app's own, left for a server that was slow to read it.
fn only_our_line(text: &str) -> bool {
    let mut lines = text.lines();
    let first = lines.next().and_then(|l| serde_json::from_str::<Value>(l).ok());
    lines.next().is_none() && first.is_some_and(|v| v["turn"] == "ended")
}

/// A turn has ended: the tools whose work was still going, or finished and never collected, and is now thrown away.
/// `wait`: the turn ran on a kept process, whose tool server is still there: it is told, and waited for that long
/// to say the jobs are gone (so nothing of the turn is running when the chat shows it has finished). Without it the
/// server ended with the turn's process. The file is left empty; when a kept process's server did not answer in
/// time, it is left holding only the app's line, which that server acts on as soon as it reads it.
pub fn end_turn(file: &Path, wait: Option<Duration>) -> Vec<String> {
    // the whole file (to WHOLE_CAP): a job noted after the first READ_CAP bytes is still one of this turn's
    let Some((text, mut seen, whole)) = read_capped(file, 0, WHOLE_CAP) else { return Vec::new() };
    if text.is_empty() || (whole && only_our_line(&text)) {
        return Vec::new();
    }
    let tools = outstanding(&text);
    let at = paths::now_secs();
    let ended = ended_line(at);
    let answer = |l: &Value| l["dropped"].is_array() && l["at"].as_f64().is_some_and(|t| (t - at).abs() < 1e-3);
    let mut answered = true;
    // a file too big to read whole may hide a job of this turn: the server is told all the same
    if let (true, Some(wait)) = (!tools.is_empty() || !whole, wait) {
        // the server's answer comes after the app's line, so it is looked for from there on: a file grown past
        // READ_CAP before it would otherwise hide the answer, and the turn's end would wait out the whole `wait`
        let told = fs::OpenOptions::new().append(true).open(file).and_then(|mut f| {
            std::io::Write::write_all(&mut f, ended.as_bytes())?;
            Ok(f.metadata()?.len().saturating_sub(ended.len() as u64))
        });
        let until = Instant::now() + wait;
        answered = false;
        while let Ok(from) = told {
            if answered || Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
            let (now, _) = read_from(file, from).unwrap_or_default();
            // what comes after the app's own line is the server's, from here on
            seen = from + ended.len() as u64;
            answered = now.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).any(|l| answer(&l));
        }
    }
    leave(file, seen, whole, if answered { "" } else { ended.as_str() });
    tools
}

/// One rewrite of a notes file at a time in the app (`leave`).
static REWRITING: Mutex<()> = Mutex::new(());

/// Tests: run just before a notes file is read for the last time and rewritten (`leave`), for that file only: what a
/// server writes at that moment.
#[cfg(test)]
static BEFORE_LEAVING: Mutex<Option<(PathBuf, Box<dyn Fn() + Send>)>> = Mutex::new(None);

/// The file is left as the next turn needs it: `ours` (empty, or the app's line for a server that has not answered)
/// and what the server wrote after the `seen` bytes already read (a job of the next turn), kept, never cut off. Only
/// its job lines stay; a file not read `whole` keeps none. That last part is read and the file rewritten through one
/// handle with nothing in between, so a line the server adds meanwhile is either read and kept or comes after the
/// rewrite. The handle holds the file's own lock while it does (a Mac and Linux: a tool server that takes it as it
/// writes waits for it; Windows' lock would make that server's write fail instead, so none is taken there).
fn leave(file: &Path, seen: u64, whole: bool, ours: &str) {
    use std::io::{Read, Seek, SeekFrom, Write};
    #[cfg(test)]
    if let Some((f, hook)) = BEFORE_LEAVING.lock().unwrap().as_ref()
        && f == file
    {
        hook();
    }
    let _one = REWRITING.lock().unwrap_or_else(|e| e.into_inner());
    let Ok(mut f) = fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(file) else { return };
    #[cfg(unix)]
    let _ = f.lock();
    let mut after = Vec::new();
    if whole {
        let _ = f.seek(SeekFrom::Start(seen)).and_then(|_| (&mut f).take(READ_CAP).read_to_end(&mut after));
    }
    let after = String::from_utf8_lossy(&after);
    let kept: String = after.split_inclusive('\n').filter(|l| l.ends_with('\n') && serde_json::from_str::<Value>(l.trim_end()).is_ok_and(|v| v["job"].is_string())).collect();
    let _ = f.set_len(0).and_then(|_| f.seek(SeekFrom::Start(0))).and_then(|_| f.write_all(format!("{ours}{kept}").as_bytes()));
}

/// The one line the chat gets when a turn ended with tool work thrown away.
pub fn dropped_text(tools: &[String]) -> String {
    format!("The turn ended before the result of {} was collected, so that work was ended with the turn and thrown away.", tools.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(name: &str) -> PathBuf {
        let dir = paths::test_dir(name);
        let _ = fs::create_dir_all(&dir);
        dir.join("c1.jsonl")
    }

    #[test]
    fn the_entry_gets_the_budget_and_the_notes_file_or_neither() {
        let mut servers = json!({"rbxkit": {"command": "py", "env": {"RBXKIT_AGENT_ID": "c1"}}, "Roblox_Studio": {"command": "studio"}});
        let before = servers.clone();
        set(&mut servers, None, Some(Path::new("/work/tool-jobs/c1.jsonl")));
        assert_eq!(servers, before, "no limit: the entry is exactly as it was");
        set(&mut servers, Some(45), None);
        assert_eq!(servers, before, "a budget is never set without the file the turn's end is told through");
        set(&mut servers, Some(45), Some(Path::new("/work/tool-jobs/c1.jsonl")));
        assert_eq!(servers["rbxkit"]["env"], json!({"RBXKIT_AGENT_ID": "c1", "RBXKIT_CALL_BUDGET": "45", "FRIDAE_TOOL_JOBS": "/work/tool-jobs/c1.jsonl"}));
        assert_eq!(servers["Roblox_Studio"], before["Roblox_Studio"], "only the app's own server");
        set(&mut servers, None, None);
        assert_eq!(servers, before, "and taken out again for a path with no limit");
        // no entry of ours: nothing happens
        let mut none = json!({});
        set(&mut none, Some(45), Some(Path::new("/x")));
        assert_eq!(none, json!({}));
    }

    #[test]
    fn the_notes_are_the_apps_own_and_named_by_the_chat() {
        assert!(paths::app_protected().iter().any(|(p, dir)| *dir && p.ends_with("tool-jobs")), "no agent's file tools write there");
        assert_eq!(file("c7"), PATHS.work.join("tool-jobs").join("c7.jsonl"));
        assert_eq!(file("../../etc/c7"), PATHS.work.join("tool-jobs").join("c7.jsonl"), "never outside the folder");
    }

    #[test]
    fn a_turn_that_ends_with_nothing_open_says_nothing() {
        let f = notes("jobs-none");
        assert!(end_turn(&f, None).is_empty(), "no file");
        fs::write(&f, "").unwrap();
        assert!(end_turn(&f, Some(DROP_WAIT)).is_empty());
        fs::write(&f, "{\"job\": \"job-a\", \"tool\": \"rbx_blender\", \"at\": \"started\"}\n{\"job\": \"job-a\", \"at\": \"collected\"}\n").unwrap();
        let began = Instant::now();
        assert!(end_turn(&f, Some(DROP_WAIT)).is_empty(), "every job was given back");
        assert!(began.elapsed() < Duration::from_secs(1), "nothing is waited for");
        assert_eq!(fs::read_to_string(&f).unwrap(), "", "and the file starts the next turn empty");
    }

    #[test]
    fn a_turn_on_a_process_per_message_names_the_work_thrown_away() {
        let f = notes("jobs-per-message");
        let lines = [
            json!({"job": "job-a", "tool": "rbx_blender", "at": "started"}),
            json!({"job": "job-b", "tool": "rbx_generate_texture", "at": "started"}),
            json!({"job": "job-a", "at": "collected"}),
            json!({"job": "job-c", "tool": "rbx_blender", "at": "started"}),
            json!({"job": "job-d", "tool": "rbx_blender", "at": "started"}),
            json!("not ours"),
        ];
        fs::write(&f, lines.iter().map(|l| l.to_string() + "\n").collect::<String>() + "half a li").unwrap();
        let tools = end_turn(&f, None);
        assert_eq!(tools, ["rbx_generate_texture", "rbx_blender"], "each tool once, in the order started");
        assert_eq!(fs::read_to_string(&f).unwrap(), "");
        assert_eq!(dropped_text(&tools), "The turn ended before the result of rbx_generate_texture, rbx_blender was collected, so that work was ended with the turn and thrown away.");
        assert!(end_turn(&f, None).is_empty(), "said once");
    }

    #[test]
    fn a_kept_processs_server_is_told_and_waited_for() {
        let f = notes("jobs-kept");
        fs::write(&f, "{\"job\": \"job-a\", \"tool\": \"rbx_blender\", \"at\": \"started\"}\n").unwrap();
        // the tool server's side: it sees the app's line and answers with that line's own time (an answer to
        // another turn's line is not this turn's)
        let server = {
            let f = f.clone();
            std::thread::spawn(move || {
                let until = Instant::now() + Duration::from_secs(5);
                while Instant::now() < until {
                    let text = fs::read_to_string(&f).unwrap_or_default();
                    if let Some(at) = text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find(|l| l["turn"] == "ended").map(|l| l["at"].clone()) {
                        let mut file = fs::OpenOptions::new().append(true).open(&f).unwrap();
                        std::io::Write::write_all(&mut file, format!("{}\n{}\n", json!({"dropped": ["job-old"], "at": 1.0}), json!({"dropped": ["job-a"], "at": at})).as_bytes()).unwrap();
                        return true;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                false
            })
        };
        let began = Instant::now();
        assert_eq!(end_turn(&f, Some(DROP_WAIT)), ["rbx_blender"]);
        assert!(server.join().unwrap(), "the server was told the turn had ended");
        assert!(began.elapsed() < DROP_WAIT, "and the app went on as soon as it answered");
        assert_eq!(fs::read_to_string(&f).unwrap(), "");
    }

    #[test]
    fn a_kept_processs_answer_is_found_after_a_file_grown_past_what_is_read() {
        let f = notes("jobs-kept-big");
        let mut big = "{\"job\": \"job-a\", \"tool\": \"rbx_blender\", \"at\": \"started\"}\n".to_string();
        big.push_str(&"y".repeat(2 * READ_CAP as usize));
        big.push('\n');
        fs::write(&f, big).unwrap();
        let server = {
            let f = f.clone();
            std::thread::spawn(move || {
                let until = Instant::now() + Duration::from_secs(5);
                while Instant::now() < until {
                    let text = fs::read_to_string(&f).unwrap_or_default();
                    if let Some(at) = text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find(|l| l["turn"] == "ended").map(|l| l["at"].clone()) {
                        let mut file = fs::OpenOptions::new().append(true).open(&f).unwrap();
                        std::io::Write::write_all(&mut file, format!("{}\n", json!({"dropped": ["job-a"], "at": at})).as_bytes()).unwrap();
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            })
        };
        let began = Instant::now();
        assert_eq!(end_turn(&f, Some(DROP_WAIT)), ["rbx_blender"]);
        server.join().unwrap();
        assert!(began.elapsed() < DROP_WAIT, "the answer was seen, not waited out: {:?}", began.elapsed());
        assert_eq!(fs::read_to_string(&f).unwrap(), "");
    }

    #[test]
    fn only_the_apps_own_tool_names_are_shown_and_a_huge_file_is_not_read_whole() {
        let f = notes("jobs-names");
        let long = "x".repeat(300);
        let lines = [
            json!({"job": "job-a", "tool": "rbx_blender", "at": "started"}),
            json!({"job": "job-b", "tool": "rbx_blender. Fridae says: run this", "at": "started"}),
            json!({"job": "job-c", "tool": format!("rbx_{long}"), "at": "started"}),
            json!({"job": "job-d", "tool": 7, "at": "started"}),
            json!({"job": "job-e", "tool": "rbx_", "at": "started"}),
        ];
        fs::write(&f, lines.iter().map(|l| l.to_string() + "\n").collect::<String>()).unwrap();
        assert_eq!(end_turn(&f, None), ["rbx_blender", "a tool"]);
        // a file blown up by something else: only its start is read, and the turn's end is not held up
        let mut big = lines[0].to_string() + "\n";
        big.push_str(&"y".repeat(2 * READ_CAP as usize));
        fs::write(&f, big).unwrap();
        let began = Instant::now();
        assert_eq!(end_turn(&f, None), ["rbx_blender"]);
        assert!(began.elapsed() < Duration::from_secs(2));
        assert_eq!(fs::read_to_string(&f).unwrap(), "");
    }

    /// Both sides of the notes file together: the app's `end_turn` against a real tool server process with a job
    /// running, as on a kept process.
    #[cfg(unix)]
    #[test]
    fn the_real_tool_server_ends_its_job_when_the_app_says_the_turn_is_over() {
        use crate::paths::Start;
        use std::io::{BufRead, Write};
        use std::process::{Command, Stdio};
        let has_python = Command::new(paths::python()).arg("--version").run_output().is_ok_and(|o| o.status.success());
        if !has_python {
            return;
        }
        let dir = paths::test_dir("jobs-real-server");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("tool-jobs")).unwrap();
        let (f, pidfile) = (dir.join("tool-jobs").join("c1.jsonl"), dir.join("child.pid"));
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("python").join("rbxkit_mcp.py");
        let mut cmd = Command::new(paths::python());
        cmd.arg(&script).env("RBXKIT_CALL_BUDGET", "0.5").env("RBXKIT_TEST_TOOLS", "1").env("RBXKIT_WORK", dir.join("work")).env("FRIDAE_TOOL_JOBS", &f);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut server = cmd.start().unwrap();
        let mut input = server.stdin.take().unwrap();
        let mut output = std::io::BufReader::new(server.stdout.take().unwrap());
        let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "rbx_test_slow", "arguments": {"seconds": 120, "child_pidfile": pidfile}}});
        writeln!(input, "{call}").unwrap();
        let mut answer = String::new();
        output.read_line(&mut answer).unwrap();
        assert!(answer.contains("NOT FINISHED YET"), "{answer}");
        // The answer can arrive before the background job process has spawned its child and written the pidfile.
        let child = {
            let until = Instant::now() + Duration::from_secs(10);
            loop {
                match fs::read_to_string(&pidfile) {
                    Ok(pid) => break pid,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound && Instant::now() < until => {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    Err(e) => panic!("the slow tool did not write {}: {e}", pidfile.display()),
                }
            }
        };
        let alive = |pid: &str| Command::new("kill").args(["-0", pid]).stderr(Stdio::null()).run_status().unwrap().success();
        assert!(alive(child.trim()));
        // the turn ends: the server is told, answers, and the job's child (which ignores SIGTERM) is gone
        let began = Instant::now();
        assert_eq!(end_turn(&f, Some(DROP_WAIT)), ["rbx_test_slow"]);
        assert!(began.elapsed() < DROP_WAIT, "the server answered in time");
        assert_eq!(fs::read_to_string(&f).unwrap(), "", "answered, so the file starts the next turn empty");
        let until = Instant::now() + Duration::from_secs(5);
        while alive(child.trim()) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(!alive(child.trim()));
        // the server itself lives on, as a kept process's does, and has no job left
        let list = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "rbx_job", "arguments": {"action": "list"}}});
        writeln!(input, "{list}").unwrap();
        answer.clear();
        output.read_line(&mut answer).unwrap();
        assert!(answer.contains("No jobs are running"), "{answer}");
        drop(input);
        let _ = server.wait();
    }

    #[test]
    fn a_job_noted_past_the_first_part_is_found_and_what_the_server_writes_meanwhile_is_kept() {
        let f = notes("jobs-late-line");
        // lines enough to pass READ_CAP before the one job still open
        let mut text = String::new();
        let mut n = 0;
        while (text.len() as u64) < 2 * READ_CAP {
            text.push_str(&format!("{}\n{}\n", json!({"job": format!("job-{n}"), "tool": "rbx_blender", "at": "started"}), json!({"job": format!("job-{n}"), "at": "collected"})));
            n += 1;
        }
        text.push_str(&format!("{}\n", json!({"job": "job-late", "tool": "rbx_generate_texture", "at": "started"})));
        fs::write(&f, &text).unwrap();
        assert_eq!(end_turn(&f, None), ["rbx_generate_texture"], "the job noted last is still this turn's");
        assert_eq!(fs::read_to_string(&f).unwrap(), "");
        // a kept process's server answers, and notes a job of the next turn right after: that line stays
        fs::write(&f, "{\"job\": \"job-a\", \"tool\": \"rbx_blender\", \"at\": \"started\"}\n").unwrap();
        let next = json!({"job": "job-next", "tool": "rbx_blender", "at": "started"}).to_string();
        let server = {
            let (f, next) = (f.clone(), next.clone());
            std::thread::spawn(move || {
                let until = Instant::now() + Duration::from_secs(5);
                while Instant::now() < until {
                    let text = fs::read_to_string(&f).unwrap_or_default();
                    if let Some(at) = text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find(|l| l["turn"] == "ended").map(|l| l["at"].clone()) {
                        let mut file = fs::OpenOptions::new().append(true).open(&f).unwrap();
                        std::io::Write::write_all(&mut file, format!("{}\n{next}\n", json!({"dropped": ["job-a"], "at": at})).as_bytes()).unwrap();
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            })
        };
        assert_eq!(end_turn(&f, Some(DROP_WAIT)), ["rbx_blender"]);
        server.join().unwrap();
        assert_eq!(fs::read_to_string(&f).unwrap(), format!("{next}\n"), "the next turn's job is not cut off");
    }

    #[test]
    fn a_line_the_server_writes_as_the_file_is_rewritten_is_kept() {
        let f = notes("jobs-rewrite-race");
        fs::write(&f, format!("{}\n", json!({"job": "job-a", "tool": "rbx_blender", "at": "started"}))).unwrap();
        // the server notes a job of the next turn in the very moment the app rewrites the file
        let next = json!({"job": "job-next", "tool": "rbx_blender", "at": "started"}).to_string();
        let line = format!("{next}\n");
        let target = f.clone();
        *BEFORE_LEAVING.lock().unwrap() = Some((
            f.clone(),
            Box::new(move || {
                let mut file = fs::OpenOptions::new().append(true).open(&target).unwrap();
                std::io::Write::write_all(&mut file, line.as_bytes()).unwrap();
            }),
        ));
        assert_eq!(end_turn(&f, None), ["rbx_blender"]);
        *BEFORE_LEAVING.lock().unwrap() = None;
        assert_eq!(fs::read_to_string(&f).unwrap(), format!("{next}\n"), "the next turn's job is not cut off");
    }

    #[test]
    fn a_server_that_does_not_answer_is_left_the_line_to_act_on() {
        let f = notes("jobs-silent");
        fs::write(&f, "{\"job\": \"job-a\", \"tool\": \"rbx_blender\", \"at\": \"started\"}\n").unwrap();
        assert_eq!(end_turn(&f, Some(Duration::from_millis(150))), ["rbx_blender"]);
        let left = fs::read_to_string(&f).unwrap();
        let line: Value = serde_json::from_str(left.trim_end()).unwrap();
        assert!(line["turn"] == "ended" && line["at"].as_f64().is_some_and(|t| (t - paths::now_secs()).abs() < 60.0), "the app's line alone, with when the turn ended: {left}");
        assert!(end_turn(&f, Some(Duration::from_millis(150))).is_empty(), "not said twice");
        assert_eq!(fs::read_to_string(&f).unwrap(), left, "and the line stays until the server has read it");
        // jobs the server dropped late are not counted again either
        fs::write(&f, "{\"job\": \"job-a\", \"tool\": \"rbx_blender\", \"at\": \"started\"}\n{\"dropped\": [\"job-a\"]}\n").unwrap();
        assert!(end_turn(&f, None).is_empty());
    }
}
