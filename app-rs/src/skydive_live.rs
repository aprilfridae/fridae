//! Model-agnostic Live Video + Audio WebSocket engine for Fridae Computer Use.
//!
//! Supports ANY model or provider that exposes a bidirectional Live/Realtime WebSocket:
//! - Google Gemini Live API (`BidiGenerateContent`: `gemini-*-live*`, `gemini-2.5-flash-native-audio*`, `gemini-2.0-flash-exp`, etc.)
//! - OpenAI Realtime API & compatible sockets (`gpt-realtime*`, `gpt-4o-realtime*`, Azure/xAI/vLLM Realtime endpoints)
//! - Any custom `wss://` or loopback `ws://` endpoint implementing either wire protocol.
//!
//! Uses a zero-extra-crate RFC 6455 client over `TcpStream` + `native-tls`, streams change-gated
//! JPEG frames (strictly capped <= 1 fps) and PCM16 audio, executes `screen_act` / `screen_guide` /
//! `screen_look` tool calls live, and maintains Gemini Live `contextWindowCompression` +
//! `sessionResumption` handles across 10-minute socket rotations.

use crate::agents::BUS;
use crate::skydive::{self, GuideItem};
use base64::{Engine as _, engine::general_purpose::STANDARD as B64};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{self, Read, Write},
    net::{IpAddr, TcpStream, ToSocketAddrs},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

pub const MAX_LIVE_VIDEO_FPS: f64 = 1.0;
const DEFAULT_GEMINI_LIVE_MODEL: &str = "gemini-2.5-flash-native-audio-preview-12-2025";
const DEFAULT_OPENAI_REALTIME_MODEL: &str = "gpt-realtime";
const GEMINI_LIVE_HOST: &str = "generativelanguage.googleapis.com";
const OPENAI_REALTIME_HOST: &str = "api.openai.com";
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LiveProtocol {
    GeminiLive,
    OpenAiRealtime,
}

impl LiveProtocol {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::GeminiLive => "gemini_live",
            Self::OpenAiRealtime => "openai_realtime",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "gemini" | "gemini_live" | "google" | "bidi" => Some(Self::GeminiLive),
            "openai" | "openai_realtime" | "realtime" | "chatgpt" => Some(Self::OpenAiRealtime),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct LiveTarget {
    pub protocol: LiveProtocol,
    pub model: String,
    pub ws_url: String,
    pub provider: String,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct LiveStatus {
    pub active: bool,
    pub connected: bool,
    pub chat_id: String,
    pub protocol: String,
    pub provider: String,
    pub model: String,
    pub ws_url: String,
    pub fps: f64,
    pub frames_sent: u64,
    pub frames_dropped_rate_limit: u64,
    pub audio_bytes_sent: u64,
    pub reconnects: u32,
    pub last_text: String,
    pub error: String,
}

enum LiveCmd {
    Frame { jpeg: Vec<u8>, ts_ms: u64 },
    Audio { pcm: Vec<u8>, sample_rate: u32 },
    AudioEnd,
    Text(String),
    Stop,
}

struct LiveHandle {
    chat_id: String,
    stop: Arc<AtomicBool>,
    tx: Sender<LiveCmd>,
}

struct LiveManager {
    status: LiveStatus,
    handle: Option<LiveHandle>,
    resumption_handle: Option<String>,
}

static MANAGER: OnceLock<Mutex<LiveManager>> = OnceLock::new();

fn mgr() -> std::sync::MutexGuard<'static, LiveManager> {
    MANAGER
        .get_or_init(|| {
            Mutex::new(LiveManager {
                status: LiveStatus { fps: 1.0, ..Default::default() },
                handle: None,
                resumption_handle: None,
            })
        })
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn emit_live_status(st: &LiveStatus) {
    BUS.put("skydive_live", json!({ "live": st }));
}

pub fn status() -> LiveStatus {
    mgr().status.clone()
}

/// Inspect whether a model name, AI provider, or custom WebSocket URL supports true Live video streaming.
pub fn resolve_live_target(
    chat_ai: &str,
    chat_model: &str,
    custom_ws_url: &str,
    custom_protocol: &str,
    custom_model: &str,
) -> Option<LiveTarget> {
    let url_trim = custom_ws_url.trim();
    let model_hint = if !custom_model.trim().is_empty() {
        custom_model.trim().to_string()
    } else {
        chat_model.trim().to_string()
    };
    let model_lc = model_hint.to_ascii_lowercase();
    let ai_lc = chat_ai.trim().to_ascii_lowercase();

    // 1. Explicit custom WebSocket URL: any model/provider exposing a compatible socket works.
    if !url_trim.is_empty() {
        let proto = LiveProtocol::parse(custom_protocol).unwrap_or_else(|| {
            if url_trim.to_ascii_lowercase().contains("bidigeneratecontent")
                || url_trim.to_ascii_lowercase().contains("generativelanguage")
                || model_lc.contains("gemini")
            {
                LiveProtocol::GeminiLive
            } else {
                LiveProtocol::OpenAiRealtime
            }
        });
        let model = if !model_hint.is_empty() {
            model_hint
        } else if proto == LiveProtocol::GeminiLive {
            DEFAULT_GEMINI_LIVE_MODEL.to_string()
        } else {
            DEFAULT_OPENAI_REALTIME_MODEL.to_string()
        };
        let ws_url = normalize_ws_url(url_trim, proto, &model).ok()?;
        return Some(LiveTarget {
            protocol: proto,
            model,
            ws_url,
            provider: "custom".into(),
        });
    }

    // 2. Explicit protocol override or model-name detection (model-agnostic across providers).
    let explicit_proto = LiveProtocol::parse(custom_protocol);
    let is_gemini_live_model = model_lc.contains("gemini") && (model_lc.contains("live") || model_lc.contains("native-audio") || model_lc.contains("2.0-flash-exp"));
    let is_openai_rt_model = model_lc.contains("realtime") || model_lc.contains("gpt-realtime");

    if explicit_proto == Some(LiveProtocol::GeminiLive) || is_gemini_live_model || (explicit_proto.is_none() && ai_lc == "gemini") {
        let model = if is_gemini_live_model {
            model_hint
        } else {
            DEFAULT_GEMINI_LIVE_MODEL.to_string()
        };
        return Some(LiveTarget {
            protocol: LiveProtocol::GeminiLive,
            ws_url: format!("wss://{GEMINI_LIVE_HOST}/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"),
            model,
            provider: "gemini".into(),
        });
    }

    if explicit_proto == Some(LiveProtocol::OpenAiRealtime) || is_openai_rt_model || (explicit_proto.is_none() && (ai_lc == "chatgpt" || ai_lc == "openai")) {
        let model = if is_openai_rt_model {
            model_hint
        } else {
            DEFAULT_OPENAI_REALTIME_MODEL.to_string()
        };
        return Some(LiveTarget {
            protocol: LiveProtocol::OpenAiRealtime,
            ws_url: format!("wss://{OPENAI_REALTIME_HOST}/v1/realtime?model={}", url_encode(&model)),
            model,
            provider: "openai".into(),
        });
    }

    None
}

/// Normalize and validate a `ws://` (loopback only) or `wss://` Live WebSocket URL.
pub fn normalize_ws_url(raw: &str, proto: LiveProtocol, model: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Empty Live WebSocket URL.".into());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) || trimmed.contains(['@', '#']) {
        return Err("Live WebSocket URL cannot contain whitespace, userinfo (@), or fragments.".into());
    }
    let converted = if let Some(rest) = trimmed.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("ws://{rest}")
    } else if trimmed.starts_with("wss://") || trimmed.starts_with("ws://") {
        trimmed.to_string()
    } else {
        return Err("Live WebSocket URL must start with wss://, ws://, https://, or http://.".into());
    };

