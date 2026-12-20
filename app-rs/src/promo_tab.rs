//! The Promos tab: the library of finished promos, starting a new promo in a chat of its own, and the
//! style previews for its form. The cards themselves, their media and buttons are in promo.rs.

mod intent;
pub(crate) use intent::{Access, turn_picks};

use crate::paths::Start as _;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
};

use serde_json::{Value, json};

use crate::{
    agents::{self, Ask},
    paths, projects,
    promo::{self, AUDIO_EXT, VIDEO_EXT},
};

/// The styles the promo tool knows (rbxpromo.recipe.STYLES).
pub const STYLES: [&str; 8] = ["hype", "cinematic", "meme", "countdown", "update-log", "lyric", "showcase", "pov"];
const MIN_LENGTH: u64 = 10;
const MAX_LENGTH: u64 = 60;
const MAX_CLIPS: usize = 60;
const MAX_TEXT: usize = 4000;

/// Seconds since 1970 of an ISO time like "2026-11-21T09:30:00-05:00" (the card's `created`).
fn iso_secs(s: &str) -> Option<i64> {
    let s = s.trim();
    let num = |a: usize, b: usize| s.get(a..b).and_then(|t| t.parse::<i64>().ok());
    let (y, mo, d, h, mi, sec) = (num(0, 4)?, num(5, 7)?, num(8, 10)?, num(11, 13)?, num(14, 16)?, num(17, 19)?);
    // the zone after the seconds (and any fraction): Z, +HH:MM or -HH:MM; none counts as UTC
    let rest = s.get(19..)?.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match rest.chars().next() {
        Some(sign @ ('+' | '-')) => {
            let zone = rest.get(1..)?.replace(':', "");
            let (zh, zm) = (zone.get(0..2)?.parse::<i64>().ok()?, zone.get(2..4).and_then(|t| t.parse::<i64>().ok()).unwrap_or(0));
            (zh * 3600 + zm * 60) * if sign == '-' { -1 } else { 1 }
        }
        _ => 0,
    };
    // days from the civil date (Howard Hinnant's algorithm)
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + sec - offset)
}

/// Every card in `dir`, newest first: by `created`, then by when the file was written. Cards that do not
/// read (half-written) are left out.
pub fn list_in(dir: &Path) -> Vec<Value> {
    let mut cards: Vec<(i64, f64, Value)> = promo::card_files(dir)
        .into_iter()
        .filter_map(|(id, _, m)| promo::card_at(dir, &id, m))
        .map(|c| (iso_secs(c["created"].as_str().unwrap_or("")).unwrap_or(0), c["mtime"].as_f64().unwrap_or(0.0), c))
        .collect();
    cards.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
    cards.into_iter().map(|(_, _, c)| c).collect()
}

/// GET /api/promos or GET /api/shorts (optional `?agent=<chatId>` filter)
pub fn list() -> Value {
    list_filtered("")
}

/// List finished shorts in `dir`, optionally filtered to a single chat's `agent` id.
pub fn list_filtered_in(dir: &Path, agent: &str) -> Vec<Value> {
    let mut cards = list_in(dir);
    let filter = agent.trim();
    if !filter.is_empty() {
        cards.retain(|c| c["agent"].as_str() == Some(filter));
    }
    cards
}

/// List finished shorts, optionally filtered to a single chat's `agent` id.
pub fn list_filtered(agent: &str) -> Value {
    json!({"cards": list_filtered_in(&paths::work("promo-cards"), agent)})
}

/// What the New short / promo form asked for, checked.
#[derive(Debug, Default, PartialEq)]
pub struct Start {
    pub clips: Vec<String>,
    pub music: String,
    pub reference: String,
    pub references: Vec<String>,
    pub guide_id: String,
    pub guide_name: String,
    pub auto_learn: bool,
    pub style: String,
    pub length: u64,
    pub voice_text: String,
    pub voice_model: String,
    pub voice_tone: String,
    pub voice_best_of: Option<u8>,
    pub brief: String,
    pub project: Option<String>,
    /// Target chat id when creating a short directly inside the current chat.
    pub agent: Option<String>,
    /// True (default when `agent` is set) to run inside the current chat; false to open a background chat.
    pub in_chat: bool,
    /// "Mute clip audio (I'll add a TikTok sound)": the agent sets audio.clip_volume 0.
    pub mute_game_sound: bool,
}

