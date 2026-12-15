//! Voice messages' speech to text, on this computer: `rbx stt` (NVIDIA's Parakeet TDT 0.6B v3 run by sherpa-onnx,
//! int8 on the CPU). The model is fetched once, on the first voice message, into the app's own `stt` folder beside
//! the knowledge index; the recording never leaves the computer.
use crate::paths::{self, Start};
use crate::{agents::BUS, attach, procs, promo::EngineLine};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Mutex, MutexGuard, mpsc},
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
    let cfg = crate::skydive::settings();
    // a model is only "there" once setup is over: while it unpacks, the files exist but are not whole yet
    json!({
        "ok": true,
        "model": model_present() && !s.running,
        "running": s.running,
        "fraction": s.fraction,
        "error": s.error,
        "model_name": MODEL_NAME,
        "model_bytes": MODEL_BYTES,
        "adaptive_vad": cfg.stt_adaptive_vad,
        "clean_tags": cfg.stt_clean_tags,
        "language": cfg.stt_language,
        "whisper_url": cfg.stt_whisper_url,
    })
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
    let st = status();
    // Start loading on the microphone click, before the first chunk arrives.
    if st["model"] == true && let Ok(mut slot) = WORKER.try_lock() {
        let _ = ready(&mut slot);
    }
    st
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

/// A single decoder for this app. Keep the model warm between partial results,
/// with no audio files on disk. The mutex serializes requests and their replies.
const IDLE: Duration = Duration::from_secs(60);
static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

struct Worker {
    child: Child,
    input: mpsc::Sender<Vec<u8>>,
    output: mpsc::Receiver<Value>,
    last: Instant,
}

impl Worker {
    fn spawn(mut cmd: Command) -> Result<Self, String> {
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        paths::own_group(&mut cmd);
        let mut child = cmd.start().map_err(|e| format!("Could not start the speech tools: {e}"))?;
        procs::record("stt", child.id());
        let mut writer = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let (input, requests) = mpsc::channel::<Vec<u8>>();
        let (answers, output) = mpsc::channel();
        // A full pipe can block as well as an empty one. Keep both operations
        // on this thread so the caller can time out and reap a stalled child.
        thread::spawn(move || {
            for bytes in requests {
                let size = (bytes.len() as u32).to_le_bytes();
                if writer.write_all(&size).and_then(|_| writer.write_all(&bytes)).is_err() { break; }
                drop(bytes);
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() { break; }
                let Ok(reply) = serde_json::from_str::<Value>(&line) else { break };
                if !reply["ok"].is_boolean() || answers.send(reply).is_err() { break; }
            }
        });
        Ok(Self { child, input, output, last: Instant::now() })
    }

    fn decode(&mut self, bytes: Vec<u8>, timeout: Duration) -> Result<Value, String> {
        let ended = "The speech tools stopped unexpectedly. Try again.";
        self.input.send(bytes).map_err(|_| ended.to_string())?;
        let reply = self.output.recv_timeout(timeout).map_err(|e| match e {
            mpsc::RecvTimeoutError::Timeout => "The speech tools took too long to answer.".to_string(),
            mpsc::RecvTimeoutError::Disconnected => ended.to_string(),
        })?;
        self.last = Instant::now();
        Ok(reply)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        procs::forget(self.child.id());
    }
}

// A failed worker can be replaced while its timer is still asleep.
fn reap_after(slot: &mut Option<Worker>, pid: u32, now: Instant) -> Option<Duration> {
    let worker = slot.as_ref().filter(|w| w.child.id() == pid)?;
    let delay = IDLE.saturating_sub(now.saturating_duration_since(worker.last));
    if delay.is_zero() {
        *slot = None;
        return None;
    }
    Some(delay)
}

fn ready(slot: &mut Option<Worker>) -> Result<&mut Worker, String> {
    if slot.as_mut().is_some_and(|w| matches!(w.child.try_wait(), Ok(None))) {
        let worker = slot.as_mut().unwrap();
        worker.last = Instant::now();
        return Ok(worker);
    }
    let mut cmd = paths::cli(&["stt", "serve", "--data", &dir().display().to_string()]);
    // Always get raw text from the warm worker so live `stt_clean_tags` toggles take effect immediately in Rust.
    cmd.env("FRIDAE_STT_KEEP_TAGS", "1");
    let worker = Worker::spawn(cmd)?;
    let pid = worker.child.id();
    thread::spawn(move || {
        let mut delay = Some(IDLE);
        while let Some(wait) = delay {
            thread::sleep(wait);
            delay = reap_after(&mut lock(&WORKER), pid, Instant::now());
        }
    });
    Ok(slot.insert(worker))
}