    let (tls, host, _port, path) = parse_ws_url(&converted)?;
    if !tls && !is_loopback_host(&host) {
        return Err("Unencrypted ws:// Live URLs are only allowed for loopback (127.0.0.1, localhost, [::1]); use wss:// for remote servers.".into());
    }

    match proto {
        LiveProtocol::GeminiLive => {
            if path.contains("BidiGenerateContent") {
                Ok(converted)
            } else {
                let base = converted.trim_end_matches('/');
                Ok(format!("{base}/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent"))
            }
        }
        LiveProtocol::OpenAiRealtime => {
            if path.contains("realtime") {
                if converted.contains("model=") {
                    Ok(converted)
                } else {
                    let sep = if converted.contains('?') { '&' } else { '?' };
                    Ok(format!("{converted}{sep}model={}", url_encode(model)))
                }
            } else {
                let base = converted.trim_end_matches('/');
                Ok(format!("{base}/realtime?model={}", url_encode(model)))
            }
        }
    }
}

fn is_loopback_host(host: &str) -> bool {
    let h = host.trim_matches(['[', ']']).to_ascii_lowercase();
    h == "localhost" || h.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub fn resolve_api_key(proto: LiveProtocol, custom_key: &str) -> String {
    if !custom_key.trim().is_empty() {
        return custom_key.trim().to_string();
    }
    match proto {
        LiveProtocol::GeminiLive => crate::paths::gemini_key(),
        LiveProtocol::OpenAiRealtime => {
            ["OPENAI_API_KEY", "CODEX_API_KEY"]
                .into_iter()
                .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
                .unwrap_or_default()
        }
    }
}

pub fn has_key_for(proto: LiveProtocol, custom_key: &str) -> bool {
    !resolve_api_key(proto, custom_key).is_empty()
}

/// Forward a newly changed JPEG frame from the continuous screen stream to the active Live socket (if any).
pub fn push_stream_frame(chat_id: &str, jpeg: &[u8], ts_ms: u64) {
    let g = mgr();
    let Some(ref h) = g.handle else { return; };
    if !chat_id.is_empty() && h.chat_id != chat_id {
        return;
    }
    let _ = h.tx.send(LiveCmd::Frame { jpeg: jpeg.to_vec(), ts_ms });
}

/// Push a live PCM16 mono audio chunk into the active Live socket.
pub fn push_audio(chat_id: &str, pcm: Vec<u8>, sample_rate: u32) -> Result<(), String> {
    let g = mgr();
    let Some(ref h) = g.handle else {
        return Err("No active Live video session.".into());
    };
    if !chat_id.is_empty() && h.chat_id != chat_id {
        return Err("Live session belongs to a different chat.".into());
    }
    h.tx.send(LiveCmd::Audio { pcm, sample_rate }).map_err(|_| "Live session closed.".to_string())
}

pub fn push_audio_end(chat_id: &str) {
    let g = mgr();
    if let Some(ref h) = g.handle && (chat_id.is_empty() || h.chat_id == chat_id) {
        let _ = h.tx.send(LiveCmd::AudioEnd);
    }
}

/// Send a user text prompt directly over the active Live video WebSocket session.
pub fn send_text(chat_id: &str, text: &str) -> Result<(), String> {
    let g = mgr();
    let Some(ref h) = g.handle else {
        return Err("No active Live video session.".into());
    };
    if !chat_id.is_empty() && h.chat_id != chat_id {
        return Err("Live session belongs to a different chat.".into());
    }
    h.tx.send(LiveCmd::Text(text.to_string())).map_err(|_| "Live session closed.".to_string())
}

pub fn stop_session() {
    let old = {
        let mut g = mgr();
        g.status.active = false;
        g.status.connected = false;
        emit_live_status(&g.status);
        g.handle.take()
    };
    if let Some(h) = old {
        h.stop.store(true, Ordering::SeqCst);
        let _ = h.tx.send(LiveCmd::Stop);
    }
}

pub fn is_active_for(chat_id: &str) -> bool {
    let g = mgr();
    g.status.active && g.status.chat_id == chat_id
}

/// Start a persistent Live Video + Audio WebSocket session for `chat_id`.
pub fn start_session(chat_id: &str, chat_ai: &str, chat_model: &str) -> Result<LiveStatus, String> {
    if chat_id.is_empty() {
        return Err("Chat ID is required for Live video streaming.".into());
    }
    let s = skydive::settings();
    if !s.stt_whisper_url.trim().is_empty() {
        return Err("Live video/voice socket is disabled while local-only Whisper URL is set so audio stays local.".into());
    }
    let Some(target) = resolve_live_target(chat_ai, chat_model, &s.live_ws_url, &s.live_protocol, &s.live_model) else {
        return Err("This model does not expose a Live WebSocket; using continuous change-gated screen stream instead. Set a Gemini Live / OpenAI Realtime model or custom Live WebSocket URL in Settings.".into());
    };
    let key = resolve_api_key(target.protocol, &s.live_api_key);
    let is_local = parse_ws_url(&target.ws_url).is_ok_and(|(tls, host, _, _)| !tls && is_loopback_host(&host));
    if key.is_empty() && !is_local {
        let env_hint = match target.protocol {
            LiveProtocol::GeminiLive => "GEMINI_API_KEY (or set Gemini API key in Settings)",
            LiveProtocol::OpenAiRealtime => "OPENAI_API_KEY (or set Live API key in Settings)",
        };
        return Err(format!("Missing API key for {} Live socket: configure {env_hint}.", target.provider));
    }

    stop_session();
    let fps = s.stream_fps.clamp(0.25, MAX_LIVE_VIDEO_FPS);
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel::<LiveCmd>();
    let st = LiveStatus {
        active: true,
        connected: false,
        chat_id: chat_id.to_string(),
        protocol: target.protocol.as_str().into(),
        provider: target.provider.clone(),
        model: target.model.clone(),
        ws_url: redact_url(&target.ws_url),
        fps,
        frames_sent: 0,
        frames_dropped_rate_limit: 0,
        audio_bytes_sent: 0,
        reconnects: 0,
        last_text: String::new(),
        error: String::new(),
    };
    {
        let mut g = mgr();
        g.status = st.clone();
        g.handle = Some(LiveHandle { chat_id: chat_id.to_string(), stop: stop.clone(), tx });
        emit_live_status(&g.status);
    }

    let cid = chat_id.to_string();
    thread::spawn(move || {
        run_live_loop(cid, target, key, fps, stop, rx);
    });
    Ok(st)
}

fn redact_url(url: &str) -> String {
    if let Some((base, _)) = url.split_once("key=") {
        format!("{base}key=[redacted]")
    } else {
        url.to_string()
    }
}

fn live_system_prompt(chat_id: &str) -> String {
    let base = skydive::prompt_context_for_chat(chat_id).unwrap_or_default();
    format!(
        "{base}\nYou are in a live continuous video + voice session watching the user's screen in real time. Be concise, act cleanly with `screen_act` or highlight with `screen_guide`, and stop immediately if the user interrupts."
    )
}

fn live_tool_declarations(proto: LiveProtocol) -> Value {
    let tools = [
        (
            "screen_look",
            "Read the latest buffered screen frame and active window list.",
            json!({ "type": "object", "properties": { "fresh": { "type": "boolean" } } }),
        ),
        (
            "screen_act",
            "Run one-command-per-line computer-use actions (`click X Y`, `double X Y`, `right X Y`, `drag X1 Y1 X2 Y2`, `scroll X Y DX DY`, `type \"text\"`, `press cmd+l`, `open \"App\"`, `wait MS`).",
            json!({
                "type": "object",
                "properties": { "commands": { "type": "array", "items": { "type": "string" } } },
                "required": ["commands"]
            }),
        ),
        (
            "screen_guide",
            "Show click-through Guide boxes, arrows, steps, or answer cards on screen without clicking.",
            json!({
                "type": "object",
                "properties": {
                    "clear": { "type": "boolean" },
                    "answer": { "type": "string" },
                    "items": { "type": "array", "items": { "type": "object" } }
                }
            }),
        ),
    ];
    match proto {
        LiveProtocol::GeminiLive => json!([{
            "functionDeclarations": tools.iter().map(|(n, d, p)| json!({ "name": n, "description": d, "parameters": p })).collect::<Vec<_>>()
        }]),
        LiveProtocol::OpenAiRealtime => json!(tools.iter().map(|(n, d, p)| json!({
            "type": "function", "name": n, "description": d, "parameters": p
        })).collect::<Vec<_>>()),
    }
}

pub fn build_gemini_setup_payload(model: &str, system_instruction: &str, resumption_handle: Option<&str>) -> Value {
    let model_resource = if model.starts_with("models/") {
        model.to_string()
    } else {
        format!("models/{model}")
    };
    let mut setup = json!({
        "model": model_resource,
        "generationConfig": { "responseModalities": ["TEXT"] },
        "systemInstruction": { "parts": [{ "text": system_instruction }] },
        "tools": live_tool_declarations(LiveProtocol::GeminiLive),
        "outputAudioTranscription": {},
        "realtimeInputConfig": { "activityHandling": "START_OF_ACTIVITY_INTERRUPTS" },
        "contextWindowCompression": { "slidingWindow": {} },
        "sessionResumption": resumption_handle.map(|h| json!({"handle": h})).unwrap_or_else(|| json!({})),
    });
    if model.to_ascii_lowercase().contains("native-audio") || model.to_ascii_lowercase().contains("gemini-4-live") {
        setup["generationConfig"]["responseModalities"] = json!(["AUDIO"]);
    }
    json!({ "setup": setup })
}

pub fn build_openai_session_update(system_instruction: &str) -> Value {
    json!({
        "type": "session.update",
        "session": {
            "type": "realtime",
            "output_modalities": ["text"],
            "instructions": system_instruction,
            "tools": live_tool_declarations(LiveProtocol::OpenAiRealtime),
            "audio": {
                "input": {
                    "turn_detection": null,
                    "format": { "type": "audio/pcm", "rate": 24000 }
                }
            }
        }
    })
}

fn execute_live_tool(chat_id: &str, name: &str, args: &Value) -> Value {
    match name {
        "screen_look" => {
            let fresh = args["fresh"].as_bool().unwrap_or(false);
            if fresh {
                skydive::capture_screen(chat_id)
            } else {
                skydive::look_buffered(chat_id, 1, false)
            }
        }
        "screen_act" => {
            let cmds: Vec<String> = args["commands"]
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            match skydive::run_actions(chat_id, &cmds) {
                Ok(v) => v,
                Err(e) => json!({ "ok": false, "error": e }),
            }
        }
        "screen_guide" => {
            let clear = args["clear"].as_bool().unwrap_or(false);
            let mut items = Vec::new();
            if let Some(arr) = args["items"].as_array() {
                for v in arr {
                    items.push(GuideItem {
                        id: v["id"].as_str().unwrap_or("").into(),
                        kind: v["kind"].as_str().unwrap_or("box").into(),
                        x: v["x"].as_f64().unwrap_or(0.0),
                        y: v["y"].as_f64().unwrap_or(0.0),
                        w: v["w"].as_f64().unwrap_or(0.0),
                        h: v["h"].as_f64().unwrap_or(0.0),
                        x2: v["x2"].as_f64().unwrap_or(0.0),
                        y2: v["y2"].as_f64().unwrap_or(0.0),
                        num: v["num"].as_u64().unwrap_or(0) as u32,
                        text: v["text"].as_str().unwrap_or("").into(),
                    });
                }
            }
            if let Some(ans) = args["answer"].as_str().filter(|s| !s.trim().is_empty()) {
                items.push(GuideItem {
                    id: String::new(),
                    kind: "answer".into(),
                    x: 0.0, y: 0.0, w: 0.0, h: 0.0, x2: 0.0, y2: 0.0, num: 0,
                    text: ans.trim().to_string(),
                });
            }
            if clear && items.is_empty() {
                skydive::clear_guide();
                json!({ "ok": true, "cleared": true })
            } else {
                let active = skydive::add_guide_items(items, clear);
                json!({ "ok": true, "items": active })
            }
        }
        other => json!({ "ok": false, "error": format!("Unknown live tool '{other}'") }),
    }
}

fn run_live_loop(
    chat_id: String,
    target: LiveTarget,
    api_key: String,
    fps: f64,
    stop: Arc<AtomicBool>,
    rx: Receiver<LiveCmd>,
) {
    let min_interval = Duration::from_secs_f64(1.0 / fps.clamp(0.25, MAX_LIVE_VIDEO_FPS));
    let mut last_frame_at: Option<Instant> = None;

    let headers: Vec<(&str, String)> = match target.protocol {
        LiveProtocol::GeminiLive => {
            if api_key.is_empty() { vec![] } else { vec![("x-goog-api-key", api_key.clone())] }
        }
        LiveProtocol::OpenAiRealtime => {
            if api_key.is_empty() {
                vec![]
            } else {
                vec![
                    ("Authorization", format!("Bearer {api_key}")),
                    ("OpenAI-Beta", "realtime=v1".into()),
                ]
            }
        }
    };

    let mut ws = match WsClient::connect(&target.ws_url, &headers) {
        Ok(c) => c,
        Err(e) => {
            let mut g = mgr();
            g.status.active = false;
            g.status.connected = false;
            g.status.error = e;
            emit_live_status(&g.status);
            return;
        }
    };

    let sys = live_system_prompt(&chat_id);
    let init_msg = match target.protocol {
        LiveProtocol::GeminiLive => {
            let handle = mgr().resumption_handle.clone();
            build_gemini_setup_payload(&target.model, &sys, handle.as_deref())
        }
        LiveProtocol::OpenAiRealtime => build_openai_session_update(&sys),
    };
    if let Err(e) = ws.send_text(&init_msg.to_string()) {
        let mut g = mgr();
        g.status.active = false;
        g.status.connected = false;
        g.status.error = format!("Live handshake failed: {e}");
        emit_live_status(&g.status);
        return;
    }

    {
        let mut g = mgr();
        g.status.connected = true;
        g.status.error.clear();
        emit_live_status(&g.status);
    }

    // Seed socket immediately with the newest buffered screen frame if available.
    if let Some((jpeg, ts_ms)) = skydive::latest_stream_frame_bytes(&chat_id) {
        let _ = send_live_frame(&mut ws, target.protocol, &jpeg, ts_ms, &mut last_frame_at, min_interval);
    }

    let mut text_buf = String::new();
    while !stop.load(Ordering::SeqCst) {
        // Drain pending outbound commands (frames, audio, user text, stop).
        loop {
            match rx.try_recv() {
                Ok(LiveCmd::Stop) => {
                    let _ = ws.send_close();
                    stop.store(true, Ordering::SeqCst);
                    break;
                }
                Ok(LiveCmd::Frame { jpeg, ts_ms }) => {
                    if let Err(e) = send_live_frame(&mut ws, target.protocol, &jpeg, ts_ms, &mut last_frame_at, min_interval) {
                        set_live_error(&e);
                        stop.store(true, Ordering::SeqCst);
                        break;
                    }
                }
                Ok(LiveCmd::Audio { pcm, sample_rate }) => {
                    if !pcm.is_empty() {
                        let payload = match target.protocol {
                            LiveProtocol::GeminiLive => json!({
                                "realtimeInput": {
                                    "audio": {
                                        "mimeType": format!("audio/pcm;rate={sample_rate}"),
                                        "data": B64.encode(&pcm),
                                    }
                                }
                            }),
                            LiveProtocol::OpenAiRealtime => json!({
                                "type": "input_audio_buffer.append",
                                "audio": B64.encode(&pcm),
                            }),
                        };
                        if let Err(e) = ws.send_text(&payload.to_string()) {
                            set_live_error(&e);
                            stop.store(true, Ordering::SeqCst);
                            break;
                        }
                        let mut g = mgr();
                        g.status.audio_bytes_sent += pcm.len() as u64;
                    }
                }
                Ok(LiveCmd::AudioEnd) => {
                    let payload = match target.protocol {
                        LiveProtocol::GeminiLive => json!({ "realtimeInput": { "audioStreamEnd": true } }),
                        LiveProtocol::OpenAiRealtime => json!({ "type": "input_audio_buffer.commit" }),
                    };
                    let _ = ws.send_text(&payload.to_string());
                    if target.protocol == LiveProtocol::OpenAiRealtime {
                        let _ = ws.send_text(&json!({ "type": "response.create" }).to_string());
                    }
                }
                Ok(LiveCmd::Text(prompt)) => {
                    let ok = match target.protocol {
                        LiveProtocol::GeminiLive => ws.send_text(&json!({
                            "clientContent": {
                                "turns": [{ "role": "user", "parts": [{ "text": prompt }] }],
                                "turnComplete": true
                            }
                        }).to_string()),
                        LiveProtocol::OpenAiRealtime => {
                            let r1 = ws.send_text(&json!({
                                "type": "conversation.item.create",
                                "item": {
                                    "type": "message",
                                    "role": "user",
                                    "content": [{ "type": "input_text", "text": prompt }]
                                }
                            }).to_string());
                            r1.and_then(|()| ws.send_text(&json!({ "type": "response.create" }).to_string()))
                        }
                    };
                    if let Err(e) = ok {
                        set_live_error(&e);
                        stop.store(true, Ordering::SeqCst);
                        break;
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    stop.store(true, Ordering::SeqCst);
                    break;
                }
            }
        }
        if stop.load(Ordering::SeqCst) {
            break;
        }

        // Poll inbound WebSocket messages with a short 80 ms timeout so frames/audio never stall.
        match ws.recv_message_timeout(Duration::from_millis(80)) {
            Ok(Some(raw)) => {
                if let Ok(msg) = serde_json::from_str::<Value>(&raw) {
                    handle_server_message(&mut ws, target.protocol, &chat_id, &msg, &mut text_buf);
                }
            }
            Ok(None) => {}
            Err(e) => {
                set_live_error(&e);
                break;
            }
        }
    }

    let mut g = mgr();
    g.status.active = false;
    g.status.connected = false;
    emit_live_status(&g.status);
}

fn set_live_error(e: &str) {
    let mut g = mgr();
    g.status.error = e.to_string();
    emit_live_status(&g.status);
}

fn send_live_frame(
    ws: &mut WsClient,
    proto: LiveProtocol,
    jpeg: &[u8],
    _ts_ms: u64,
    last_frame_at: &mut Option<Instant>,
    min_interval: Duration,
) -> Result<(), String> {
    let now = Instant::now();
    if let Some(prev) = *last_frame_at && now.duration_since(prev) < min_interval {
        mgr().status.frames_dropped_rate_limit += 1;
        return Ok(());
    }
    *last_frame_at = Some(now);
    let b64 = B64.encode(jpeg);
    let payload = match proto {
        LiveProtocol::GeminiLive => json!({
            "realtimeInput": {
                "video": {
                    "mimeType": "image/jpeg",
                    "data": b64,
                }
            }
        }),
        LiveProtocol::OpenAiRealtime => json!({
            "type": "conversation.item.create",
            "item": {
                "type": "message",
                "role": "user",
                "content": [{
                    "type": "input_image",
                    "image_url": format!("data:image/jpeg;base64,{b64}")
                }]
            }
        }),
    };
    ws.send_text(&payload.to_string())?;
    let mut g = mgr();
    g.status.frames_sent += 1;
    emit_live_status(&g.status);
    Ok(())
}

fn handle_server_message(
    ws: &mut WsClient,
    proto: LiveProtocol,
    chat_id: &str,
    msg: &Value,
    text_buf: &mut String,
) {
    match proto {
        LiveProtocol::GeminiLive => {
            if let Some(h) = msg["sessionResumptionUpdate"]["newHandle"].as_str() {
                mgr().resumption_handle = Some(h.to_string());
            }
            if let Some(delta) = msg["serverContent"]["outputTranscription"]["text"].as_str() {
                text_buf.push_str(delta);
                publish_live_delta(chat_id, delta, text_buf);
            }
            if let Some(parts) = msg["serverContent"]["modelTurn"]["parts"].as_array() {
                for p in parts {
                    if let Some(t) = p["text"].as_str() && p["thought"] != true {
                        text_buf.push_str(t);
                        publish_live_delta(chat_id, t, text_buf);
                    }
                }
            }
            if let Some(calls) = msg["toolCall"]["functionCalls"].as_array() {
                let mut responses = Vec::new();
                for fc in calls {
                    let id = fc["id"].as_str().unwrap_or("");
                    let name = fc["name"].as_str().unwrap_or("");
                    let result = execute_live_tool(chat_id, name, &fc["args"]);
                    responses.push(json!({ "id": id, "name": name, "response": result }));
                }
                if !responses.is_empty() {
                    let _ = ws.send_text(&json!({ "toolResponse": { "functionResponses": responses } }).to_string());
                }
            }
            if msg["serverContent"]["turnComplete"] == true && !text_buf.trim().is_empty() {
                let finished = std::mem::take(text_buf);
                BUS.put("skydive_live_text", json!({ "chat": chat_id, "text": finished, "done": true }));
            }
        }
        LiveProtocol::OpenAiRealtime => {
            match msg["type"].as_str().unwrap_or("") {
                "response.output_text.delta" | "response.text.delta" | "response.audio_transcript.delta" => {
                    if let Some(delta) = msg["delta"].as_str() {
                        text_buf.push_str(delta);
                        publish_live_delta(chat_id, delta, text_buf);
                    }
                }
                "response.function_call_arguments.done" => {
                    let call_id = msg["call_id"].as_str().unwrap_or("");
                    let name = msg["name"].as_str().unwrap_or("");
                    let args: Value = msg["arguments"].as_str().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| json!({}));
                    let result = execute_live_tool(chat_id, name, &args);
                    let _ = ws.send_text(&json!({
                        "type": "conversation.item.create",
                        "item": {
                            "type": "function_call_output",
                            "call_id": call_id,
                            "output": result.to_string(),
                        }
                    }).to_string());
                    let _ = ws.send_text(&json!({ "type": "response.create" }).to_string());
                }
                "response.done" => {
                    if !text_buf.trim().is_empty() {
                        let finished = std::mem::take(text_buf);
                        BUS.put("skydive_live_text", json!({ "chat": chat_id, "text": finished, "done": true }));
                    }
                }
                "error" => {
                    let m = msg["error"]["message"].as_str().unwrap_or("Realtime socket error");
                    set_live_error(m);
                }
                _ => {}
            }
        }
    }
}

fn publish_live_delta(chat_id: &str, delta: &str, full: &str) {
    {
        let mut g = mgr();
        g.status.last_text = full.chars().take(180).collect();
    }
    BUS.put("skydive_live_text", json!({ "chat": chat_id, "delta": delta, "done": false }));
}

// --------------------------------------------------------------------------- Minimal RFC 6455 TLS WebSocket Client

enum WsStream {
    Plain(TcpStream),
    Tls(Box<native_tls::TlsStream<TcpStream>>),
}

impl WsStream {
    fn set_read_timeout(&self, dur: Option<Duration>) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.set_read_timeout(dur),
            Self::Tls(s) => s.get_ref().set_read_timeout(dur),
        }
    }
}