impl Start {
    fn original(&self) -> bool {
        self.clips.is_empty() && self.reference.is_empty() && self.references.is_empty()
    }
}

pub(crate) fn access(project: Option<&str>) -> Access {
    if !crate::extensions::enabled("shorts"){return Access::Off}
    let cfg = paths::load_config_arc();
    Access::new(
        paths::shorts_panel_on_in(&cfg),
        project.is_some_and(projects::has_shorts),
        paths::cfg_bool_in(&cfg, "shorts_originals", true),
    )
}

/// A file the user chose: it must be there, be a file, and have one of `exts`. Paths go into the message as
/// lines, so one with a line break or other control character is refused.
fn check_file(path: &str, exts: &[&str], what: &str) -> Result<String, String> {
    let name = paths::base_name(path);
    if path.chars().any(char::is_control) {
        return Err(format!("The {what} {name} has an unusual name. Rename it and choose it again."));
    }
    let p = Path::new(path);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if !exts.contains(&ext.as_str()) {
        return Err(format!("{name} is not a {what} this can use ({}).", exts.join(", ")));
    }
    if !p.is_file() {
        return Err(format!("The {what} {name} is no longer there. Choose it again."));
    }
    Ok(path.to_string())
}

fn text(body: &Value, key: &str) -> String {
    body[key].as_str().unwrap_or("").trim().to_string()
}

