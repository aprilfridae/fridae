//! Hermes-compatible universal schedule parser and single-agent multi-stage pipeline definitions.
//!
//! Schedule forms supported (inspired by NousResearch/hermes-agent `cron/jobs.py::parse_schedule`):
//! - Recurring intervals: `"30m"`, `"2h"`, `"1d"`, `"every 30m"`, `"every 2 hours"`, `"hourly"`
//! - One-shot delays: `"in 15m"`, `"in 2h"`, `"in 1d"`, `"in 30 minutes"`
//! - Natural day/time phrases: `"daily"`, `"every day at 9am"`, `"weekdays at 9am"`, `"weekends at 10:30am"`,
//!   `"every monday 9am"`, `"every mon,wed,fri at 8:30am"`, `"weekly"`
//! - 5-field cron expressions: `"0 9 * * *"`, `"*/15 * * * *"`, `"0 2 * * 1-5"`, `"0 9 * * MON-FRI"`
//! - ISO-8601 one-shot timestamps: `"2026-12-10T09:00:00"`, `"2026-12-10T09:00:00Z"`, `"2026-12-10 14:30"`
//! - Manual: `"manual"`

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::routines::{Schedule, parse_cron};
use crate::store_util::{clamp_chars, sanitize_single_line};

fn trim_opt_str(v: Option<String>) -> Option<String> {
    v.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

pub const MAX_PIPELINE_STAGES: usize = 16;
pub const MAX_STAGE_NAME_CHARS: usize = 100;
pub const MAX_STAGE_PROMPT_BYTES: usize = 32_000;
pub const MAX_STAGE_VERIFY_CHARS: usize = 1000;
pub const MAX_STAGE_RETRIES: u8 = 3;

fn default_stage_retries() -> u8 { 1 }
fn default_on_fail() -> String { "stop".into() }

/// One ordered stage inside a single-agent end-to-end pipeline (e.g., review -> fix -> review -> optimize -> release).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PipelineStage {
    pub name: String,
    pub prompt: String,
    pub verify_cmd: Option<String>,
    #[serde(default = "default_stage_retries")]
    pub max_retries: u8,
    pub fresh_context: bool,
    pub model: Option<String>,
    pub effort: Option<String>,
    #[serde(default = "default_on_fail")]
    pub on_fail: String,
}

impl PipelineStage {
    pub fn normalize(mut self, index: usize) -> Result<Self, String> {
        let name = sanitize_single_line(&self.name, MAX_STAGE_NAME_CHARS);
        self.name = if name.is_empty() { format!("Stage {}", index + 1) } else { name };
        self.prompt = self.prompt.trim().to_string();
        if self.prompt.is_empty() {
            return Err(format!("Pipeline stage \"{}\" requires a non-empty `prompt`.", self.name));
        }
        if self.prompt.len() > MAX_STAGE_PROMPT_BYTES {
            return Err(format!("Pipeline stage \"{}\" prompt exceeds {} bytes.", self.name, MAX_STAGE_PROMPT_BYTES));
        }
        self.verify_cmd = trim_opt_str(self.verify_cmd.take()).map(|s| clamp_chars(&s, MAX_STAGE_VERIFY_CHARS));
        self.max_retries = self.max_retries.min(MAX_STAGE_RETRIES);
        self.model = trim_opt_str(self.model.take());
        self.effort = trim_opt_str(self.effort.take()).and_then(|e| {
            let low = e.to_ascii_lowercase();
            matches!(low.as_str(), "low" | "medium" | "high" | "max").then_some(low)
        });
        self.on_fail = match self.on_fail.trim().to_ascii_lowercase().as_str() {
            "continue" => "continue".into(),
            _ => "stop".into(),
        };
        Ok(self)
    }
}

/// Recorded result of one stage within a pipeline `RunRecord`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageResult {
    pub name: String,
    pub status: String,
    pub attempts: u8,
    pub duration_secs: f64,
    pub summary: Option<String>,
    pub error: Option<String>,
}