impl Read for WsStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(buf),
            Self::Tls(s) => s.read(buf),
        }
    }
}

impl Write for WsStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(buf),
            Self::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::Tls(s) => s.flush(),
        }
    }
}

struct WsClient {
    stream: WsStream,
}

pub fn parse_ws_url(url: &str) -> Result<(bool, String, u16, String), String> {
    let (tls, rest) = if let Some(r) = url.strip_prefix("wss://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("ws://") {
        (false, r)
    } else {
        return Err("WebSocket URL must start with ws:// or wss://.".into());
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/".to_string()),
    };
    let (host, port) = if let Some(after) = authority.strip_prefix('[') {
        let Some((ip, tail)) = after.split_once(']') else {
            return Err("Invalid IPv6 host in WebSocket URL.".into());
        };
        let p = if let Some(ps) = tail.strip_prefix(':') {
            ps.parse::<u16>().map_err(|_| "Invalid port in WebSocket URL.")?
        } else if tail.is_empty() {
            if tls { 443 } else { 80 }
        } else {
            return Err("Invalid IPv6 authority in WebSocket URL.".into());
        };
        (format!("[{ip}]"), p)
    } else if let Some((h, ps)) = authority.split_once(':') {
        let p = ps.parse::<u16>().map_err(|_| "Invalid port in WebSocket URL.")?;
        (h.to_string(), p)
    } else {
        (authority.to_string(), if tls { 443 } else { 80 })
    };
    if host.is_empty() {
        return Err("WebSocket URL missing host.".into());
    }
    Ok((tls, host, port, path))
}