/// POST /api/promo-start's body, checked. `known_project` says whether a path is one of the user's projects.
pub fn validate(body: &Value, known_project: impl Fn(&str) -> bool) -> Result<Start, String> {
    for key in ["music", "reference", "project", "agent"] {
        if !body[key].is_null() && !body[key].is_string() {
            return Err(format!("Invalid {key}."));
        }
    }
    if !body["in_chat"].is_null() && !body["in_chat"].is_boolean() {
        return Err("Invalid chat selection.".into());
    }
    let list = |key: &str| match &body[key] {
        Value::Null => Ok(&[][..]),
        Value::Array(items) => Ok(items.as_slice()),
        _ => Err(format!("Expected a list of {key}.")),
    };
    let clips = list("clips")?;
    let refs = list("references")?;
    if refs.len() > 12 {
        return Err("Use at most 12 references.".into());
    }
    let mut references = Vec::new();
    for item in refs {
        let raw = item
            .as_str()
            .or_else(|| item["url"].as_str())
            .or_else(|| item["path"].as_str())
            .ok_or("Choose a reference video or paste a link.")?;
        let value = raw.trim();
        if value.is_empty() || raw.chars().any(char::is_control) {
            return Err("Invalid reference video or link.".into());
        }
        let lower = value.to_ascii_lowercase();
        if lower.starts_with("https://") || lower.starts_with("http://") {
            references.push(crate::server_hooks::validate_http_url(value)?);
        } else {
            references.push(check_file(value, &VIDEO_EXT, "reference video")?);
        }
    }
    if clips.len() > MAX_CLIPS {
        return Err(format!("Use at most {MAX_CLIPS} clips."));
    }
    let clips = clips
        .iter()
        .map(|c| check_file(c.as_str().unwrap_or(""), &VIDEO_EXT, "clip"))
        .collect::<Result<Vec<_>, _>>()?;
    let optional = |key: &str, exts: &[&str], what: &str| match text(body, key) {
        p if p.is_empty() => Ok(String::new()),
        p => check_file(&p, exts, what),
    };
    let music = optional("music", &AUDIO_EXT, "music file")?;
    let reference = optional("reference", &VIDEO_EXT, "reference video")?;
    let guide_id = text(body, "guide_id");
    let guide_name = text(body, "guide_name");
    let auto_learn = body.get("auto_learn").and_then(Value::as_bool).unwrap_or(false);
    let style = text(body, "style");
    if !style.is_empty() && style != "custom" && !STYLES.contains(&style.as_str()) {
        return Err(format!("Unknown style {style}."));
    }
    let length = match body.get("length") {
        None | Some(Value::Null) => 0,
        Some(v) => match v.as_u64() {
            Some(0) => 0,
            Some(n) if (MIN_LENGTH..=MAX_LENGTH).contains(&n) => n,
            _ => return Err("The length must be Auto or between 10 and 60 seconds.".into()),
        },
    };
    let brief = text(body, "brief");
    if brief.is_empty() {
        return Err("Say what the short should show.".into());
    }
    let voice_text = text(body, "voice_text");
    if brief.chars().count() > MAX_TEXT || voice_text.chars().count() > MAX_TEXT {
        return Err("That text is too long.".into());
    }
    let voice_model = text(body, "voice_model");
    if !voice_model.is_empty() && voice_model != "none" && !crate::tts::is_valid_voice(&voice_model) {
        return Err(format!("Unknown voice {voice_model}."));
    }
    let voice_tone = text(body, "voice_tone");
    if !voice_tone.is_empty() && !crate::tts::TONES.contains(&voice_tone.as_str()) {
        return Err(format!("Unknown voice tone {voice_tone}."));
    }
    let voice_best_of = match body.get("voice_best_of") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_u64()
                .filter(|&n| (1..=4).contains(&n))
                .ok_or("voice_best_of must be between 1 and 4.")? as u8,
        ),
    };
    let project = match text(body, "project") {
        p if p.is_empty() => None,
        p if known_project(&p) => Some(p),
        _ => return Err("That project is no longer in the list. Choose it again.".into()),
    };
    let agent = match text(body, "agent") {
        a if a.is_empty() => None,
        a => Some(a),
    };
    let in_chat = body.get("in_chat").and_then(Value::as_bool).unwrap_or(agent.is_some());
    let mute_game_sound = body["mute_game_sound"].as_bool().unwrap_or(false);
    Ok(Start {
        clips, music, reference, references, guide_id, guide_name, auto_learn, style, length, voice_text,
        voice_model, voice_tone, voice_best_of, brief, project, agent, in_chat, mute_game_sound,
    })
}

/// The short's prompt message (universal across every chat and project type).
pub fn compose(s: &Start) -> String {
    let mut lines = vec![format!("Make a vertical short video. What it should show: {}", s.brief), String::new()];
    lines.extend(s.clips.iter().map(|c| format!("[clip: {c}]")));
    if !s.music.is_empty() {
        lines.push(format!("Music: {}", s.music));
    } else if !s.clips.is_empty() {
        lines.push("Music: none (no music track; keep the original clip audio).".into());
    }
    if !s.clips.is_empty() && s.mute_game_sound {
        lines.push("Mute the clip audio (audio clip_volume 0): I'll add a TikTok sound.".into());
    }
    if !s.reference.is_empty() {
        lines.push(format!("Reference video: {}", s.reference));
    }
    if !s.references.is_empty() {
        lines.push("Reference TikToks / clips (analyze and extract/update the Style Guide):".into());
        for r in &s.references {
            lines.push(format!("- {r}"));
        }
    }
    if !s.guide_id.is_empty() || !s.guide_name.is_empty() {
        let lbl = if s.guide_name.is_empty() { s.guide_id.as_str() } else { s.guide_name.as_str() };
        lines.push(format!("Style guide: {lbl} ({})", s.guide_id));
    }
    if !s.style.is_empty() && s.style != "custom" {
        lines.push(format!("Style: {}", s.style));
    }
    if s.length > 0 {
        lines.push(format!("Length: {} seconds", s.length));
    } else {
        lines.push("Length: auto (fit the pacing of the clips or idea, typically 15–60 seconds)".into());
    }
    if s.voice_model == "none" {
        lines.push("Voiceover: none (no narration; use clip audio, sound effects, or music).".into());
    } else {
        if !s.voice_text.is_empty() {
            lines.push(format!("Voiceover script: {}", s.voice_text));
        }
        if s.original() || !s.voice_text.is_empty() || !s.voice_model.is_empty() {
            if !s.voice_model.is_empty() {
                lines.push(format!("Voice model: {}", s.voice_model));
            }
            if !s.voice_tone.is_empty() {
                lines.push(format!("Voice tone: {}", s.voice_tone));
            }
            if let Some(b) = s.voice_best_of {
                lines.push(format!("Voice takes (best_of): {b}"));
            }
        }
    }
    lines.push(String::new());
    if s.original() {
        lines.push(intent::ORIGINAL.into());
    } else {
        lines.push("Follow the promo skill (rbx_skill load promo).".into());
    }
    lines.join("\n")
}