/// Strip non-speech noise tags (`[BLANK_AUDIO]`, `(coughing)`, `*laughs*`, `♪`) and drop punctuation-only noise.
pub fn clean_transcript(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut star = false;
    for ch in raw.chars() {
        match ch {
            '[' => { bracket += 1; out.push(' '); }
            ']' if bracket > 0 => { bracket -= 1; out.push(' '); }
            '(' => { paren += 1; out.push(' '); }
            ')' if paren > 0 => { paren -= 1; out.push(' '); }
            '*' => { star = !star; out.push(' '); }
            '♪' | '♫' => out.push(' '),
            _ if bracket == 0 && paren == 0 && !star => out.push(ch),
            _ => {}
        }
    }
    let words = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().any(char::is_alphanumeric) { words } else { String::new() }
}

fn transcribe_whisper_loopback(url: &str, language: &str, wav: &[u8]) -> Result<Value, String> {
    let safe_base = crate::skydive::validate_whisper_url(url)?;
    let endpoint = if safe_base.ends_with("/inference") || safe_base.ends_with("/audio/transcriptions") {
        safe_base
    } else {
        format!("{safe_base}/v1/audio/transcriptions")
    };
    let boundary = "----FridaeWhisperBoundary7MA4YWxkTrZu0gW";
    let mut body = Vec::with_capacity(wav.len() + 512);
    let push_field = |buf: &mut Vec<u8>, name: &str, val: &str| {
        buf.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{val}\r\n").as_bytes());
    };
    push_field(&mut body, "model", "whisper-1");
    push_field(&mut body, "response_format", "json");
    if !language.is_empty() {
        push_field(&mut body, "language", language);
    }
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\n").as_bytes());
    body.extend_from_slice(wav);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());

    let started = Instant::now();
    let agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(30))).build().new_agent();
    let mut resp = agent
        .post(&endpoint)
        .header("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
        .send(&body[..])
        .map_err(|e| format!("Local Whisper server error: {e}"))?;
    let v: Value = resp.body_mut().read_json().map_err(|e| format!("Invalid JSON from local Whisper server: {e}"))?;
    let text = v["text"].as_str().unwrap_or("").trim().to_string();
    Ok(json!({"ok": true, "text": text, "took": (started.elapsed().as_secs_f64() * 100.0).round() / 100.0}))
}

/// The words in a WAV recording sent as base64 (or a `data:` URL). When the model is not here yet it is fetched
/// first: then `downloading` is true, and the page asks again once `/api/stt` says the model is in.
pub fn transcribe(data: &str) -> Value {
    let Some(bytes) = attach::decode(data).filter(|b| b.len() <= MAX_AUDIO) else { return json!({"ok": false, "error": "The recording could not be read."}) };
    let cfg = crate::skydive::settings();
    let mut res = if !cfg.stt_whisper_url.is_empty() {
        match transcribe_whisper_loopback(&cfg.stt_whisper_url, &cfg.stt_language, &bytes) {
            Ok(v) => v,
            Err(e) => json!({"ok": false, "error": e}),
        }
    } else {
        if !model_present() || lock(&SETUP).running {
            let st = setup();
            return json!({"ok": false, "downloading": true, "fraction": st["fraction"], "error": st["error"]});
        }
        let mut slot = lock(&WORKER);
        match ready(&mut slot).and_then(|worker| worker.decode(bytes, TRANSCRIBE_WAIT)) {
            Ok(v) => v,
            Err(e) => {
                *slot = None;
                json!({"ok": false, "error": e})
            }
        }
    };
    if res["ok"] == true && cfg.stt_clean_tags && let Some(t) = res["text"].as_str() {
        res["text"] = json!(clean_transcript(t));
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn an_idle_timer_only_reaps_its_own_inactive_worker() {
        let mut c = Command::new("python3");
        c.args(["-c", "import sys; sys.stdin.buffer.read()"]);
        let worker = Worker::spawn(c).unwrap();
        let pid = worker.child.id();
        let now = worker.last;
        let mut slot = Some(worker);
        assert_eq!(reap_after(&mut slot, pid + 1, now + IDLE), None);
        assert!(slot.is_some());
        assert_eq!(reap_after(&mut slot, pid, now), Some(IDLE));
        assert_eq!(reap_after(&mut slot, pid, now + IDLE), None);
        assert!(slot.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn successive_windows_use_one_child_and_a_stall_times_out() {
        let mut c = Command::new("python3");
        c.args(["-c", r#"
import sys, time, json
for i in range(3):
    n = int.from_bytes(sys.stdin.buffer.read(4), 'little')
    data = sys.stdin.buffer.read(n)
    if i == 2:
        time.sleep(10)
    print(json.dumps(dict(ok=True, text=str(i), bytes=len(data))), flush=True)
"#]);
        let mut worker = Worker::spawn(c).unwrap();
        let wait = Duration::from_secs(5);
        let first = worker.decode(vec![42; 192000], wait).unwrap();
        assert_eq!(first["bytes"], 192000);
        let second = worker.decode(vec![0; 8], wait).unwrap();
        assert_eq!(second["text"], "1");
        assert!(worker.decode(vec![0], Duration::from_millis(100)).unwrap_err().contains("too long"));
    }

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