impl WsClient {
    fn connect(url: &str, headers: &[(&str, String)]) -> Result<Self, String> {
        let (tls, host, port, path) = parse_ws_url(url)?;
        let bare_host = host.trim_matches(['[', ']']);
        let addrs: Vec<_> = (bare_host, port)
            .to_socket_addrs()
            .map_err(|e| format!("DNS resolution failed for {bare_host}: {e}"))?
            .collect();
        let addr = addrs.first().ok_or_else(|| format!("No address for {bare_host}"))?;
        let tcp = TcpStream::connect_timeout(addr, Duration::from_secs(12))
            .map_err(|e| format!("Could not connect to {bare_host}:{port}: {e}"))?;
        let _ = tcp.set_write_timeout(Some(Duration::from_secs(15)));
        let _ = tcp.set_read_timeout(Some(Duration::from_secs(15)));

        let mut stream = if tls {
            let connector = native_tls::TlsConnector::new().map_err(|e| format!("TLS init failed: {e}"))?;
            let tls_stream = connector.connect(bare_host, tcp).map_err(|e| format!("TLS handshake failed: {e}"))?;
            WsStream::Tls(Box::new(tls_stream))
        } else {
            WsStream::Plain(tcp)
        };

        let mut key_bytes = [0u8; 16];
        getrandom::fill(&mut key_bytes).map_err(|e| format!("RNG failed: {e}"))?;
        let sec_key = B64.encode(key_bytes);

        let host_hdr = if (tls && port == 443) || (!tls && port == 80) {
            host.clone()
        } else {
            format!("{host}:{port}")
        };
        let mut req = format!(
            "GET {path} HTTP/1.1\r\nHost: {host_hdr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {sec_key}\r\nSec-WebSocket-Version: 13\r\n"
        );
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        stream.write_all(req.as_bytes()).map_err(|e| format!("WS upgrade write failed: {e}"))?;
        stream.flush().map_err(|e| format!("WS upgrade flush failed: {e}"))?;

        let mut resp = Vec::new();
        let mut b = [0u8; 1];
        while !resp.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut b).map_err(|e| format!("WS upgrade read failed: {e}"))?;
            resp.push(b[0]);
            if resp.len() > 16384 {
                return Err("WS upgrade response header too large.".into());
            }
        }
        let head = String::from_utf8_lossy(&resp);
        let status_line = head.lines().next().unwrap_or("");
        if !status_line.contains(" 101 ") {
            return Err(format!("WebSocket upgrade rejected ({status_line})."));
        }
        let expected_accept = ws_accept_key(&sec_key);
        let accept_ok = head.lines().any(|l| {
            let Some((k, v)) = l.split_once(':') else { return false; };
            k.trim().eq_ignore_ascii_case("sec-websocket-accept") && v.trim() == expected_accept
        });
        if !accept_ok {
            return Err("WebSocket Sec-WebSocket-Accept mismatch.".into());
        }
        Ok(Self { stream })
    }

    fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<(), String> {
        let mut mask = [0u8; 4];
        getrandom::fill(&mut mask).map_err(|e| format!("RNG failed: {e}"))?;
        let mut frame = Vec::with_capacity(14 + payload.len());
        frame.push(0x80 | (opcode & 0x0f));
        let len = payload.len();
        if len < 126 {
            frame.push(0x80 | (len as u8));
        } else if len <= 65535 {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        frame.extend_from_slice(&mask);
        for (i, &byte) in payload.iter().enumerate() {
            frame.push(byte ^ mask[i & 3]);
        }
        self.stream.write_all(&frame).map_err(|e| format!("WS send failed: {e}"))?;
        self.stream.flush().map_err(|e| format!("WS flush failed: {e}"))
    }

    fn send_text(&mut self, text: &str) -> Result<(), String> {
        self.send_frame(0x1, text.as_bytes())
    }

    fn send_close(&mut self) -> Result<(), String> {
        self.send_frame(0x8, &[])
    }

    fn recv_message_timeout(&mut self, timeout: Duration) -> Result<Option<String>, String> {
        let _ = self.stream.set_read_timeout(Some(timeout));
        let mut acc = Vec::new();
        loop {
            let mut hdr = [0u8; 2];
            match self.stream.read_exact(&mut hdr) {
                Ok(()) => {}
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    if acc.is_empty() {
                        return Ok(None);
                    }
                    continue;
                }
                Err(e) => return Err(format!("WS read failed: {e}")),
            }
            let _ = self.stream.set_read_timeout(Some(Duration::from_secs(15)));
            let fin = (hdr[0] & 0x80) != 0;
            let opcode = hdr[0] & 0x0f;
            let masked = (hdr[1] & 0x80) != 0;
            let mut len = (hdr[1] & 0x7f) as u64;
            if len == 126 {
                let mut ext = [0u8; 2];
                self.stream.read_exact(&mut ext).map_err(|e| format!("WS len16 read failed: {e}"))?;
                len = u16::from_be_bytes(ext) as u64;
            } else if len == 127 {
                let mut ext = [0u8; 8];
                self.stream.read_exact(&mut ext).map_err(|e| format!("WS len64 read failed: {e}"))?;
                len = u64::from_be_bytes(ext);
            }
            if len > 16 * 1024 * 1024 {
                return Err("WS frame exceeded 16 MB safety limit.".into());
            }
            let mut mask = [0u8; 4];
            if masked {
                self.stream.read_exact(&mut mask).map_err(|e| format!("WS mask read failed: {e}"))?;
            }
            let mut data = vec![0u8; len as usize];
            if len > 0 {
                self.stream.read_exact(&mut data).map_err(|e| format!("WS payload read failed: {e}"))?;
            }
            if masked {
                for (i, b) in data.iter_mut().enumerate() {
                    *b ^= mask[i & 3];
                }
            }
            match opcode {
                0x8 => return Err("Live WebSocket closed by server.".into()),
                0x9 => {
                    let _ = self.send_frame(0xA, &data);
                    if acc.is_empty() {
                        return Ok(None);
                    }
                }
                0xA => {
                    if acc.is_empty() {
                        return Ok(None);
                    }
                }
                0x0 | 0x1 | 0x2 => {
                    acc.extend_from_slice(&data);
                    if fin {
                        return Ok(Some(String::from_utf8_lossy(&acc).into_owned()));
                    }
                }
                _ => {}
            }
        }
    }
}