/// Parse an optional JSON array of `PipelineStage` entries.
pub fn parse_stages(v: &Value) -> Result<Vec<PipelineStage>, String> {
    if v.is_null() {
        return Ok(Vec::new());
    }
    let arr = v.as_array().ok_or_else(|| "`stages` must be an array of stage objects.".to_string())?;
    if arr.len() > MAX_PIPELINE_STAGES {
        return Err(format!("A pipeline can have at most {MAX_PIPELINE_STAGES} stages."));
    }
    let mut out = Vec::with_capacity(arr.len());
    for (i, item) in arr.iter().enumerate() {
        let stage: PipelineStage = serde_json::from_value(item.clone())
            .map_err(|e| format!("Invalid pipeline stage #{}: {e}", i + 1))?;
        out.push(stage.normalize(i)?);
    }
    Ok(out)
}

/// Parse a Hermes-compatible natural-language, cron, duration, or ISO-8601 schedule string.
pub fn parse_schedule_str(raw: &str, now_epoch: f64) -> Result<Schedule, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("manual") || trimmed.eq_ignore_ascii_case("none") {
        return Ok(Schedule::Manual);
    }
    let low = trimmed.to_ascii_lowercase();

    // Shorthand keywords
    match low.as_str() {
        "hourly" | "every hour" => return Ok(Schedule::Interval { every_minutes: 60 }),
        "daily" | "every day" => return Ok(Schedule::Daily { hour: 9, minute: 0, days: Vec::new() }),
        "weekly" | "every week" => return Ok(Schedule::Weekly { hour: 9, minute: 0, days: vec![1] }),
        "weekdays" | "every weekday" => return Ok(Schedule::Daily { hour: 9, minute: 0, days: vec![1, 2, 3, 4, 5] }),
        "weekends" | "every weekend" => return Ok(Schedule::Daily { hour: 10, minute: 0, days: vec![0, 6] }),
        _ => {}
    }

    // Explicit one-shot delay: "in 30m", "in 2h", "in 1 day"
    if let Some(rest) = low.strip_prefix("in ") {
        let mins = parse_duration_minutes(rest.trim())
            .ok_or_else(|| format!("Invalid delay '{trimmed}'. Use e.g. 'in 15m', 'in 2h', 'in 1d'."))?;
        let at = now_epoch.floor() as i64 + (mins as i64) * 60;
        return Ok(Schedule::Once { at });
    }

    // Natural day/time phrases ("every monday 9am", "weekdays at 8:30am", "daily at 21:00", "every mon,wed,fri 9am")
    let phrase = low.strip_prefix("every ").map(str::trim).unwrap_or(low.as_str());
    if let Some(sched) = parse_natural_day_time(phrase) {
        return Ok(sched);
    }

    // "every <duration>" -> recurring interval
    if let Some(rest) = low.strip_prefix("every ") {
        if let Some(mins) = parse_duration_minutes(rest.trim()) {
            return Ok(Schedule::Interval { every_minutes: mins });
        }
        return Err(format!("Could not understand schedule '{trimmed}'. Examples: 'every 30m', 'every 2h', 'every monday 9am', 'weekdays at 9am', '0 9 * * *'."));
    }

    // Standard 5-field cron expression (also accepts named weekdays SUN..SAT and months JAN..DEC)
    let fields: Vec<&str> = trimmed.split_whitespace().collect();
    if fields.len() == 5 {
        let normalized = normalize_cron_names(trimmed);
        parse_cron(&normalized)?;
        return Ok(Schedule::Cron { expr: normalized });
    }

    // ISO-8601 timestamp ("2026-12-10T09:00:00", "2026-12-10T09:00:00Z", "2026-12-10 14:30")
    if let Some(epoch) = parse_iso_timestamp(trimmed) {
        return Ok(Schedule::Once { at: epoch });
    }

    // Bare duration ("30m", "2h", "1d") -> recurring interval (Hermes contract)
    if let Some(mins) = parse_duration_minutes(&low) {
        return Ok(Schedule::Interval { every_minutes: mins });
    }

    Err(format!(
        "Invalid schedule '{trimmed}'. Use an interval ('30m', 'every 2h'), one-shot delay ('in 30m', 'in 2h'), \
         day/time ('weekdays at 9am', 'every monday 9am', 'daily at 21:00'), 5-field cron ('0 9 * * 1-5'), \
         ISO timestamp ('2026-12-10T09:00:00'), or 'manual'."
    ))
}