/// "Short: " and the first five words of the brief.
pub fn title(brief: &str) -> String {
    format!("Short: {}", brief.split_whitespace().take(5).collect::<Vec<_>>().join(" "))
}

/// POST /api/promo-start (and /api/shorts/start): runs inside the current chat when `agent` is
/// supplied and `in_chat` is true, or opens a new background chat otherwise.
pub fn start(body: &Value) -> Value {
    let known = projects::list();
    let s = match validate(body, |p| known.iter().any(|k| k["path"].as_str() == Some(p))) {
        Ok(s) => s,
        Err(e) => return json!({"ok": false, "error": e}),
    };
    let target = if s.in_chat {
        let Some(agent) = s.agent.as_deref().and_then(agents::get) else {
            return json!({"ok": false, "error": "The selected chat is no longer available."});
        };
        Some(agent)
    } else {
        None
    };
    let project = match &target {
        Some(agent) => agent.project(),
        None => s.project.clone(),
    };
    if let Some(requested) = s.project.as_deref()
        && !project
            .as_deref()
            .is_some_and(|p| projects::same(p, requested))
    {
        return json!({"ok": false, "error": "The selected chat belongs to a different project."});
    }
    start_once(
        body,
        &s,
        access(project.as_deref()),
        &crate::orchestrator::RECEIPTS,
        || {
            if let Some(p) = &project {
                projects::touch(p);
            }
            let text = compose(&s);
            if let Some(agent) = target {
                if let Err(why) = agent.start_ask(&text, &Ask::default()) {
                    return json!({"ok": false, "error": why});
                }
                return json!({"ok": true, "agent": agent.id, "in_chat": true});
            }
            let Some(agent) = agents::new_background_chat(&title(&s.brief), project) else {
                return json!({"ok": false, "error": "Could not start the short chat. Try again."});
            };
            let id = agent.id.clone();
            thread::spawn(move || agent.send(&text, &Ask::default()));
            json!({"ok": true, "agent": id, "in_chat": false})
        },
    )
}

fn start_once(
    body: &Value,
    s: &Start,
    access: Access,
    receipts: &crate::orchestrator::CommandReceipts,
    launch: impl FnOnce() -> Value,
) -> Value {
    use sha2::{Digest, Sha256};

    if let Err(error) = access.check_start(s.original()) {
        return json!({"ok": false, "error": error});
    }
    let Some(id) = body
        .get("requestId")
        .or_else(|| body.get("client_request_id"))
    else {
        return launch();
    };
    let Some(id) = id.as_str().map(str::trim).filter(|id| !id.is_empty()) else {
        return json!({"ok": false, "error": "Invalid request id."});
    };
    // Bind the receipt to the whole request so changed inputs cannot replay a different production.
    let scope = paths::hex(&Sha256::digest(body.to_string().as_bytes()));
    receipts.check_or_record(Some(id), &scope, "shorts-start", launch)
}

fn styles_dir() -> PathBuf {
    paths::work("promo-work").join("styles")
}