/// RFC 6455 Sec-WebSocket-Accept = base64(SHA-1(key + WS_GUID)).
pub fn ws_accept_key(sec_key: &str) -> String {
    let mut input = Vec::with_capacity(sec_key.len() + WS_GUID.len());
    input.extend_from_slice(sec_key.as_bytes());
    input.extend_from_slice(WS_GUID.as_bytes());
    B64.encode(sha1_digest(&input))
}

/// Pure-Rust FIPS-180-4 SHA-1 (used strictly for RFC 6455 WebSocket handshake validation).
fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, c) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let temp = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6455_accept_key_matches_spec_vector() {
        // Exact RFC 6455 Section 1.3 test vector
        assert_eq!(ws_accept_key("dGhlIHNhbXBsZSBub25jZQ=="), "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    }

    #[test]
    fn resolves_live_targets_for_gemini_openai_and_custom_sockets() {
        let g = resolve_live_target("gemini", "gemini-3-pro", "", "", "").unwrap();
        assert_eq!(g.protocol, LiveProtocol::GeminiLive);
        assert!(g.ws_url.contains("BidiGenerateContent"));

        let o = resolve_live_target("chatgpt", "gpt-realtime-2.1", "", "", "").unwrap();
        assert_eq!(o.protocol, LiveProtocol::OpenAiRealtime);
        assert!(o.ws_url.contains("/v1/realtime?model=gpt-realtime-2.1"));

        let custom = resolve_live_target("opencode", "my-live-model", "wss://live.example.com/v1", "openai_realtime", "").unwrap();
        assert_eq!(custom.protocol, LiveProtocol::OpenAiRealtime);
        assert_eq!(custom.ws_url, "wss://live.example.com/v1/realtime?model=my-live-model");

        // Claude CLI has no Live socket unless user provides a custom Live WebSocket URL
        assert!(resolve_live_target("claude", "claude-opus-4-6", "", "", "").is_none());

        // Plain ws:// rejected for non-loopback hosts, allowed for localhost
        assert!(normalize_ws_url("ws://evil.example.com/realtime", LiveProtocol::OpenAiRealtime, "m").is_err());
        assert!(normalize_ws_url("ws://127.0.0.1:8080/realtime", LiveProtocol::OpenAiRealtime, "m").is_ok());
    }

    #[test]
    fn setup_payloads_include_compression_resumption_and_tools() {
        let gem = build_gemini_setup_payload("gemini-2.5-flash-native-audio-preview", "sys", Some("h-123"));
        assert_eq!(gem["setup"]["sessionResumption"]["handle"], "h-123");
        assert!(gem["setup"]["contextWindowCompression"]["slidingWindow"].is_object());
        assert_eq!(gem["setup"]["generationConfig"]["responseModalities"][0], "AUDIO");

        let oai = build_openai_session_update("sys");
        assert_eq!(oai["type"], "session.update");
        assert_eq!(oai["session"]["tools"].as_array().unwrap().len(), 3);
    }
}