/// Parse a duration like `"30m"`, `"2h"`, `"1d"`, `"15 minutes"`, `"2 hours"`, `"1h30m"` into minutes (`1..=43200`).
pub fn parse_duration_minutes(raw: &str) -> Option<u32> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() { return None; }
    if matches!(s.as_str(), "minute" | "min") { return Some(1); }
    if matches!(s.as_str(), "hour" | "hr") { return Some(60); }
    if s == "day" { return Some(1440); }
    if s == "week" { return Some(10_080); }

    // Support compound forms like "1h30m" or spaced forms like "2 hours", "30 mins", "1 day"
    let compact: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = compact.as_bytes();
    let mut i = 0usize;
    let mut total_mins: u64 = 0;
    let mut matched = false;
    while i < bytes.len() {
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() { i += 1; }
        if i == start { return None; }
        let n: u64 = compact[start..i].parse().ok()?;
        let u_start = i;
        while i < bytes.len() && bytes[i].is_ascii_alphabetic() { i += 1; }
        let unit = &compact[u_start..i];
        let mult: u64 = match unit {
            "m" | "min" | "mins" | "minute" | "minutes" => 1,
            "h" | "hr" | "hrs" | "hour" | "hours" => 60,
            "d" | "day" | "days" => 1440,
            "w" | "wk" | "wks" | "week" | "weeks" => 10_080,
            _ => return None,
        };
        total_mins = total_mins.saturating_add(n.saturating_mul(mult));
        matched = true;
    }
    if !matched || total_mins == 0 { return None; }
    Some(total_mins.clamp(1, 43_200) as u32)
}

fn parse_time_of_day(raw: &str) -> Option<(u8, u8)> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() { return None; }
    if s == "noon" { return Some((12, 0)); }
    if s == "midnight" { return Some((0, 0)); }
    let (body, meridiem) = if let Some(b) = s.strip_suffix("am") {
        (b.trim(), Some(false))
    } else if let Some(b) = s.strip_suffix("pm") {
        (b.trim(), Some(true))
    } else {
        (s.as_str(), None)
    };
    let (h_str, m_str) = match body.split_once(':') {
        Some((h, m)) => (h.trim(), m.trim()),
        None => (body, "0"),
    };
    let mut hour: u8 = h_str.parse().ok()?;
    let minute: u8 = m_str.parse().ok()?;
    if minute > 59 { return None; }
    match meridiem {
        Some(false) => {
            if hour == 0 || hour > 12 { return None; }
            if hour == 12 { hour = 0; }
        }
        Some(true) => {
            if hour == 0 || hour > 12 { return None; }
            if hour < 12 { hour += 12; }
        }
        None => {
            if hour > 23 { return None; }
        }
    }
    Some((hour, minute))
}

fn parse_weekday_token(tok: &str) -> Option<u8> {
    match tok.trim().trim_end_matches('s') {
        "sun" | "sunday" => Some(0),
        "mon" | "monday" => Some(1),
        "tue" | "tues" | "tuesday" => Some(2),
        "wed" | "weds" | "wednesday" => Some(3),
        "thu" | "thur" | "thurs" | "thursday" => Some(4),
        "fri" | "friday" => Some(5),
        "sat" | "saturday" => Some(6),
        _ => None,
    }
}

