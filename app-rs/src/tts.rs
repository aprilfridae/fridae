//! Supertonic 3 runs offline on the Shorts engine’s Node + ONNX Runtime.
//! Optional local text-to-speech with Caramel-2 (https://github.com/naklecha/caramel-2, Apache 2.0 by Cloudy):
//! `rbx tts` runs Caramel-2 locally on Apple Silicon (MLX), NVIDIA GPU (MLX-CUDA / PyTorch), or CPU
//! (PyTorch). Weights (~2.4 GB) and an isolated runtime live under `<app_data>/tts/caramel-2/` beside
//! `stt/` and `rag/`, so nothing is installed system-wide and speech never leaves this computer.
use crate::paths::{self, Start};
use crate::{agents::BUS, procs, promo::EngineLine};
use base64::Engine as _;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, MutexGuard, atomic::{AtomicU64, Ordering}, mpsc},
    thread,
    time::{Duration, Instant},
};

pub const MODEL_ID: &str = "caramel-2";
pub const MODEL_NAME: &str = "Caramel-2";
pub const MODEL_BYTES: u64 = 2_550_000_000;
pub const SAMPLE_RATE: u32 = 48_000;
pub const VOICES: [&str; 2] = ["caramel-2-female", "caramel-2-male"];
const SUPERTONIC: [&str; 10] = [
    "supertonic-0", "supertonic-1", "supertonic-2", "supertonic-3", "supertonic-4",
    "supertonic-5", "supertonic-6", "supertonic-7", "supertonic-8", "supertonic-9",
];
pub const ALL_VOICES: [&str; 17] = [
    SUPERTONIC[0], SUPERTONIC[1], SUPERTONIC[2], SUPERTONIC[3], SUPERTONIC[4],
    SUPERTONIC[5], SUPERTONIC[6], SUPERTONIC[7], SUPERTONIC[8], SUPERTONIC[9],
    "caramel-2-female", "caramel-2-male", "af_heart", "af_bella", "am_adam", "am_michael", "browser",
];
pub const TONES: [&str; 6] = ["normal", "thinking", "happy", "excited", "serious", "shout"];
pub const ELEVENLABS_MODELS: [(&str, &str); 4] = [
    ("eleven_multilingual_v2", "Multilingual v2"),
    ("eleven_flash_v2_5", "Flash v2.5 (Low latency)"),
    ("eleven_turbo_v2_5", "Turbo v2.5"),
    ("eleven_v3", "Eleven v3"),
];
pub const ELEVENLABS_DEFAULT_MODEL: &str = "eleven_multilingual_v2";
const ELEVENLABS_API: &str = "https://api.elevenlabs.io/v1";
const ELEVENLABS_MAX_AUDIO_BYTES: u64 = 20 * 1024 * 1024;
static ELEVENLABS_LOCK: Mutex<()> = Mutex::new(());

