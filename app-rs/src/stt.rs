//! Voice messages' speech to text, on this computer: `rbx stt` (NVIDIA's Parakeet TDT 0.6B v3 run by sherpa-onnx,
//! int8 on the CPU). The model is fetched once, on the first voice message, into the app's own `stt` folder beside
//! the knowledge index; the recording never leaves the computer.
use crate::prelude::*;
use crate::paths;
use crate::{agents::BUS, attach, tool_child::{self, Install, Silent, Worker}};
use crate::store_util::clamp_chars;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
    thread,
    time::Duration,
};

const MODEL: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8";
const MODEL_FILES: [&str; 4] = ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"];
pub const MODEL_NAME: &str = "Parakeet TDT 0.6B v3";
pub const MODEL_BYTES: u64 = 487_211_443;
const TRANSCRIBE_WAIT: Duration = Duration::from_secs(180);
const MAX_AUDIO: usize = 64 * 1024 * 1024;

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

static SETUP: Mutex<Install> = Mutex::new(Install::NEW);

/// What is in place and how the fetch is going, for the page.
pub fn status() -> Value {
    let s = lock(&SETUP);
    // a model is only "there" once setup is over: while it unpacks, the files exist but are not whole yet
    json!({"ok": true, "model": model_present() && !s.running, "running": s.running, "fraction": s.fraction, "error": s.error, "model_name": MODEL_NAME, "model_bytes": MODEL_BYTES})
}

/// Starts fetching the model unless it is in place or on its way. Returns the status.
pub fn setup() -> Value {
    if !model_present() && lock(&SETUP).begin("", "") {
        let data = dir().shown();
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

fn run_setup(cmd: Command) {
    finish(match tool_child::follow(&SETUP, cmd, Some("stt-setup"), |_, f| BUS.put("stt", json!({"fraction": f}))) {
        Err(e) => Err(format!("Could not run the tools: {e}")),
        Ok(end) if end.code == Some(0) && end.done.as_ref().is_some_and(|d| d.0) && model_present() => Ok(()),
        Ok(end) => Err(end.why("The speech model could not be fetched. Check the internet connection and try again.")),
    });
}

fn finish(end: Result<(), String>) {
    lock(&SETUP).end(end.is_ok(), end.as_ref().err().map_or("", String::as_str));
    match end {
        Ok(()) => BUS.put("stt", json!({"done": true})),
        Err(e) => BUS.put("stt", json!({"failed": true, "error": e})),
    }
}

/// A single decoder for this app. Keep the model warm between partial results,
/// with no audio files on disk. The mutex serializes requests and their replies.
const IDLE: Duration = Duration::from_secs(60);
static WORKER: Mutex<Option<Worker>> = Mutex::new(None);

/// Asks for the words in a recording.
fn decode(worker: &mut Worker, bytes: Vec<u8>, wait: Duration) -> Result<Value, String> {
    let size = (bytes.len() as u32).to_le_bytes().to_vec();
    worker.ask([size, bytes], wait).map_err(|why| match why {
        Silent::TooSlow => "The speech tools took too long to answer.".into(),
        Silent::Stopped(Some(line), _) => format!("The speech tools stopped unexpectedly: {}", clamp_chars(&line, 180)),
        Silent::Stopped(None, status) => {
            #[cfg(unix)]
            {
                use std::os::unix::process::ExitStatusExt;
                if let Some(sig) = status.and_then(|st| st.signal()) {
                    return format!("The speech tools stopped unexpectedly (signal {sig}). Try again.");
                }
            }
            match status.and_then(|st| st.code()) {
                Some(code) => format!("The speech tools stopped unexpectedly (exit {code}). Try again."),
                None => "The speech tools stopped unexpectedly. Try again.".into(),
            }
        }
    })
}

fn ready(slot: &mut Option<Worker>) -> Result<&mut Worker, String> {
    tool_child::ready(&WORKER, slot, IDLE, || {
        Worker::spawn(paths::cli(&["stt", "serve", "--data", &dir().shown()]), "stt").context("Could not start the speech tools")
    })
}

/// The words in a WAV recording sent as base64 (or a `data:` URL). When the model is not here yet it is fetched
/// first: then `downloading` is true, and the page asks again once `/api/stt` says the model is in.
pub fn transcribe(data: &str) -> Value {
    let Some(bytes) = attach::decode(data).filter(|b| b.len() <= MAX_AUDIO) else { return err_json("The recording could not be read.") };
    if !model_present() || lock(&SETUP).running {
        let st = setup();
        return json!({"ok": false, "downloading": true, "fraction": st["fraction"], "error": st["error"]});
    }
    let mut slot = lock(&WORKER);
    match ready(&mut slot).and_then(|worker| decode(worker, bytes, TRANSCRIBE_WAIT)) {
        Ok(v) => v,
        Err(e) => {
            *slot = None;
            err_json(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool_child::reap_after;

    #[cfg(unix)]
    #[test]
    fn an_idle_timer_only_reaps_its_own_inactive_worker() {
        let mut c = Command::new("python3");
        c.args(["-c", "import sys; sys.stdin.buffer.read()"]);
        let worker = Worker::spawn(c, "stt").unwrap();
        let pid = worker.child.id();
        let now = worker.last;
        let mut slot = Some(worker);
        assert_eq!(reap_after(&mut slot, pid + 1, now + IDLE, IDLE), None);
        assert!(slot.is_some());
        assert_eq!(reap_after(&mut slot, pid, now, IDLE), Some(IDLE));
        assert_eq!(reap_after(&mut slot, pid, now + IDLE, IDLE), None);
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
        let mut worker = Worker::spawn(c, "stt").unwrap();
        let wait = Duration::from_secs(5);
        let first = decode(&mut worker, vec![42; 192000], wait).unwrap();
        assert_eq!(first["bytes"], 192000);
        let second = decode(&mut worker, vec![0; 8], wait).unwrap();
        assert_eq!(second["text"], "1");
        assert!(decode(&mut worker, vec![0], Duration::from_millis(100)).unwrap_err().contains("too long"));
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

    #[cfg(unix)]
    #[test]
    fn a_crashing_worker_surfaces_its_stderr_detail() {
        let mut c = Command::new("python3");
        c.args(["-c", "import sys; sys.stderr.write('dyld: bad signature\\n'); sys.stderr.flush(); sys.exit(1)"]);
        let mut worker = Worker::spawn(c, "stt").unwrap();
        let err = decode(&mut worker, vec![0; 8], Duration::from_secs(5)).unwrap_err();
        assert!(err.contains("dyld: bad signature"), "got: {err}");
    }
}