fn parse_natural_day_time(phrase: &str) -> Option<Schedule> {
    // Strip optional "at " connector between day spec and time spec
    let tokens: Vec<&str> = phrase.split_whitespace().collect();
    if tokens.is_empty() { return None; }

    // Find trailing time expression (last token, or last two tokens like "9 am")
    let (day_tokens, (hour, minute)) = if tokens.len() >= 2
        && matches!(tokens[tokens.len() - 1], "am" | "pm")
        && let Some(t) = parse_time_of_day(&format!("{}{}", tokens[tokens.len() - 2], tokens[tokens.len() - 1]))
    {
        (&tokens[..tokens.len() - 2], t)
    } else if let Some(t) = parse_time_of_day(tokens[tokens.len() - 1]) {
        (&tokens[..tokens.len() - 1], t)
    } else {
        return None;
    };

    let day_tokens = if day_tokens.last() == Some(&"at") { &day_tokens[..day_tokens.len() - 1] } else { day_tokens };
    let day_spec = day_tokens.join(" ");
    match day_spec.as_str() {
        "" | "day" | "daily" => Some(Schedule::Daily { hour, minute, days: Vec::new() }),
        "weekday" | "weekdays" => Some(Schedule::Daily { hour, minute, days: vec![1, 2, 3, 4, 5] }),
        "weekend" | "weekends" => Some(Schedule::Daily { hour, minute, days: vec![0, 6] }),
        other => {
            let mut days = Vec::new();
            for part in other.split(|c: char| c == ',' || c.is_whitespace()) {
                let p = part.trim();
                if p.is_empty() || p == "and" { continue; }
                days.push(parse_weekday_token(p)?);
            }
            if days.is_empty() { return None; }
            days.sort_unstable();
            days.dedup();
            Some(Schedule::Weekly { hour, minute, days })
        }
    }
}

fn normalize_cron_names(expr: &str) -> String {
    let parts: Vec<&str> = expr.split_whitespace().collect();
    if parts.len() != 5 { return expr.to_string(); }
    let replace_map = |field: &str, pairs: &[(&str, &str)]| -> String {
        let mut s = field.to_ascii_uppercase();
        for (k, v) in pairs {
            s = s.replace(k, v);
        }
        s
    };
    let months = replace_map(parts[3], &[
        ("JAN", "1"), ("FEB", "2"), ("MAR", "3"), ("APR", "4"), ("MAY", "5"), ("JUN", "6"),
        ("JUL", "7"), ("AUG", "8"), ("SEP", "9"), ("OCT", "10"), ("NOV", "11"), ("DEC", "12"),
    ]);
    let dows = replace_map(parts[4], &[
        ("SUN", "0"), ("MON", "1"), ("TUE", "2"), ("WED", "3"), ("THU", "4"), ("FRI", "5"), ("SAT", "6"),
    ]);
    format!("{} {} {} {months} {dows}", parts[0], parts[1], parts[2])
}

/// Parse an ISO-8601 timestamp (`YYYY-MM-DDTHH:MM[:SS][Z|+HH:MM|-HH:MM]` or `YYYY-MM-DD HH:MM`) into Unix seconds.
fn parse_iso_timestamp(raw: &str) -> Option<i64> {
    let s = raw.trim();
    if s.len() < 16 { return None; }
    let sep = if s.as_bytes().get(10) == Some(&b'T') || s.as_bytes().get(10) == Some(&b't') || s.as_bytes().get(10) == Some(&b' ') {
        10
    } else {
        return None;
    };
    let date = &s[..sep];
    let mut time_part = &s[sep + 1..];
    let mut date_it = date.split('-');
    let year: i32 = date_it.next()?.parse().ok()?;
    let month: u8 = date_it.next()?.parse().ok()?;
    let day: u8 = date_it.next()?.parse().ok()?;
    if date_it.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    // Detect optional timezone offset (`Z`, `+HH:MM`, `-HH:MM`)
    let mut utc_offset_secs: Option<i64> = None;
    if let Some(stripped) = time_part.strip_suffix('Z').or_else(|| time_part.strip_suffix('z')) {
        time_part = stripped;
        utc_offset_secs = Some(0);
    } else if time_part.len() >= 6 {
        let tail = &time_part[time_part.len() - 6..];
        if (tail.starts_with('+') || tail.starts_with('-')) && tail.as_bytes()[3] == b':' {
            let sign = if tail.starts_with('-') { -1i64 } else { 1i64 };
            let oh: i64 = tail[1..3].parse().ok()?;
            let om: i64 = tail[4..6].parse().ok()?;
            if oh <= 23 && om <= 59 {
                utc_offset_secs = Some(sign * (oh * 3600 + om * 60));
                time_part = &time_part[..time_part.len() - 6];
            }
        }
    }

    // Strip fractional seconds if present
    let time_core = time_part.split('.').next()?;
    let mut t_it = time_core.split(':');
    let hour: u8 = t_it.next()?.parse().ok()?;
    let minute: u8 = t_it.next()?.parse().ok()?;
    let second: u8 = match t_it.next() {
        Some(x) => x.parse().ok()?,
        None => 0,
    };
    if t_it.next().is_some() || hour > 23 || minute > 59 || second > 59 {
        return None;
    }

    if let Some(off) = utc_offset_secs {
        let days = civil_days_since_epoch(year, month as i32, day as i32)?;
        Some(days * 86_400 + (hour as i64) * 3600 + (minute as i64) * 60 + (second as i64) - off)
    } else {
        // Naive timestamp -> local wall clock
        let base = crate::routines::local_to_epoch(year, month, day, hour, minute)?;
        Some(base + second as i64)
    }
}