pub fn is_elevenlabs_voice(v: &str) -> bool {
    v.strip_prefix("elevenlabs:").is_some_and(|id| {
        (4..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

pub(crate) fn is_valid_voice(v: &str) -> bool {
    ALL_VOICES.contains(&v) || is_elevenlabs_voice(v)
}

fn is_valid_el_model(m: &str) -> bool {
    ELEVENLABS_MODELS.iter().any(|(id, _)| *id == m)
}

pub fn elevenlabs_file() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("tts-elevenlabs").join("elevenlabs.json");
    #[allow(unreachable_code)]
    paths::private_dir().join("elevenlabs.json")
}

fn read_el_store(path: &Path) -> Map<String, Value> {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn write_el_store(path: &Path, obj: &Map<String, Value>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Could not create private folder: {e}"))?;
    }
    let bytes = serde_json::to_vec_pretty(&Value::Object(obj.clone())).map_err(|e| e.to_string())?;
    if !crate::promo::write_atomic(path, &bytes) {
        return Err("Could not save ElevenLabs settings.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn elevenlabs_api_key() -> Option<String> {
    let saved = read_el_store(&elevenlabs_file())
        .get("api_key")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    saved.or_else(|| std::env::var("ELEVENLABS_API_KEY").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()))
}

fn mask_api_key(key: &str) -> String {
    let t = key.trim();
    if t.is_empty() { return String::new(); }
    let chars: Vec<char> = t.chars().collect();
    if chars.len() <= 8 { return "••••".into(); }
    let head: String = chars.iter().take(3).collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}…{tail}")
}

fn el_model_list_json() -> Value {
    Value::Array(ELEVENLABS_MODELS.iter().map(|(id, label)| json!({"id": id, "label": label})).collect())
}

pub(crate) fn elevenlabs_status_in(path: &Path, env_key: Option<&str>) -> Value {
    let raw = read_el_store(path);
    let saved_key = raw.get("api_key").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
    let env_k = env_key.map(str::trim).filter(|s| !s.is_empty());
    let (key, source) = match (saved_key, env_k) {
        (Some(k), _) => (Some(k), "saved"),
        (None, Some(k)) => (Some(k), "env"),
        (None, None) => (None, ""),
    };
    let connected = key.is_some();
    let model_id = raw
        .get("model_id")
        .and_then(Value::as_str)
        .filter(|m| is_valid_el_model(m))
        .unwrap_or(ELEVENLABS_DEFAULT_MODEL);
    let voices: Vec<Value> = raw
        .get("voices")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    json!({
        "connected": connected,
        "source": source,
        "key_hint": key.map(mask_api_key).unwrap_or_default(),
        "model_id": model_id,
        "models": el_model_list_json(),
        "tier": raw.get("tier").and_then(Value::as_str).unwrap_or(""),
        "character_count": raw.get("character_count").and_then(Value::as_u64).unwrap_or(0),
        "character_limit": raw.get("character_limit").and_then(Value::as_u64).unwrap_or(0),
        "voice_count": voices.len(),
        "voices": voices,
        "agent_access": if connected {
            "All chats, agents, Shorts, and voice replies authenticated"
        } else {
            "Connect once to enable ElevenLabs across every chat and agent"
        },
    })
}

pub fn elevenlabs_get() -> Value {
    let _g = lock(&ELEVENLABS_LOCK);
    let env_k = std::env::var("ELEVENLABS_API_KEY").ok();
    json!({"ok": true, "elevenlabs": elevenlabs_status_in(&elevenlabs_file(), env_k.as_deref())})
}

fn fetch_elevenlabs_profile_and_voices(api_key: &str) -> Result<(String, u64, u64, Vec<Value>), String> {
    let agent = crate::github::http();
    let (u_code, u_val) = crate::github::answer(
        agent.get(&format!("{ELEVENLABS_API}/user"))
            .header("xi-api-key", api_key)
            .header("Accept", "application/json")
            .header("User-Agent", "fridae-studios")
            .call(),
    ).map_err(|_| "Could not reach ElevenLabs. Check your internet connection.".to_string())?;
    if u_code == 401 || u_code == 403 {
        return Err("ElevenLabs rejected that API key. Check the key and try again.".into());
    }
    if !(200..300).contains(&u_code) {
        let msg = u_val["detail"]["message"].as_str().or_else(|| u_val["detail"].as_str()).unwrap_or("");
        return Err(if msg.is_empty() { format!("ElevenLabs returned HTTP {u_code}.") } else { format!("ElevenLabs error: {msg}") });
    }
    let sub = &u_val["subscription"];
    let tier = sub["tier"].as_str().unwrap_or("").trim().to_string();
    let char_count = sub["character_count"].as_u64().unwrap_or(0);
    let char_limit = sub["character_limit"].as_u64().unwrap_or(0);

    let (v_code, v_val) = crate::github::answer(
        agent.get(&format!("{ELEVENLABS_API}/voices"))
            .header("xi-api-key", api_key)
            .header("Accept", "application/json")
            .header("User-Agent", "fridae-studios")
            .call(),
    ).map_err(|_| "Connected to ElevenLabs, but could not fetch voices.".to_string())?;
    let mut voices = Vec::new();
    if (200..300).contains(&v_code) {
        for v in v_val["voices"].as_array().into_iter().flatten().take(60) {
            let Some(vid) = v["voice_id"].as_str().map(str::trim).filter(|id| is_elevenlabs_voice(&format!("elevenlabs:{id}"))) else { continue };
            let name = v["name"].as_str().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(vid);
            let category = v["category"].as_str().unwrap_or("premade");
            voices.push(json!({
                "id": format!("elevenlabs:{vid}"),
                "voice_id": vid,
                "name": name,
                "label": format!("ElevenLabs · {name}"),
                "engine": "elevenlabs",
                "category": category,
                "sample_rate": 44100,
            }));
        }
    }
    Ok((tier, char_count, char_limit, voices))
}

pub(crate) fn elevenlabs_pause_text(text: &str) -> String {
    text.replace("<p:200>", r#"<break time="0.2s" />"#)
        .replace("<p:500>", r#"<break time="0.5s" />"#)
        .replace("<p:900>", r#"<break time="0.9s" />"#)
}

/// POST /api/tts/elevenlabs {action: "connect"|"refresh"|"model"|"disconnect", api_key?, model_id?}
pub fn elevenlabs_post(body: &Value) -> Value {
    let action = body["action"].as_str().unwrap_or("connect").trim();
    let path = elevenlabs_file();
    let env_k = std::env::var("ELEVENLABS_API_KEY").ok();
    match action {
        "disconnect" => {
            {
                let _g = lock(&ELEVENLABS_LOCK);
                let _ = fs::remove_file(&path);
            }
            if is_elevenlabs_voice(&settings().voice) {
                paths::update_config(|cfg| { cfg.insert(KEY_VOICE.into(), json!(VOICES[0])); });
            }
            let _ = crate::shared_env::ensure();
            BUS.put("tts", json!({"elevenlabs": false}));
            let st = status();
            json!({"ok": true, "elevenlabs": st["elevenlabs"].clone(), "tts": st})
        }
        "model" => {
            let model_id = body["model_id"].as_str().unwrap_or("").trim();
            if !is_valid_el_model(model_id) {
                return json!({"ok": false, "error": "Unsupported ElevenLabs model."});
            }
            {
                let _g = lock(&ELEVENLABS_LOCK);
                let mut raw = read_el_store(&path);
                raw.insert("model_id".into(), json!(model_id));
                if let Err(e) = write_el_store(&path, &raw) {
                    return json!({"ok": false, "error": e});
                }
            }
            BUS.put("tts", json!({"elevenlabs": true, "model_id": model_id}));
            let st = status();
            json!({"ok": true, "elevenlabs": st["elevenlabs"].clone(), "tts": st})
        }
        "connect" | "refresh" => {
            let existing_key = {
                let _g = lock(&ELEVENLABS_LOCK);
                read_el_store(&path).get("api_key").and_then(Value::as_str).map(str::to_string)
            };
            let asked_key = body["api_key"].as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            let key = match asked_key.clone().or(existing_key).or_else(|| env_k.clone().filter(|s| !s.trim().is_empty())) {
                Some(k) => k,
                None => return json!({"ok": false, "error": "Enter your ElevenLabs API key first."}),
            };
            let (tier, char_count, char_limit, voices) = match fetch_elevenlabs_profile_and_voices(&key) {
                Ok(res) => res,
                Err(e) => return json!({"ok": false, "error": e}),
            };
            {
                let _g = lock(&ELEVENLABS_LOCK);
                let mut raw = read_el_store(&path);
                if let Some(k) = asked_key {
                    raw.insert("api_key".into(), json!(k));
                }
                if let Some(m) = body["model_id"].as_str().map(str::trim).filter(|m| is_valid_el_model(m)) {
                    raw.insert("model_id".into(), json!(m));
                } else if !raw.get("model_id").and_then(Value::as_str).is_some_and(is_valid_el_model) {
                    raw.insert("model_id".into(), json!(ELEVENLABS_DEFAULT_MODEL));
                }
                raw.insert("tier".into(), json!(tier));
                raw.insert("character_count".into(), json!(char_count));
                raw.insert("character_limit".into(), json!(char_limit));
                raw.insert("voices".into(), Value::Array(voices));
                if let Err(e) = write_el_store(&path, &raw) {
                    return json!({"ok": false, "error": e});
                }
            }
            let _ = crate::shared_env::ensure();
            BUS.put("tts", json!({"elevenlabs": true}));
            let st = status();
            json!({"ok": true, "elevenlabs": st["elevenlabs"].clone(), "tts": st})
        }
        _ => json!({"ok": false, "error": format!("Unknown ElevenLabs action '{action}'.")}),
    }
}

fn speak_elevenlabs(req: &SpeakReq) -> Value {
    let Some(vid) = req.voice.strip_prefix("elevenlabs:") else {
        return json!({"ok": false, "error": "Invalid ElevenLabs voice."});
    };
    let Some(api_key) = elevenlabs_api_key() else {
        return json!({"ok": false, "needs_install": true, "error": "ElevenLabs is not connected yet. Add your API key in Settings -> Connections."});
    };
    let model_id = {
        let _g = lock(&ELEVENLABS_LOCK);
        read_el_store(&elevenlabs_file())
            .get("model_id")
            .and_then(Value::as_str)
            .filter(|m| is_valid_el_model(m))
            .unwrap_or(ELEVENLABS_DEFAULT_MODEL)
            .to_string()
    };
    let clean_text = elevenlabs_pause_text(&req.text);
    let cache_dir = dir().join("elevenlabs").join("cache");
    let _ = fs::create_dir_all(&cache_dir);
    let mut hasher = Sha256::new();
    for part in ["el-v1", vid, &model_id, &clean_text] {
        hasher.update(part.as_bytes());
        hasher.update(b"\0");
    }
    let cache_file = cache_dir.join(format!("{}.mp3", paths::hex(&hasher.finalize())));
    let t0 = Instant::now();
    let bytes = if let Ok(cached) = fs::read(&cache_file) && cached.len() > 256 {
        cached
    } else {
        let url = format!("{ELEVENLABS_API}/text-to-speech/{vid}?output_format=mp3_44100_128");
        let resp = crate::github::http()
            .post(&url)
            .header("xi-api-key", &api_key)
            .header("Accept", "audio/mpeg")
            .header("User-Agent", "fridae-studios")
            .send_json(json!({"text": clean_text, "model_id": model_id}));
        let mut resp = match resp {
            Ok(r) => r,
            Err(_) => return json!({"ok": false, "error": "Could not reach ElevenLabs. Check your internet connection."}),
        };
        let code = resp.status().as_u16();
        if !(200..300).contains(&code) {
            let err_text = resp.body_mut().read_to_string().unwrap_or_default();
            let parsed = serde_json::from_str::<Value>(&err_text).unwrap_or(Value::Null);
            let msg = parsed["detail"]["message"].as_str().or_else(|| parsed["detail"].as_str()).unwrap_or("");
            let human = if code == 401 || code == 403 {
                "ElevenLabs rejected your API key. Update it in Settings -> Connections.".into()
            } else if !msg.is_empty() {
                format!("ElevenLabs error: {msg}")
            } else {
                format!("ElevenLabs returned HTTP {code}.")
            };
            return json!({"ok": false, "error": human});
        }
        let mut out = Vec::new();
        if resp.body_mut().as_reader().take(ELEVENLABS_MAX_AUDIO_BYTES).read_to_end(&mut out).is_err() || out.len() < 128 {
            return json!({"ok": false, "error": "ElevenLabs returned empty audio."});
        }
        let _ = crate::promo::write_atomic(&cache_file, &out);
        out
    };
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    json!({
        "ok": true,
        "audio_base64": b64,
        "mime": "audio/mpeg",
        "sample_rate": 44100,
        "voice": req.voice,
        "model_id": model_id,
        "backend": "elevenlabs",
        "took": (t0.elapsed().as_secs_f64() * 100.0).round() / 100.0,
    })
}
const WEIGHT_FILES: [&str; 5] = [
    "config.json", "tokenizer.json", "model.safetensors", "vocoder.safetensors", "voices.safetensors",
];
const SYNTH_WAIT: Duration = Duration::from_secs(240);
const IDLE: Duration = Duration::from_secs(120);
const MAX_TEXT_CHARS: usize = 4000;
const STATUS_CACHE_TTL: Duration = Duration::from_secs(5);

const KEY_VOICE: &str = "tts_voice";
const KEY_TONE: &str = "tts_tone";
const KEY_BEST_OF: &str = "tts_best_of";
const KEY_SPEAK_REPLIES: &str = "tts_speak_replies";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The TTS folder beside `stt/` and `rag/`.
pub fn dir() -> PathBuf {
    #[cfg(test)]
    return paths::test_dir("tts");
    #[allow(unreachable_code)]
    crate::rag::dir().parent().map(Path::to_path_buf).unwrap_or_default().join("tts")
}

pub fn weights_present() -> bool {
    weights_present_in(&dir())
}

pub(crate) fn weights_present_in(data: &Path) -> bool {
    let w = data.join(MODEL_ID).join("weights");
    WEIGHT_FILES.iter().all(|f| fs::metadata(w.join(f)).is_ok_and(|m| m.is_file() && m.len() > 0))
}

/// User-saved voice preferences from `config.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TtsSettings {
    pub voice: String,
    pub tone: String,
    pub best_of: u8,
    pub speak_replies: bool,
}

impl Default for TtsSettings {
    fn default() -> Self {
        Self {
            voice: "caramel-2-female".into(),
            tone: "normal".into(),
            best_of: 4,
            speak_replies: false,
        }
    }
}

pub(crate) fn settings_from(cfg: &Map<String, Value>) -> TtsSettings {
    let mut s = TtsSettings::default();
    if let Some(v) = cfg.get(KEY_VOICE).and_then(Value::as_str).filter(|v| is_valid_voice(v)) {
        s.voice = v.to_string();
    }
    if let Some(t) = cfg.get(KEY_TONE).and_then(Value::as_str).filter(|t| TONES.contains(t)) {
        s.tone = t.to_string();
    }
    if let Some(b) = cfg.get(KEY_BEST_OF).and_then(Value::as_u64).filter(|&b| (1..=4).contains(&b)) {
        s.best_of = b as u8;
    }
    if let Some(on) = cfg.get(KEY_SPEAK_REPLIES).and_then(Value::as_bool) {
        s.speak_replies = on;
    }
    s
}

pub fn settings() -> TtsSettings {
    settings_from(&paths::load_config_arc())
}

fn settings_json(s: &TtsSettings) -> Value {
    json!({
        "voice": s.voice,
        "tone": s.tone,
        "best_of": s.best_of,
        "speak_replies": s.speak_replies,
    })
}

/// POST /api/tts/settings {voice?, tone?, best_of?, speak_replies?}
pub fn set_settings(body: &Value) -> Value {
    let voice = match body.get("voice") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_str().filter(|x| is_valid_voice(x)) {
            Some(x) => Some(x.to_string()),
            None => return json!({"ok": false, "error": format!("Unknown voice. Choose from: {}, or an elevenlabs:<id> voice.", ALL_VOICES.join(", "))}),
        },
    };
    let tone = match body.get("tone") {
        None | Some(Value::Null) => None,
        Some(t) => match t.as_str().filter(|x| TONES.contains(x)) {
            Some(x) => Some(x.to_string()),
            None => return json!({"ok": false, "error": format!("Unknown tone. Choose from: {}.", TONES.join(", "))}),
        },
    };
    let best_of = match body.get("best_of") {
        None | Some(Value::Null) => None,
        Some(b) => match b.as_u64().filter(|&n| (1..=4).contains(&n)) {
            Some(n) => Some(n as u8),
            None => return json!({"ok": false, "error": "best_of must be an integer between 1 and 4."}),
        },
    };
    let speak_replies = body.get("speak_replies").and_then(Value::as_bool);

    paths::update_config(|cfg| {
        if let Some(v) = &voice { cfg.insert(KEY_VOICE.into(), json!(v)); }
        if let Some(t) = &tone { cfg.insert(KEY_TONE.into(), json!(t)); }
        if let Some(b) = best_of { cfg.insert(KEY_BEST_OF.into(), json!(b)); }
        if let Some(on) = speak_replies { cfg.insert(KEY_SPEAK_REPLIES.into(), json!(on)); }
    });
    BUS.put("settings_changed", json!({"what": "tts"}));
    json!({"ok": true, "settings": settings_json(&settings())})
}

// ------------------------------------------------------------------ setup & status

struct Setup {
    running: bool,
    stopping: bool,
    step: String,
    fraction: f64,
    error: String,
    child: Option<Child>,
}

const EMPTY_SETUP: Setup = Setup {
    running: false,
    stopping: false,
    step: String::new(),
    fraction: 0.0,
    error: String::new(),
    child: None,
};
static SETUP: Mutex<Setup> = Mutex::new(EMPTY_SETUP);
static SUPERTONIC_SETUP: Mutex<Setup> = Mutex::new(EMPTY_SETUP);

fn setup_state(onnx: bool) -> &'static Mutex<Setup> {
    if onnx { &SUPERTONIC_SETUP } else { &SETUP }
}

struct ProbeCache {
    at: Option<Instant>,
    value: Option<Value>,
}

static PROBE_CACHE: Mutex<ProbeCache> = Mutex::new(ProbeCache { at: None, value: None });

fn invalidate_probe() {
    let mut c = lock(&PROBE_CACHE);
    c.at = None;
    c.value = None;
}

fn probe_cli() -> Option<Value> {
    {
        let c = lock(&PROBE_CACHE);
        if let (Some(at), Some(val)) = (c.at, c.value.as_ref())
            && at.elapsed() < STATUS_CACHE_TTL
        {
            return Some(val.clone());
        }
    }
    let data = dir().display().to_string();
    let out = paths::cli(&["tts", "check", "--data", &data, "--json"]).run_output().ok()?;
    if !out.status.success() {
        return None;
    }
    let parsed = serde_json::from_slice::<Value>(&out.stdout).ok().filter(Value::is_object)?;
    let mut c = lock(&PROBE_CACHE);
    c.at = Some(Instant::now());
    c.value = Some(parsed.clone());
    Some(parsed)
}

fn voice_catalog() -> Value {
    json!([
        {"id": "caramel-2-female", "label": "Caramel-2 Female", "engine": "caramel-2", "sample_rate": 48000},
        {"id": "caramel-2-male", "label": "Caramel-2 Male", "engine": "caramel-2", "sample_rate": 48000},
        {"id": "af_heart", "label": "Kokoro · Heart (Female)", "engine": "kokoro", "sample_rate": 24000},
        {"id": "af_bella", "label": "Kokoro · Bella (Female)", "engine": "kokoro", "sample_rate": 24000},
        {"id": "am_adam", "label": "Kokoro · Adam (Male)", "engine": "kokoro", "sample_rate": 24000},
        {"id": "am_michael", "label": "Kokoro · Michael (Male)", "engine": "kokoro", "sample_rate": 24000},
    ])
}

/// GET /api/tts — current Caramel-2 installation status, hardware info, voices, tones, and saved preferences.
pub fn status() -> Value {
    let s = lock(&SETUP);
    let running = s.running;
    let step = s.step.clone();
    let fraction = s.fraction;
    let error = s.error.clone();
    drop(s);

    let (st_running, supertonic_install) = {
        let state = lock(&SUPERTONIC_SETUP);
        (state.running, json!({"running":state.running, "step":state.step, "fraction":state.fraction, "error":state.error}))
    };
    let probed = if running { None } else { probe_cli() };
    let weights = weights_present() && !running;
    let runtime = probed.as_ref().and_then(|v| v["runtime"].as_bool()).unwrap_or(false) && !running;
    let model = probed.as_ref().and_then(|v| v["model"].as_bool()).unwrap_or(false) && weights && !running;
    let backend = probed.as_ref().and_then(|v| v["backend"].as_str()).unwrap_or("").to_string();
    let hardware = probed.as_ref().and_then(|v| v["hardware"].as_str()).unwrap_or("").to_string();
    let folder = dir().join(MODEL_ID).display().to_string();
    let env_k = std::env::var("ELEVENLABS_API_KEY").ok();
    let el = {
        let _g = lock(&ELEVENLABS_LOCK);
        elevenlabs_status_in(&elevenlabs_file(), env_k.as_deref())
    };
    let mut voices_arr = probed
        .as_ref()
        .and_then(|v| v.get("voices"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_else(|| voice_catalog().as_array().cloned().unwrap_or_default());
    for (i, id) in SUPERTONIC.iter().enumerate() {
        if !voices_arr.iter().any(|v| v["id"].as_str() == Some(*id)) {
            voices_arr.push(json!({"id": id, "label": format!("Supertonic 3 · {}", i + 1),
                                   "engine": "supertonic-3", "sample_rate": 44100}));
        }
    }
    if let Some(el_voices) = el.get("voices").and_then(Value::as_array) {
        for ev in el_voices {
            let eid = ev["id"].as_str().unwrap_or("");
            if !eid.is_empty() && !voices_arr.iter().any(|v| v["id"].as_str() == Some(eid)) {
                voices_arr.push(ev.clone());
            }
        }
    }

    json!({
        "ok": true,
        "model": model,
        "supertonic": !st_running && supertonic_ready(),
        "supertonic_available": supertonic_command("--install").is_ok(),
        "supertonic_install": supertonic_install,
        "runtime": runtime,
        "weights": weights,
        "backend": backend,
        "hardware": hardware,
        "running": running,
        "step": step,
        "fraction": fraction,
        "error": error,
        "model_id": MODEL_ID,
        "model_name": MODEL_NAME,
        "model_bytes": MODEL_BYTES,
        "sample_rate": SAMPLE_RATE,
        "voices": Value::Array(voices_arr),
        "tones": TONES,
        "folder": folder,
        "elevenlabs": el,
        "settings": settings_json(&settings()),
    })
}

fn begin_setup(onnx: bool) -> bool {
    let mut s = lock(setup_state(onnx));
    if s.running {
        return false;
    }
    s.running = true;
    s.stopping = false;
    s.step = if onnx { "download" } else { "runtime" }.into();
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

fn finish_setup(onnx: bool, end: Result<(), String>) {
    if !onnx { invalidate_probe(); }
    let engine = if onnx { "supertonic-3" } else { MODEL_ID };
    {
        let mut s = lock(setup_state(onnx));
        let stopped = s.stopping;
        s.running = false;
        s.stopping = false;
        s.child = None;
        if stopped {
            s.error.clear();
            return;
        }
        s.error = end.clone().err().unwrap_or_default();
        if end.is_ok() {
            s.step = "weights".into();
            s.fraction = 1.0;
        }
    }
    match end {
        Ok(()) => BUS.put("tts", json!({"engine":engine,"done": true, "ready": true})),
        Err(e) => BUS.put("tts", json!({"engine":engine,"failed": true, "error": e})),
    }
}

static SUPERTONIC_PACK: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../promo/scripts/supertonic-pack.json")).expect("embedded voice manifest")
});

fn shorts_engine() -> PathBuf {
    if !paths::packaged() {
        return paths::PATHS.kit.join("engine");
    }
    #[cfg(target_os = "macos")]
    {
        paths::home_dir().join("Library/Application Support/Fridae Studios/engine")
    }
    #[cfg(windows)]
    {
        std::env::var_os("LOCALAPPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| paths::home_dir().join("AppData").join("Local"))
            .join("Fridae Studios")
            .join("engine")
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| paths::home_dir().join(".local/share"))
            .join("Fridae Studios")
            .join("engine")
    }
}

fn supertonic_command(mode: &str) -> Result<Command, String> {
    let root = shorts_engine();
    let node = root.join(if cfg!(windows) { "node/node.exe" } else { "node/bin/node" });
    let cwd = root.join("renderer");
    let script = cwd.join("scripts/supertonic.mjs");
    if !node.is_file() || !script.is_file() || !cwd.join("node_modules/sherpa-onnx-node/package.json").is_file() {
        return Err("Install or update the Shorts engine first.".into());
    }
    let mut cmd = Command::new(node);
    paths::quiet(&mut cmd);
    cmd.current_dir(cwd).env("FRIDAE_VOICE_DIR", root.join("voices")).arg(script).arg(mode);
    Ok(cmd)
}

fn supertonic_pack_name() -> Result<&'static str, String> {
    let name = SUPERTONIC_PACK["pack"].as_str().unwrap_or("");
    let mut comps = Path::new(name).components();
    match (comps.next(), comps.next()) {
        (Some(std::path::Component::Normal(_)), None) if !name.is_empty() => Ok(name),
        _ => Err("Invalid Supertonic 3 pack name.".into()),
    }
}

fn supertonic_pack_dir() -> Option<PathBuf> {
    supertonic_pack_name().ok().map(|name| shorts_engine().join("voices").join(name))
}

fn supertonic_ready() -> bool {
    let Some(root) = supertonic_pack_dir() else { return false };
    supertonic_command("--serve").is_ok() && SUPERTONIC_PACK["sizes"].as_object().is_some_and(|files| {
        !files.is_empty() && files.iter().all(|(name, n)| {
            fs::metadata(root.join(name)).is_ok_and(|m| m.is_file() && Some(m.len()) == n.as_u64())
        })
    })
}

fn remove_supertonic_in(engine_root: &Path, pack_name: &str) -> Result<(), String> {
    let mut comps = Path::new(pack_name).components();
    if !matches!((comps.next(), comps.next()), (Some(std::path::Component::Normal(_)), None)) || pack_name.is_empty() {
        return Err("Invalid Supertonic 3 pack name.".into());
    }
    let voices = engine_root.join("voices");
    let Ok(v_meta) = fs::symlink_metadata(&voices) else {
        return Ok(());
    };
    if v_meta.file_type().is_symlink() || !v_meta.is_dir() {
        return Err("Refusing to remove Supertonic 3 files through an unexpected link.".into());
    }
    let target = voices.join(pack_name);
    let Ok(t_meta) = fs::symlink_metadata(&target) else {
        return Ok(());
    };
    if t_meta.file_type().is_symlink() || !t_meta.is_dir() {
        return Err("Refusing to remove Supertonic 3 files through an unexpected link.".into());
    }
    let real_engine = engine_root.canonicalize().map_err(|e| format!("Could not resolve engine folder: {e}"))?;
    let real_voices = voices.canonicalize().map_err(|e| format!("Could not resolve voices folder: {e}"))?;
    let real_target = target.canonicalize().map_err(|e| format!("Could not resolve Supertonic 3 folder: {e}"))?;
    if !real_voices.starts_with(&real_engine) || real_voices == real_engine
        || !real_target.starts_with(&real_voices) || real_target == real_voices
    {
        return Err("Refusing to remove files outside the Shorts voice folder.".into());
    }
    fs::remove_dir_all(&real_target).map_err(|e| format!("Could not remove Supertonic 3 files: {e}"))
}

pub fn remove_supertonic() -> Value {
    stop_engine(true);
    let pack = match supertonic_pack_name() {
        Ok(p) => p,
        Err(e) => return json!({"ok": false, "error": e}),
    };
    if let Err(e) = remove_supertonic_in(&shorts_engine(), pack) {
        return json!({"ok": false, "error": e});
    }
    if SUPERTONIC.contains(&settings().voice.as_str()) {
        paths::update_config(|cfg| {
            cfg.remove(KEY_VOICE);
        });
    }
    BUS.put("tts", json!({"engine": "supertonic-3", "removed": true, "ready": false}));
    status()
}

pub fn setup_supertonic() -> Value {
    let mut cmd = match supertonic_command("--install") {
        Ok(cmd) => cmd,
        Err(e) => return json!({"ok":false, "error":e}),
    };
    if !supertonic_ready() && begin_setup(true) {
        paths::own_group(&mut cmd);
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        thread::spawn(move || run_setup(cmd, true));
    }
    json!({"ok":true, "running":lock(&SUPERTONIC_SETUP).running, "supertonic":supertonic_ready()})
}

fn run_setup(mut cmd: Command, onnx: bool) {
    let mut child = match cmd.start() {
        Ok(c) => c,
        Err(e) => return finish_setup(onnx, Err(format!("Could not start voice setup: {e}"))),
    };
    let pid = child.id();
    procs::record("tts-setup", pid);
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    {
        let mut s = lock(setup_state(onnx));
        if s.stopping {
            crate::promo::kill_tree(&mut child);
            let _ = child.wait();
            procs::forget(pid);
            s.running = false;
            s.stopping = false;
            return;
        }
        s.child = Some(child);
    }
    let errs = read_all(stderr);
    let (mut last_step, mut shown, mut done) = (String::new(), -1.0_f64, None);
    for line in stdout.map(BufReader::new).into_iter().flat_map(|r| r.lines()).map_while(Result::ok) {
        match crate::rag::setup_line(&line) {
            Some((EngineLine::Progress(step, f), _)) => {
                {
                    let mut s = lock(setup_state(onnx));
                    s.step = step.clone();
                    s.fraction = f;
                }
                if step != last_step || f >= 1.0 || f - shown >= 0.01 {
                    BUS.put("tts", json!({"engine": if onnx { "supertonic-3" } else { MODEL_ID }, "step": step, "fraction": f}));
                    shown = f;
                    last_step = step;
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
    let child = lock(setup_state(onnx)).child.take();
    let code = child.and_then(|mut c| c.wait().ok()).and_then(|s| s.code());
    procs::forget(pid);
    if onnx {
        return finish_setup(onnx, if code == Some(0) && supertonic_ready() { Ok(()) } else {
            let tail = crate::promo::error_tail(&err_text);
            Err(if tail.is_empty() { "Supertonic 3 install failed.".into() } else { format!("Supertonic 3 install failed. {tail}") })
        });
    }
    finish_setup(onnx, match done {
        Some((true, _)) if code == Some(0) && weights_present() => Ok(()),
        Some((_, e)) if !e.trim().is_empty() => Err(e.trim().to_string()),
        _ => Err(match crate::promo::error_tail(&err_text) {
            why if !why.is_empty() => why,
            _ => "Caramel-2 could not be installed. Check your internet connection and try again.".into(),
        }),
    });
}

/// POST /api/tts/setup — install Caramel-2 runtime & weights in the background.
pub fn setup() -> Value {
    let already_ready = {
        let st = status();
        st["model"] == true
    };
    if !already_ready && begin_setup(false) {
        let data = dir().display().to_string();
        let mut c = paths::cli(&["tts", "setup", "--data", &data, "--json-progress"]);
        paths::own_group(&mut c);
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        thread::spawn(move || run_setup(c, false));
    }
    status()
}

// ------------------------------------------------------------------ warm synthesis worker

static ONNX_WORKER: Mutex<Option<Worker>> = Mutex::new(None);
static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct Worker {
    child: Child,
    input: mpsc::Sender<String>,
    output: mpsc::Receiver<Value>,
    stderr: Arc<Mutex<String>>,
    err_reader: Option<thread::JoinHandle<()>>,
    last: Instant,
}

impl Worker {
    fn spawn(mut cmd: Command) -> Result<Self, String> {
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        paths::own_group(&mut cmd);
        let mut child = cmd.start().map_err(|e| format!("Could not start the Caramel-2 voice worker: {e}"))?;
        procs::record("tts", child.id());
        let mut writer = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        let err_reader = child.stderr.take().map(|mut err_pipe| {
            let tail = Arc::clone(&stderr_tail);
            thread::spawn(move || {
                let mut buf = [0u8; 512];
                while let Ok(n) = err_pipe.read(&mut buf) {
                    if n == 0 { break; }
                    let chunk = String::from_utf8_lossy(&buf[..n]);
                    let mut s = lock(&tail);
                    s.push_str(&chunk);
                    if s.len() > 2048 {
                        let mut start = s.len() - 2048;
                        while start < s.len() && !s.is_char_boundary(start) { start += 1; }
                        s.drain(..start);
                    }
                }
            })
        });
        let (input, requests) = mpsc::channel::<String>();
        let (answers, output) = mpsc::channel();
        thread::spawn(move || {
            for line in requests {
                let write_err = writer
                    .write_all(line.as_bytes())
                    .and_then(|_| writer.write_all(b"\n"))
                    .and_then(|_| writer.flush())
                    .is_err();
                let mut reply_line = String::new();
                if reader.read_line(&mut reply_line).is_err() || reply_line.is_empty() {
                    break;
                }
                let Ok(reply) = serde_json::from_str::<Value>(&reply_line) else { break };
                if !reply["ok"].is_boolean() || answers.send(reply).is_err() || write_err {
                    break;
                }
            }
        });
        Ok(Self { child, input, output, stderr: stderr_tail, err_reader, last: Instant::now() })
    }

    fn stopped_message(&mut self) -> String {
        for _ in 0..6 {
            if matches!(self.child.try_wait(), Ok(Some(_))) { break; }
            thread::sleep(Duration::from_millis(25));
        }
        if let Some(reader) = self.err_reader.take() {
            let until = Instant::now() + Duration::from_millis(250);
            while !reader.is_finished() && Instant::now() < until {
                thread::sleep(Duration::from_millis(10));
            }
            if reader.is_finished() {
                let _ = reader.join();
            }
        }
        let detail = {
            let raw = lock(&self.stderr);
            raw.lines().rev().find(|l| !l.trim().is_empty()).map(|l| l.trim().chars().take(260).collect::<String>())
        };
        if let Some(line) = detail {
            return format!("Caramel-2 stopped unexpectedly: {line}");
        }
        "Caramel-2 stopped unexpectedly. Try again.".into()
    }

    fn call(&mut self, req: &Value, timeout: Duration) -> Result<Value, String> {
        let line = serde_json::to_string(req).map_err(|e| e.to_string())?;
        if self.input.send(line).is_err() {
            return Err(self.stopped_message());
        }
        let reply = match self.output.recv_timeout(timeout) {
            Ok(v) => v,
            Err(mpsc::RecvTimeoutError::Timeout) => return Err("Caramel-2 took too long to generate speech.".into()),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(self.stopped_message()),
        };
        self.last = Instant::now();
        Ok(reply)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        crate::promo::kill_tree(&mut self.child);
        let _ = self.child.wait();
        procs::forget(self.child.id());
    }
}

fn reap_after(slot: &mut Option<Worker>, pid: u32, now: Instant) -> Option<Duration> {
    let worker = slot.as_ref().filter(|w| w.child.id() == pid)?;
    let delay = IDLE.saturating_sub(now.saturating_duration_since(worker.last));
    if delay.is_zero() {
        *slot = None;
        return None;
    }
    Some(delay)
}

fn ready(slot: &mut Option<Worker>, onnx: bool) -> Result<&mut Worker, String> {
    if slot.as_mut().is_some_and(|w| matches!(w.child.try_wait(), Ok(None))) {
        let w = slot.as_mut().unwrap();
        w.last = Instant::now();
        return Ok(w);
    }
    let cmd = if onnx {
        supertonic_command("--serve")?
    } else {
        paths::cli(&["tts", "serve", "--data", &dir().display().to_string()])
    };
    let worker = Worker::spawn(cmd)?;
    let pid = worker.child.id();
    thread::spawn(move || {
        let mut delay = Some(IDLE);
        while let Some(wait) = delay {
            thread::sleep(wait);
            delay = reap_after(&mut lock(if onnx { &ONNX_WORKER } else { &WORKER }), pid, Instant::now());
        }
    });
    Ok(slot.insert(worker))
}

/// Validated synthesis request parameters.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SpeakReq {
    pub text: String,
    pub voice: String,
    pub tone: String,
    pub seed: i64,
    pub steps: u8,
    pub best_of: u8,
}

pub(crate) fn validate_speak(body: &Value, defaults: &TtsSettings) -> Result<SpeakReq, String> {
    let text = body["text"].as_str().unwrap_or("").trim().to_string();
    if text.is_empty() {
        return Err("There is no text to speak.".into());
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(format!("Text is too long (max {MAX_TEXT_CHARS} characters)."));
    }
    let default_voice = if SUPERTONIC.contains(&defaults.voice.as_str()) || VOICES.contains(&defaults.voice.as_str()) || is_elevenlabs_voice(&defaults.voice) {
        defaults.voice.as_str()
    } else {
        VOICES[0]
    };
    let voice = match body.get("voice").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) if SUPERTONIC.contains(&v) || VOICES.contains(&v) || is_elevenlabs_voice(v) => v.to_string(),
        Some(v) => return Err(format!("Unknown voice '{v}'. Choose from: supertonic-0..9, {}, or an elevenlabs:<id> voice.", VOICES.join(", "))),
        None => default_voice.to_string(),
    };
    let tone = match body.get("tone").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
        Some(t) if TONES.contains(&t) => t.to_string(),
        Some(t) => return Err(format!("Unknown tone '{t}'. Choose from: {}.", TONES.join(", "))),
        None => defaults.tone.clone(),
    };
    let seed = body.get("seed").and_then(Value::as_i64).unwrap_or(697);
    let steps = body.get("steps").and_then(Value::as_u64).unwrap_or(16).clamp(2, 32) as u8;
    let best_of = body.get("best_of").and_then(Value::as_u64).unwrap_or(defaults.best_of as u64).clamp(1, 4) as u8;
    Ok(SpeakReq { text, voice, tone, seed, steps, best_of })
}

/// POST /api/tts/speak {text, voice?, tone?, seed?, steps?, best_of?}
pub fn speak(body: &Value) -> Value {
    let req = match validate_speak(body, &settings()) {
        Ok(r) => r,
        Err(e) => return json!({"ok": false, "error": e}),
    };
    if is_elevenlabs_voice(&req.voice) {
        return speak_elevenlabs(&req);
    }
    let onnx = SUPERTONIC.contains(&req.voice.as_str());
    if onnx && !supertonic_ready() {
        let s = lock(&SUPERTONIC_SETUP);
        if s.running {
            return json!({"ok":false,"downloading":true,"step":s.step,"fraction":s.fraction,"error":"Supertonic 3 is installing."});
        }
        return json!({"ok":false,"needs_install":true,"error":"Install the Shorts engine and Supertonic 3 voice pack."});
    }
    if !onnx {
        let s = lock(&SETUP);
        if s.running {
            return json!({"ok": false, "downloading": true, "step": s.step, "fraction": s.fraction, "error": "Caramel-2 is installing."});
        }
    }
    if !onnx && !weights_present() {
        return json!({
            "ok": false,
            "needs_install": true,
            "error": "Caramel-2 is not installed yet. Install it in Settings -> Computers & Tools -> Shorts & Voice."
        });
    }

    let tmp_dir = paths::work("tts-tmp");
    let _ = fs::create_dir_all(&tmp_dir);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let out_wav = tmp_dir.join(format!("speech-{}-{seq}.wav", std::process::id()));
    let payload = json!({
        "text": req.text,
        "voice": req.voice,
        "tone": req.tone,
        "seed": req.seed,
        "steps": req.steps,
        "best_of": req.best_of,
        "out": out_wav.display().to_string(),
    });

    let reply = {
        let mut slot = lock(if onnx { &ONNX_WORKER } else { &WORKER });
        match ready(&mut slot, onnx).and_then(|w| w.call(&payload, SYNTH_WAIT)) {
            Ok(v) => v,
            Err(e) => {
                *slot = None;
                let _ = fs::remove_file(&out_wav);
                if onnx { return json!({"ok":false,"error":e.replace("Caramel-2","Supertonic 3")}); }
                let needs_install = e.contains("No Caramel-2 backend") || e.contains("not installed") || e.contains("needs repair");
                if needs_install {
                    invalidate_probe();
                }
                return json!({"ok": false, "needs_install": needs_install, "error": e});
            }
        }
    };

    if reply["ok"] != true {
        let _ = fs::remove_file(&out_wav);
        let msg = reply["error"].as_str().unwrap_or("The selected voice failed to generate speech.");
        let needs_install = msg.contains("needs installation") || msg.contains("No Caramel-2 backend") || msg.contains("not installed") || msg.contains("needs repair");
        if needs_install {
            invalidate_probe();
        }
        return json!({"ok": false, "needs_install": needs_install, "error": msg});
    }

    let bytes = match fs::read(&out_wav) {
        Ok(b) if b.len() > 44 => b,
        _ => {
            let _ = fs::remove_file(&out_wav);
            return json!({"ok": false, "error": "The voice engine finished without producing audio."});
        }
    };
    let _ = fs::remove_file(&out_wav);

    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    json!({
        "ok": true,
        "audio_base64": b64,
        "mime": "audio/wav",
        "duration": reply["duration"],
        "took": reply["took"],
        "sample_rate": reply["sample_rate"].as_u64().unwrap_or(SAMPLE_RATE as u64),
        "voice": req.voice,
        "tone": req.tone,
        "backend": reply["backend"],
    })
}

/// POST /api/tts/remove — stop any Caramel-2 worker/setup and delete local weights + venv (~2.4 GB).
pub fn remove() -> Value {
    stop_engine(false);
    let target = dir().join(MODEL_ID);
    if target.exists()
        && let Err(e) = fs::remove_dir_all(&target)
    {
        return json!({"ok": false, "error": format!("Could not remove Caramel-2 files: {e}")});
    }
    invalidate_probe();
    BUS.put("tts", json!({"removed": true, "ready": false}));
    status()
}

/// Keep the two installers and their worker lifetimes independent.
pub fn stop() {
    stop_engine(false);
    stop_engine(true);
}

fn stop_engine(onnx: bool) {
    {
        let mut s = lock(setup_state(onnx));
        if let Some(c) = s.child.as_mut() {
            crate::promo::kill_tree(c);
        }
        s.stopping = s.running;
        s.running = false;
        s.step.clear();
        s.fraction = 0.0;
        s.error.clear();
    }
    *lock(if onnx { &ONNX_WORKER } else { &WORKER }) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_present_requires_all_five_nonempty_files() {
        let data = paths::test_dir("tts-weights");
        let _ = fs::remove_dir_all(&data);
        assert!(!weights_present_in(&data));
        let w = data.join(MODEL_ID).join("weights");
        fs::create_dir_all(&w).unwrap();
        for f in &WEIGHT_FILES[..4] {
            fs::write(w.join(f), b"data").unwrap();
        }
        fs::write(w.join(WEIGHT_FILES[4]), b"").unwrap();
        assert!(!weights_present_in(&data), "empty safetensors file must not count as ready");
        fs::write(w.join(WEIGHT_FILES[4]), b"voices").unwrap();
        assert!(weights_present_in(&data));
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn settings_from_uses_defaults_and_rejects_invalid_values() {
        let mut cfg = Map::new();
        assert_eq!(settings_from(&cfg), TtsSettings::default());
        cfg.insert(KEY_VOICE.into(), json!("caramel-2-male"));
        cfg.insert(KEY_TONE.into(), json!("excited"));
        cfg.insert(KEY_BEST_OF.into(), json!(1));
        cfg.insert(KEY_SPEAK_REPLIES.into(), json!(true));
        assert_eq!(
            settings_from(&cfg),
            TtsSettings { voice: "caramel-2-male".into(), tone: "excited".into(), best_of: 1, speak_replies: true }
        );
        cfg.insert(KEY_VOICE.into(), json!("invalid-voice"));
        cfg.insert(KEY_TONE.into(), json!("whispering"));
        cfg.insert(KEY_BEST_OF.into(), json!(99));
        let parsed = settings_from(&cfg);
        assert_eq!(parsed.voice, "caramel-2-female");
        assert_eq!(parsed.tone, "normal");
        assert_eq!(parsed.best_of, 4);
    }

    #[test]
    fn installers_are_independent() {
        assert!(!std::ptr::eq(setup_state(true), setup_state(false)));
        assert!(begin_setup(true));
        assert!(!begin_setup(true));
        assert!(begin_setup(false));
        stop_engine(false);
        assert!(lock(&SUPERTONIC_SETUP).running);
        stop_engine(true);
    }

    #[test]
    fn remove_supertonic_rejects_traversal_and_symlinks() {
        let root = paths::test_dir("tts-rm-supertonic");
        let _ = fs::remove_dir_all(&root);
        let voices = root.join("voices");
        let pack = voices.join("supertonic-pack");
        let outside = root.join("outside");
        fs::create_dir_all(&pack).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(pack.join("a.onnx"), b"1").unwrap();
        fs::write(outside.join("keep.txt"), b"keep").unwrap();

        assert!(remove_supertonic_in(&root, "../outside").is_err());
        assert!(remove_supertonic_in(&root, "").is_err());
        assert!(remove_supertonic_in(&root, "a/b").is_err());
        remove_supertonic_in(&root, "supertonic-pack").unwrap();
        assert!(!pack.exists());
        assert!(outside.join("keep.txt").is_file());

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, &pack).unwrap();
            assert!(remove_supertonic_in(&root, "supertonic-pack").is_err());
            assert!(outside.join("keep.txt").is_file());
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn supertonic_routes_only_known_speakers() {
        let mut defaults = TtsSettings::default();
        for voice in SUPERTONIC {
            defaults.voice = voice.into();
            assert_eq!(validate_speak(&json!({"text":"hello"}), &defaults).unwrap().voice, voice);
            assert!(is_valid_voice(voice));
        }
        assert!(validate_speak(&json!({"text":"hi","voice":"supertonic-10"}), &defaults).is_err());
    }

    #[test]
    #[ignore = "requires installed Shorts engine and Supertonic 3 pack"]
    fn supertonic_local_preview() {
        assert!(supertonic_ready());
        for voice in ["supertonic-0","supertonic-5"] {
            let r = speak(&json!({"text":"Every sound has a shape. Let’s hear yours.", "voice":voice}));
            assert_eq!(r["ok"], true, "{}", r["error"]);
            assert_eq!(r["sample_rate"], 44100);
            assert_eq!(r["backend"], "supertonic-3-onnx");
            let wave = base64::engine::general_purpose::STANDARD.decode(r["audio_base64"].as_str().unwrap()).unwrap();
            assert_eq!(&wave[..4],b"RIFF");
            assert!(wave.len() > 88000);
        }
        stop();
    }

    #[test]
    fn validate_speak_enforces_bounds_and_defaults() {
        let defaults = TtsSettings { voice: "caramel-2-male".into(), tone: "happy".into(), best_of: 2, speak_replies: false };
        assert!(validate_speak(&json!({"text": "   "}), &defaults).is_err());
        assert!(validate_speak(&json!({"text": "a".repeat(MAX_TEXT_CHARS + 1)}), &defaults).is_err());
        assert!(validate_speak(&json!({"text": "hi", "voice": "bogus"}), &defaults).is_err());
        assert!(validate_speak(&json!({"text": "hi", "tone": "angry"}), &defaults).is_err());

        let req = validate_speak(&json!({"text": "  Hey <p:200> there! "}), &defaults).unwrap();
        assert_eq!(req.text, "Hey <p:200> there!");
        assert_eq!(req.voice, "caramel-2-male");
        assert_eq!(req.tone, "happy");
        assert_eq!(req.best_of, 2);
        assert_eq!(req.steps, 16);

        let clamped = validate_speak(&json!({"text": "hi", "steps": 1, "best_of": 99, "seed": 42}), &defaults).unwrap();
        assert_eq!((clamped.steps, clamped.best_of, clamped.seed), (2, 4, 42));

        // Non-Caramel default voice falls back to caramel-2-female for /api/tts/speak
        let kokoro_def = TtsSettings { voice: "af_heart".into(), ..Default::default() };
        assert_eq!(validate_speak(&json!({"text": "hi"}), &kokoro_def).unwrap().voice, "caramel-2-female");
    }

    #[cfg(unix)]
    #[test]
    fn warm_worker_serves_successive_requests_and_times_out() {
        let mut c = Command::new("python3");
        c.args(["-c", r#"
import sys, json, time
for i, line in enumerate(sys.stdin):
    req = json.loads(line)
    if i == 2:
        time.sleep(5)
    print(json.dumps({"ok": True, "echo": req["text"], "n": i}), flush=True)
"#]);
        let mut w = Worker::spawn(c).unwrap();
        let r0 = w.call(&json!({"text": "one"}), Duration::from_secs(5)).unwrap();
        assert_eq!((r0["echo"].as_str(), r0["n"].as_i64()), (Some("one"), Some(0)));
        let r1 = w.call(&json!({"text": "two"}), Duration::from_secs(5)).unwrap();
        assert_eq!((r1["echo"].as_str(), r1["n"].as_i64()), (Some("two"), Some(1)));
        assert!(w.call(&json!({"text": "slow"}), Duration::from_millis(100)).unwrap_err().contains("too long"));
    }

    #[cfg(unix)]
    #[test]
    fn idle_timer_reaps_only_matching_pid() {
        let mut c = Command::new("python3");
        c.args(["-c", "import sys; sys.stdin.read()"]);
        let w = Worker::spawn(c).unwrap();
        let pid = w.child.id();
        let now = w.last;
        let mut slot = Some(w);
        assert_eq!(reap_after(&mut slot, pid + 1, now + IDLE), None);
        assert!(slot.is_some());
        assert_eq!(reap_after(&mut slot, pid, now), Some(IDLE));
        assert_eq!(reap_after(&mut slot, pid, now + IDLE), None);
        assert!(slot.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn worker_captures_startup_json_error_even_after_early_exit() {
        let mut c = Command::new("python3");
        c.args(["-c", r#"import json, sys; print(json.dumps({"ok": False, "error": "Caramel-2 runtime needs repair."}), flush=True); sys.exit(1)"#]);
        let mut w = Worker::spawn(c).unwrap();
        // Let the child print its startup error and exit before we write to stdin (triggers EPIPE on write_all).
        thread::sleep(Duration::from_millis(120));
        let r = w.call(&json!({"text": "hello"}), Duration::from_secs(5)).unwrap();
        assert_eq!(r["ok"], false);
        assert!(r["error"].as_str().unwrap_or("").contains("needs repair"), "{r}");
    }

    #[test]
    fn elevenlabs_validation_masking_and_pauses() {
        assert!(is_elevenlabs_voice("elevenlabs:21m00Tcm4TlvDq8ikWAM"));
        assert!(!is_elevenlabs_voice("elevenlabs:../bad"));
        assert!(!is_elevenlabs_voice("elevenlabs:ab"));
        assert_eq!(mask_api_key("sk_1234567890abcdef"), "sk_…cdef");
        assert_eq!(mask_api_key("short"), "••••");
        assert_eq!(
            elevenlabs_pause_text("Wait <p:200> then <p:500> drop <p:900> now."),
            r#"Wait <break time="0.2s" /> then <break time="0.5s" /> drop <break time="0.9s" /> now."#
        );

        let dir = paths::test_dir("tts-el-status");
        let _ = fs::remove_dir_all(&dir);
        let f = dir.join("elevenlabs.json");
        let empty = elevenlabs_status_in(&f, None);
        assert_eq!(empty["connected"], false);
        assert!(empty.get("api_key").is_none());

        let mut store = Map::new();
        store.insert("api_key".into(), json!("sk_secret_live_key_9999"));
        store.insert("model_id".into(), json!("eleven_flash_v2_5"));
        store.insert("tier".into(), json!("creator"));
        store.insert("voices".into(), json!([{"id": "elevenlabs:21m00Tcm4TlvDq8ikWAM", "label": "ElevenLabs · Rachel", "engine": "elevenlabs"}]));
        write_el_store(&f, &store).unwrap();
        let st = elevenlabs_status_in(&f, None);
        assert_eq!(st["connected"], true);
        assert_eq!(st["source"], "saved");
        assert_eq!(st["key_hint"], "sk_…9999");
        assert_eq!(st["model_id"], "eleven_flash_v2_5");
        assert_eq!(st["voice_count"], 1);
        assert!(!st.to_string().contains("sk_secret_live_key_9999"), "raw ElevenLabs key must never leak in status");

        let mut cfg = Map::new();
        cfg.insert(KEY_VOICE.into(), json!("elevenlabs:21m00Tcm4TlvDq8ikWAM"));
        let parsed = settings_from(&cfg);
        assert_eq!(parsed.voice, "elevenlabs:21m00Tcm4TlvDq8ikWAM");
        let req = validate_speak(&json!({"text": "Hello"}), &parsed).unwrap();
        assert_eq!(req.voice, "elevenlabs:21m00Tcm4TlvDq8ikWAM");
        let _ = fs::remove_dir_all(&dir);
    }
}