/// The still `/media/promo-style/<name>` serves: the newest `<name>-<12 hex>.jpg` in `dir`, for a known style only.
fn style_still_in(dir: &Path, name: &str) -> Option<PathBuf> {
    if !STYLES.contains(&name) {
        return None;
    }
    let ours = |f: &str| f.strip_prefix(name).and_then(|r| r.strip_prefix('-')).and_then(|r| r.strip_suffix(".jpg")).is_some_and(|h| h.len() == 12 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|e| ours(&e.file_name().to_string_lossy()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .max_by_key(|(m, _)| *m)
        .map(|(_, p)| p)
}

pub fn style_still(name: &str) -> Option<PathBuf> {
    style_still_in(&styles_dir(), name)
}

/// POST /api/promo-styles: each style's name, line and still. The first run renders the stills (they are
/// cached by the tool), so only one runs at a time and a second request waits for it.
pub fn styles() -> Value {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let out = paths::cli(&["promo", "styles"]).run_output();
    let parsed = match out {
        Ok(o) if o.status.success() => serde_json::from_slice::<Value>(&o.stdout).map_err(|_| "The styles could not be read.".to_string()),
        Ok(o) => Err(String::from_utf8_lossy(&o.stderr).trim().lines().last().unwrap_or("The styles could not be made.").to_string()),
        Err(e) => Err(format!("Could not run the tools: {e}")),
    };
    match parsed {
        Ok(v) => {
            let items: Vec<Value> = v["styles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| {
                    let name = s["name"].as_str().filter(|n| STYLES.contains(n))?;
                    Some(json!({"name": name, "about": s["about"].as_str().unwrap_or(""), "url": format!("/media/promo-style/{name}")}))
                })
                .collect();
            json!({"ok": true, "styles": items})
        }
        Err(e) => json!({"ok": false, "error": e, "styles": []}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, time::{Duration, SystemTime}};

    fn scratch(name: &str) -> PathBuf {
        let d = crate::paths::test_dir(&format!("promotab-{name}"));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn set_mtime(path: &Path, secs_ago: u64) {
        let f = fs::File::options().write(true).open(path).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(secs_ago)).unwrap();
    }

    #[test]
    fn list_cards_newest_first() {
        let d = scratch("list");
        let card = |id: &str, created: &str| json!({"id": id, "agent": "", "video": "/v.mp4", "created": created}).to_string();
        fs::write(d.join("old.json"), card("old", "2026-11-19T10:00:00+00:00")).unwrap();
        // same instant written in another zone: it is newer than "old" by an hour, older than "new"
        fs::write(d.join("mid.json"), card("mid", "2026-11-19T12:00:00+01:00")).unwrap();
        fs::write(d.join("new.json"), card("new", "2026-11-21T09:30:00-05:00")).unwrap();
        // the same created time: the file written later comes first
        fs::write(d.join("twin-a.json"), card("twin-a", "2026-11-18T08:00:00+00:00")).unwrap();
        fs::write(d.join("twin-b.json"), card("twin-b", "2026-11-18T08:00:00+00:00")).unwrap();
        set_mtime(&d.join("twin-a.json"), 100);
        set_mtime(&d.join("twin-b.json"), 10);
        fs::write(d.join("half.json"), "{\"id\": \"half\", \"vid").unwrap();
        fs::write(d.join("list.json"), "[1, 2]").unwrap();
        fs::write(d.join("new.json.tmp"), card("tmp", "2026-11-22T00:00:00+00:00")).unwrap();
        let ids: Vec<String> = list_in(&d).iter().map(|c| c["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(ids, ["new", "mid", "old", "twin-b", "twin-a"]);
        // each card says when its file last changed, for the page to reload a re-rendered video
        assert!(list_in(&d).iter().all(|c| c["mtime"].as_f64().unwrap_or(0.0) > 0.0));
        let _ = fs::remove_dir_all(&d);
    }

    fn files(d: &Path) -> (String, String, String, String) {
        let clip = d.join("clip 1 José.mp4");
        let clip2 = d.join("B.MOV");
        let song = d.join("song.mp3");
        let reference = d.join("ref.webm");
        for p in [&clip, &clip2, &song, &reference] {
            fs::write(p, b"x").unwrap();
        }
        let s = |p: &PathBuf| p.display().to_string();
        (s(&clip), s(&clip2), s(&song), s(&reference))
    }

    #[test]
    fn compose_start_message() {
        let d = scratch("compose");
        let (clip, clip2, song, reference) = files(&d);
        let full = Start {
            clips: vec![clip.clone(), clip2.clone()],
            music: song.clone(),
            reference: reference.clone(),
            references: vec!["https://www.tiktok.com/@analog.frames/video/741928371".into()],
            guide_id: "sg-motif-moody".into(),
            guide_name: "Motif Moody Teasers".into(),
            auto_learn: true,
            style: "hype".into(),
            length: 15,
            voice_text: "This drop is unreal.".into(),
            voice_model: "caramel-2-female".into(),
            voice_tone: "excited".into(),
            voice_best_of: Some(4),
            brief: "the new boss fight and the shop".into(),
            project: None,
            agent: Some("chat-1".into()),
            in_chat: true,
            mute_game_sound: false,
        };
        let text = compose(&full);
        assert!(text.contains("the new boss fight and the shop"), "{text}");
        assert!(text.contains(&format!("[clip: {clip}]")) && text.contains(&format!("[clip: {clip2}]")), "{text}");
        assert!(text.contains(&format!("Music: {song}")), "{text}");
        assert!(text.contains(&format!("Reference video: {reference}")), "{text}");
        assert!(text.contains("tiktok.com/@analog.frames"), "{text}");
        assert!(text.contains("Style guide: Motif Moody Teasers (sg-motif-moody)"), "{text}");
        assert!(!text.contains("Auto-learn:"), "{text}");
        assert!(text.contains("Style: hype"), "{text}");
        assert!(text.contains("Length: 15 seconds"), "{text}");
        assert!(text.contains("Voiceover script: This drop is unreal."), "{text}");
        assert!(text.contains("Voice model: caramel-2-female"), "{text}");
        assert!(text.contains("Voice tone: excited"), "{text}");
        assert!(text.contains("Voice takes (best_of): 4"), "{text}");
        assert!(text.trim_end().ends_with("Follow the promo skill (rbx_skill load promo)."), "{text}");

        let bare = Start { clips: vec![clip.clone()], length: 30, brief: "the shop".into(), ..Default::default() };
        let text = compose(&bare);
        assert!(text.contains(&format!("[clip: {clip}]")) && text.contains("Length: 30 seconds"), "{text}");
        assert!(!text.contains("Reference video") && !text.contains("Style:") && !text.contains("Voiceover script"), "{text}");
        // no music means no music track: the clip audio stays unless the user mutes it
        assert!(text.contains("Music: none") && text.contains("original clip audio"), "{text}");
        assert!(!text.contains("silent") && !text.contains("clip_volume"), "{text}");
        let muted = compose(&Start { mute_game_sound: true, ..bare });
        assert!(muted.contains("Mute the clip audio") && muted.contains("clip_volume 0"), "{muted}");
        assert!(text.contains("Follow the promo skill (rbx_skill load promo)."), "{text}");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn start_validates() {
        let d = scratch("validate");
        let (clip, _, song, reference) = files(&d);
        let known = |p: &str| p == "/games/obby" || p == "/work/motif";
        let ok = json!({"clips": [clip], "music": song, "reference": reference, "style": "pov", "length": 60, "voice_text": " hi ", "voice_model": "caramel-2-male", "voice_tone": "happy", "voice_best_of": 2, "brief": "  boss fight ", "project": "/work/motif", "agent": "c1"});
        let s = validate(&ok, known).unwrap();
        assert_eq!((s.brief.as_str(), s.voice_text.as_str(), s.length, s.style.as_str()), ("boss fight", "hi", 60, "pov"));
        assert_eq!((s.voice_model.as_str(), s.voice_tone.as_str(), s.voice_best_of), ("caramel-2-male", "happy", Some(2)));
        assert_eq!((s.project.as_deref(), s.agent.as_deref(), s.in_chat), (Some("/work/motif"), Some("c1"), true));
        assert!(!s.mute_game_sound);
        let mut muted = ok.clone();
        muted["mute_game_sound"] = json!(true);
        assert!(validate(&muted, known).unwrap().mute_game_sound);
        let no_project = json!({"clips": [clip], "length": 30, "brief": "x", "project": ""});
        let np = validate(&no_project, known).unwrap();
        assert_eq!((np.project, np.agent, np.in_chat), (None, None, false));

        let bad = |change: Value| {
            let mut b = ok.clone();
            for (k, v) in change.as_object().unwrap() {
                b[k] = v.clone();
            }
            validate(&b, known).unwrap_err()
        };
        bad(json!({"clips": "not a list"}));
        bad(json!({"clips": [d.join("missing.mp4").display().to_string()]}));
        bad(json!({"clips": [d.display().to_string()]})); // a folder, not a file
        bad(json!({"clips": [song.clone()]})); // music is not a clip
        bad(json!({"music": clip.clone()}));
        bad(json!({"music": d.join("gone.mp3").display().to_string()}));
        bad(json!({"reference": song.clone()}));
        bad(json!({"brief": "   "}));
        bad(json!({"length": 5}));
        bad(json!({"length": 90}));
        bad(json!({"length": "30"}));
        bad(json!({"style": "vaporwave"}));
        bad(json!({"voice_model": "unknown-voice"}));
        bad(json!({"voice_tone": "angry"}));
        bad(json!({"voice_best_of": 5}));
        bad(json!({"project": "/somewhere/else"}));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn original_brief_needs_no_media_or_voice_script() {
        let brief = json!({
            "brief": "  Midnight lobby episode 1  ", "mute_game_sound": true,
            "voice_model": "supertonic-0", "guide_id": "stories"
        });
        let s = validate(&brief, |_| false).unwrap();
        assert!(s.original());
        assert_eq!(s.length, 0);
        let text = compose(&s);
        assert!(text.contains("Midnight lobby episode 1"));
        assert!(text.contains(intent::ORIGINAL));
        assert!(text.contains("Voice model: supertonic-0"));
        assert!(text.contains("Style guide: stories"));
        assert!(text.contains("Length: auto"));
        for word in ["gameplay", "clip audio", "clip_volume", "[clip:"] {
            assert!(!text.contains(word), "{text}");
        }
        let silent = validate(&json!({"brief": "Moody teaser", "voice_model": "none", "length": 15}), |_| false).unwrap();
        let silent_text = compose(&silent);
        assert!(silent_text.contains("Voiceover: none"));
        assert!(!silent_text.contains("Voice model:"));
        let el = validate(&json!({"brief": "Narrated story", "voice_model": "elevenlabs:21m00Tcm4TlvDq8ikWAM", "length": 45}), |_| false).unwrap();
        assert_eq!(el.voice_model, "elevenlabs:21m00Tcm4TlvDq8ikWAM");
        for bad in [
            json!({"brief":" "}),
            json!({"brief":"x","length":9}),
            json!({"brief":"x","length":61}),
            json!({"brief":"x","length":"30"}),
            json!({"brief":"x","music":"gone.mp3"}),
            json!({"brief":"x","clips":["gone.mp4"]}),
            json!({"brief":"x","reference":"gone.mp4"}),
            json!({"brief":"x","references":[{"path":"gone.mp4"}]}),
            json!({"brief":"x","length":30,"references":["https://"]}),
            json!({"brief":"x","reference":42}),
            json!({"brief":"x","agent":false}),
            json!({"brief":"x","project":[]}),
            json!({"brief":"x","references":["bad\nlink"]}),
        ] {
            assert!(validate(&bad, |_| false).is_err(), "{bad}");
        }
        for length in [0, 15, 20, 30, 45, 60] {
            let request = json!({"brief":"x", "length":length});
            assert_eq!(validate(&request, |_| false).unwrap().length, length);
        }
        let reference =
            json!({"brief":"x","references":[{"url":"https://example.org/watch"}],"length":15});
        assert!(!validate(&reference, |_| false).unwrap().original());
    }

    #[test]
    fn retries_replay_once_and_cannot_redirect_to_another_chat() {
        let receipts = crate::orchestrator::CommandReceipts::new();
        let access = intent::Access::new(false, true, true);
        let mut body = json!({"brief":"wheel","requestId":"retry","agent":"one"});
        let run = |body: &Value, access, should_launch: bool| {
            let s = validate(body, |_| false).unwrap();
            start_once(body, &s, access, &receipts, || {
                assert!(should_launch);
                json!({"ok":true,"agent":"one"})
            })
        };
        assert_eq!(
            run(&body, intent::Access::new(false, false, true), false)["ok"],
            false
        );
        assert_eq!(run(&body, access, true)["ok"], true);
        assert_eq!(run(&body, access, false)["deduplicated"], true);
        body["brief"] = json!("different");
        assert_eq!(run(&body, access, false)["conflict"], true);
        body["brief"] = json!("wheel");
        body["agent"] = json!("two");
        assert_eq!(run(&body, access, false)["conflict"], true);
        body["requestId"] = json!(42);
        assert_eq!(run(&body, access, false)["ok"], false);
    }

    #[test]
    fn promo_chat_title() {
        assert_eq!(title("the new boss fight and the shop"), "Short: the new boss fight and");
        assert_eq!(title("  shop\n update "), "Short: shop update");
    }

    #[test]
    fn style_still_path_confined() {
        let d = scratch("styles");
        fs::write(d.join("hype-aaaaaaaaaaaa.jpg"), b"old").unwrap();
        fs::write(d.join("hype-bbbbbbbbbbbb.jpg"), b"new").unwrap();
        set_mtime(&d.join("hype-aaaaaaaaaaaa.jpg"), 100);
        fs::write(d.join("hype-extra-cccccccccccc.jpg"), b"other").unwrap();
        fs::write(d.join("pov-dddddddddddd.png"), b"png").unwrap();
        fs::write(d.join("sheet_styles.jpg"), b"sheet").unwrap();
        assert_eq!(style_still_in(&d, "hype"), Some(d.join("hype-bbbbbbbbbbbb.jpg")));
        assert_eq!(style_still_in(&d, "pov"), None); // not a jpg
        assert_eq!(style_still_in(&d, "meme"), None); // no still yet
        for bad in ["", "../hype", "hype/..", "a/b", "..", "sheet_styles", "hype-extra"] {
            assert_eq!(style_still_in(&d, bad), None, "{bad}");
        }
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn list_filtered_scopes_cards_to_chat() {
        let d = scratch("filter");
        fs::write(d.join("a.json"), r#"{"id":"a","created":"2026-06-01T10:00:00Z","agent":"chat-1","video":"/a.mp4","title":"One"}"#).unwrap();
        fs::write(d.join("b.json"), r#"{"id":"b","created":"2026-06-02T10:00:00Z","agent":"chat-2","video":"/b.mp4","title":"Two"}"#).unwrap();
        let all: Vec<_> = list_filtered_in(&d, "").into_iter().map(|c| c["id"].as_str().unwrap().to_string()).collect();
        let only_1: Vec<_> = list_filtered_in(&d, "chat-1").into_iter().map(|c| c["id"].as_str().unwrap().to_string()).collect();
        let only_2: Vec<_> = list_filtered_in(&d, " chat-2 ").into_iter().map(|c| c["id"].as_str().unwrap().to_string()).collect();
        assert_eq!(all, vec!["b", "a"]);
        assert_eq!(only_1, vec!["a"]);
        assert_eq!(only_2, vec!["b"]);
        let _ = fs::remove_dir_all(&d);
    }
}
