//! Voice messages' speech to text, on this computer: `rbx stt` (NVIDIA's Parakeet TDT 0.6B v3 run by sherpa-onnx,
//! int8 on the CPU). The model is fetched once, on the first voice message, into the app's own `stt` folder beside
//! the knowledge index; the recording never leaves the computer.
use crate::paths::{self, Start};
use crate::{agents::BUS, attach, procs, promo::EngineLine};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

const MODEL: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8";
const MODEL_FILES: [&str; 4] = ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"];
pub const MODEL_NAME: &str = "Parakeet TDT 0.6B v3";
pub const MODEL_BYTES: u64 = 487_211_443;
const TRANSCRIBE_WAIT: Duration = Duration::from_secs(180);
const MAX_AUDIO: usize = 64 * 1024 * 1024;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

/// The speech folder: the model under `models/`.
pub fn dir() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("stt");
    #[allow(unreachable_code)]
    crate::rag::dir().parent().map(Path::to_path_buf).unwrap_or_default().join("stt")
}

pub fn model_present() -> bool { model_present_in(&dir()) }

fn model_present_in(data: &Path) -> bool {
    let d = data.join("models").join(MODEL);
    MODEL_FILES.iter().all(|f| fs::metadata(d.join(f)).is_ok_and(|m| m.is_file() && m.len() > 0))
}

struct Setup {
    running: bool,
    fraction: f64,
    error: String,
    child: Option<Child>,
}

static SETUP: Mutex<Setup> = Mutex::new(Setup { running: false, fraction: 0.0, error: String::new(), child: None });

/// What is in place and how the fetch is going, for the page.
pub fn status() -> Value {
    let s = lock(&SETUP);
    // a model is only "there" once setup is over: while it unpacks, the files exist but are not whole yet
    json!({"ok": true, "model": model_present() && !s.running, "running": s.running, "fraction": s.fraction, "error": s.error, "model_name": MODEL_NAME, "model_bytes": MODEL_BYTES})
}

/// Starts fetching the model unless it is in place or on its way. Returns the status.
pub fn setup() -> Value {
    if !model_present() && begin() {
        let data = dir().display().to_string();
        let mut c = paths::cli(&["stt", "setup", "--data", &data, "--json-progress"]);
        paths::own_group(&mut c);
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        thread::spawn(move || run_setup(c));
    }
    status()
}

fn begin() -> bool {
    let mut s = lock(&SETUP);
    if s.running {
        return false;
    }
    s.running = true;
    s.fraction = 0.0;
    s.error.clear();
    true
}

fn read_all<R: Read + Send + 'static>(r: Option<R>) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut s = String::new();
        if let Some(mut r) = r {
            let _ = r.read_to_string(&mut s);
        }
        s
    })
}

fn run_setup(mut cmd: Command) {
    let mut child = match cmd.start() {
        Ok(c) => c,
        Err(e) => return finish(Err(format!("Could not run the tools: {e}"))),
    };
    let pid = child.id();
    procs::record("stt-setup", pid);
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    lock(&SETUP).child = Some(child);
    let errs = read_all(stderr);
    let (mut shown, mut done) = (-1.0, None);
    for line in stdout.map(BufReader::new).into_iter().flat_map(|r| r.lines()).map_while(Result::ok) {
        match crate::rag::setup_line(&line) {
            Some((EngineLine::Progress(_, f), _)) => {
                lock(&SETUP).fraction = f;
                if f >= 1.0 || f - shown >= 0.01 {
                    BUS.put("stt", json!({"fraction": f}));
                    shown = f;
                }
            }
            Some((EngineLine::Done(r, _), error)) => {
                done = Some((r, error));
                break;
            }
            None => {}
        }
    }
    let err_text = errs.join().unwrap_or_default();
    let child = lock(&SETUP).child.take();
    let code = child.and_then(|mut c| c.wait().ok()).and_then(|s| s.code());
    procs::forget(pid);
    finish(match done {
        Some((true, _)) if code == Some(0) && model_present() => Ok(()),
        Some((_, e)) if !e.trim().is_empty() => Err(e.trim().to_string()),
        _ => Err(match crate::promo::error_tail(&err_text) {
            why if !why.is_empty() => why,
            _ => "The speech model could not be fetched. Check the internet connection and try again.".into(),
        }),
    });
}

fn finish(end: Result<(), String>) {
    {
        let mut s = lock(&SETUP);
        s.running = false;
        s.child = None;
        s.error = end.clone().err().unwrap_or_default();
        if end.is_ok() {
            s.fraction = 1.0;
        }
    }
    match end {
        Ok(()) => BUS.put("stt", json!({"done": true})),
        Err(e) => BUS.put("stt", json!({"failed": true, "error": e})),
    }
}