/// Howard Hinnant's civil-from-days inverse: days since 1970-01-01 UTC.
fn civil_days_since_epoch(y: i32, m: i32, d: i32) -> Option<i64> {
    if !(1970..=2200).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    let y = y as i64 - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = m as i64 + if m > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_hermes_universal_schedule_strings() {
        let now = 1_760_000_000.0;
        assert_eq!(parse_schedule_str("30m", now).unwrap(), Schedule::Interval { every_minutes: 30 });
        assert_eq!(parse_schedule_str("every 2h", now).unwrap(), Schedule::Interval { every_minutes: 120 });
        assert_eq!(parse_schedule_str("every 1h30m", now).unwrap(), Schedule::Interval { every_minutes: 90 });
        assert_eq!(parse_schedule_str("hourly", now).unwrap(), Schedule::Interval { every_minutes: 60 });
        assert_eq!(parse_schedule_str("in 15m", now).unwrap(), Schedule::Once { at: now as i64 + 900 });
        assert_eq!(parse_schedule_str("in 2 hours", now).unwrap(), Schedule::Once { at: now as i64 + 7200 });
        assert_eq!(parse_schedule_str("every day at 9am", now).unwrap(), Schedule::Daily { hour: 9, minute: 0, days: vec![] });
        assert_eq!(parse_schedule_str("daily at 21:30", now).unwrap(), Schedule::Daily { hour: 21, minute: 30, days: vec![] });
        assert_eq!(parse_schedule_str("weekdays at 8:30am", now).unwrap(), Schedule::Daily { hour: 8, minute: 30, days: vec![1, 2, 3, 4, 5] });
        assert_eq!(parse_schedule_str("weekends at 10am", now).unwrap(), Schedule::Daily { hour: 10, minute: 0, days: vec![0, 6] });
        assert_eq!(parse_schedule_str("every monday 9am", now).unwrap(), Schedule::Weekly { hour: 9, minute: 0, days: vec![1] });
        assert_eq!(parse_schedule_str("every mon,wed,fri at 5pm", now).unwrap(), Schedule::Weekly { hour: 17, minute: 0, days: vec![1, 3, 5] });
        assert_eq!(parse_schedule_str("0 9 * * MON-FRI", now).unwrap(), Schedule::Cron { expr: "0 9 * * 1-5".into() });
        assert_eq!(parse_schedule_str("2026-12-10T09:00:00Z", now).unwrap(), Schedule::Once { at: 1_796_893_200 });
        assert_eq!(parse_schedule_str("manual", now).unwrap(), Schedule::Manual);
        assert!(parse_schedule_str("someday maybe", now).is_err());
    }

    #[test]
    fn parses_and_validates_pipeline_stages() {
        let stages = parse_stages(&json!([
            {"name": "1. Review", "prompt": "Audit the repo for bugs."},
            {"name": "2. Fix", "prompt": "Fix every issue found.", "verify_cmd": "cargo test", "max_retries": 2, "fresh_context": true, "effort": "high"}
        ])).unwrap();
        assert_eq!(stages.len(), 2);
        assert_eq!(stages[0].max_retries, 1);
        assert_eq!(stages[0].on_fail, "stop");
        assert_eq!(stages[1].verify_cmd.as_deref(), Some("cargo test"));
        assert_eq!(stages[1].max_retries, 2);
        assert!(stages[1].fresh_context);
        assert_eq!(stages[1].effort.as_deref(), Some("high"));

        assert!(parse_stages(&json!([{"name": "Empty", "prompt": "   "}])).is_err());
    }
}