/// Runs the tools and reads the one JSON object they print; their own `error` becomes the Err.
fn run_json(mut cmd: Command, limit: Duration) -> Result<Value, String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    paths::own_group(&mut cmd);
    let mut child = cmd.start().map_err(|e| format!("Could not run the tools: {e}"))?;
    let (out, err) = (read_all(child.stdout.take()), read_all(child.stderr.take()));
    let until = Instant::now() + limit;
    let code = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s.code(),
            Ok(None) if Instant::now() < until => thread::sleep(Duration::from_millis(50)),
            _ => {
                paths::end_trees(&[child.id()]);
                let _ = child.wait();
                return Err("The speech tools took too long to answer.".into());
            }
        }
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    match out.trim().lines().last().and_then(|l| serde_json::from_str::<Value>(l.trim()).ok()) {
        Some(v) if v.is_object() && v["error"].as_str().is_some_and(|e| !e.is_empty()) => Err(v["error"].as_str().unwrap_or("").to_string()),
        Some(v) if v.is_object() && code == Some(0) => Ok(v),
        _ => Err(match crate::promo::error_tail(&err) {
            why if !why.is_empty() => why,
            _ => format!("The speech tools' answer could not be read (exit {}).", code.map_or_else(|| "without a code".into(), |c| c.to_string())),
        }),
    }
}

/// The words in a WAV recording sent as base64 (or a `data:` URL). When the model is not here yet it is fetched
/// first: then `downloading` is true, and the page asks again once `/api/stt` says the model is in.
pub fn transcribe(data: &str) -> Value {
    let Some(bytes) = attach::decode(data).filter(|b| b.len() <= MAX_AUDIO) else { return json!({"ok": false, "error": "The recording could not be read."}) };
    if !model_present() || lock(&SETUP).running {
        let st = setup();
        return json!({"ok": false, "downloading": true, "fraction": st["fraction"], "error": st["error"]});
    }
    let folder = paths::work("voice");
    let _ = fs::create_dir_all(&folder);
    let file = folder.join(format!("{}-{}.wav", paths::stamp(), paths::random_hex(1)));
    if fs::write(&file, &bytes).is_err() {
        return json!({"ok": false, "error": "The recording could not be saved."});
    }
    let (data_s, file_s) = (dir().display().to_string(), file.display().to_string());
    let out = run_json(paths::cli(&["stt", "transcribe", "--data", &data_s, "--file", &file_s]), TRANSCRIBE_WAIT);
    let _ = fs::remove_file(&file);
    match out {
        Ok(v) => json!({"ok": true, "text": v["text"].as_str().unwrap_or("").trim(), "seconds": v["seconds"], "took": v["took"]}),
        Err(e) => json!({"ok": false, "error": e}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_is_present_only_with_all_its_files_filled() {
        let data = paths::test_dir("stt-present");
        let _ = fs::remove_dir_all(&data);
        assert!(!model_present_in(&data), "nothing there");
        let d = data.join("models").join(MODEL);
        fs::create_dir_all(&d).unwrap();
        for f in &MODEL_FILES[..3] {
            fs::write(d.join(f), b"x").unwrap();
        }
        fs::write(d.join("tokens.txt"), b"").unwrap();
        assert!(!model_present_in(&data), "an empty file does not count");
        fs::write(d.join("tokens.txt"), b"<blk>").unwrap();
        assert!(model_present_in(&data));
    }

    #[test]
    fn a_model_still_unpacking_is_not_reported_as_ready() {
        let data = dir();
        let _ = fs::remove_dir_all(&data);
        let d = data.join("models").join(MODEL);
        fs::create_dir_all(&d).unwrap();
        for f in MODEL_FILES {
            fs::write(d.join(f), b"half").unwrap();
        }
        assert!(model_present(), "the files are there");
        lock(&SETUP).running = true;
        assert_eq!(status()["model"], json!(false), "but setup is still writing them");
        let r = transcribe("data:audio/wav;base64,UklGRg==");
        assert_eq!(r["downloading"], json!(true), "a recording waits for setup instead of reading half a model");
        lock(&SETUP).running = false;
        assert_eq!(status()["model"], json!(true));
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn a_recording_that_cannot_be_read_is_refused_before_anything_runs() {
        let v = transcribe("");
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"], "The recording could not be read.");
        assert!(v["downloading"].is_null());
    }
}
