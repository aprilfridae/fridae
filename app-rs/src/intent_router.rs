//! Natural-language intent router for zero-command execution mode selection:
//! - Autonomous Background Mode ("go do X on your own", "handle X in the background", "take care of X while I grab coffee")
//! - Interactive Computer Use Mode ("do X, I'll guide you through it", "let's do X together, watch my instructions", "use my computer to X")
//! - Polite exits ("hey fridae, please stop computer use") & mid-session steering
//!
//! Guards strictly against hijacking slash commands, negations, explanatory/how-to questions, and non-GUI collaborative prose.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Execution mode inferred from natural language.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionMode {
    Standard,
    AutonomousBackground,
    InteractiveComputerUse,
}

impl ExecutionMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::AutonomousBackground => "autonomous_background",
            Self::InteractiveComputerUse => "interactive_computer_use",
        }
    }
}

/// Concrete routing action derived from classification + active session state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntentAction {
    Standard,
    StartBackground,
    StartInteractive,
    SteerInteractive,
    ExitInteractive,
}

impl IntentAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::StartBackground => "start_background",
            Self::StartInteractive => "start_interactive",
            Self::SteerInteractive => "steer_interactive",
            Self::ExitInteractive => "exit_interactive",
        }
    }
}

/// Structured result of classifying a user prompt.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Classification {
    pub mode: ExecutionMode,
    pub action: IntentAction,
    pub confidence: f32,
    pub task: String,
    pub task_label: String,
    pub reason: String,
    pub matched_cue: String,
}

/// Structured system prompt for optional LLM-assisted intent classification (model-agnostic).
pub const LLM_CLASSIFIER_PROMPT: &str = r#"Classify the user's message into one execution mode and return STRICT JSON only:
{"mode":"standard"|"autonomous_background"|"interactive_computer_use","action":"standard"|"start_background"|"start_interactive"|"steer_interactive"|"exit_interactive","confidence":0.0..1.0,"task":"cleaned task","task_label":"short <=42 char label","reason":"brief reason"}

Rules:
- NEVER hijack slash commands (leading '/'), negations ("don't do this in the background"), explanatory/diagnostic questions ("why is this background job failing?", "how do I run a process in the background?"), or non-GUI collaborative coding/reading ("walk through this code together").
- Choose "autonomous_background" when the user delegates an independent task to run on its own in the background ("on your own", "in the background", "while I grab coffee", "autonomously").
- Choose "interactive_computer_use" when the user wants direct GUI/screen control or step-by-step live guidance on their computer ("use my computer", "I'll guide you through it", "watch my instructions", "take over my screen").
- Choose "exit_interactive" when the user politely asks to stop/exit computer use ("hey fridae, please stop computer use", "stop computer use", "done with computer use")."#;

/// Mode system directive prepended when dispatching a routed mode.
pub fn mode_directive(mode: ExecutionMode) -> Option<&'static str> {
    match mode {
        ExecutionMode::Standard => None,
        ExecutionMode::AutonomousBackground => Some(
            "<execution_mode mode=\"autonomous_background\">\n\
You are running as an Autonomous Background Worker in Fridae.\n\
- Execute the user's task end-to-end autonomously without pausing for step-by-step confirmation.\n\
- Only pause or ask the user if you hit a destructive/irreversible action, credential/sign-in gate, payment, or an unresolvable blocker.\n\
- Keep tool steps focused and verify your work before finishing.\n\
- End with a concise, factual summary of what you completed (or clearly explain the blocker if it failed).\n\
</execution_mode>",
        ),
        ExecutionMode::InteractiveComputerUse => Some(
            "<execution_mode mode=\"interactive_computer_use\">\n\
You are running in Interactive Computer Use Mode (live guided GUI control).\n\
- Computer use (`drive` mode + continuous screen stream) and live voice/text guidance are active.\n\
- Execute actions incrementally on the fly as the user speaks or types instructions, keeping full context of prior steps and screen state.\n\
- Respond concisely to mid-execution course corrections and nudges without resetting the task.\n\
- Pause immediately if the user says stop, and never read or type into password fields.\n\
</execution_mode>",
        ),
    }
}

fn normalize_spaces(raw: &str) -> String {
    raw.replace(['\u{2018}', '\u{2019}'], "'")
        .replace(['\u{201C}', '\u{201D}'], "\"")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn strip_trailing_punct(s: &str) -> &str {
    s.trim().trim_end_matches(['.', '!', '?', ',', ';', ':'])
}

/// Normalize lowercase alphanumeric words for robust cue/guard checks (handling trailing punctuation).
fn lower_words(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.replace(['\u{2018}', '\u{2019}'], "'").chars() {
        if ch.is_alphanumeric() || ch == '\'' || ch == '-' {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

fn contains_phrase(haystack: &str, phrase: &str) -> bool {
    if haystack == phrase {
        return true;
    }
    let bytes = haystack.as_bytes();
    let pb = phrase.as_bytes();
    if pb.len() > bytes.len() {
        return false;
    }
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(phrase) {
        let abs = start + pos;
        let before_ok = abs == 0 || bytes[abs - 1] == b' ';
        let after = abs + pb.len();
        let after_ok = after == bytes.len() || bytes[after] == b' ';
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

/// Strip leading politeness / wake words for exit-phrase checks.
fn strip_polite_prefix(words: &str) -> String {
    let mut s = words.trim().to_string();
    const PREFIXES: &[&str] = &[
        "hey fridae ",
        "hi fridae ",
        "ok fridae ",
        "okay fridae ",
        "yo fridae ",
        "fridae ",
        "hey ",
        "okay ",
        "ok ",
        "alright ",
        "all right ",
        "thanks ",
        "thank you ",
        "please ",
        "can you please ",
        "could you please ",
        "can you ",
        "could you ",
        "would you ",
        "go ahead and ",
    ];
    loop {
        let mut changed = false;
        for p in PREFIXES {
            if let Some(rest) = s.strip_prefix(p) {
                s = rest.trim().to_string();
                changed = true;
                break;
            }
        }
        if !changed {
            break;
        }
    }
    const SUFFIXES: &[&str] = &[" please", " thanks", " thank you", " fridae", " now", " for me", " bro", " bruh"];
    loop {
        let mut changed = false;
        for p in SUFFIXES {
            if let Some(rest) = s.strip_suffix(p) {
                s = rest.trim().to_string();
                changed = true;
                break;
            }
        }
        if !changed {
            break;
        }
    }
    s
}

/// True when the utterance is a polite/explicit exit from Interactive Computer Use mode.
pub fn is_polite_exit(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') {
        return false;
    }
    let cleaned = strip_polite_prefix(&lower_words(trimmed));
    if cleaned.is_empty() {
        return false;
    }
    const EXPLICIT_EXITS: &[&str] = &[
        "stop computer use",
        "exit computer use",
        "end computer use",
        "quit computer use",
        "close computer use",
        "turn off computer use",
        "disable computer use",
        "cancel computer use",
        "leave computer use",
        "stop using my computer",
        "stop controlling my computer",
        "stop controlling the computer",
        "stop controlling my screen",
        "stop driving",
        "stop driving my computer",
        "stop skydive",
        "exit skydive",
        "disable skydive",
        "turn off skydive",
        "done with computer use",
        "we're done with computer use",
        "we are done with computer use",
        "i'm done with computer use",
        "im done with computer use",
        "that's all for computer use",
        "thats all for computer use",
        "stop screen control",
        "end screen control",
        "give me my computer back",
        "give me back control",
        "let go of my computer",
        "hand control back",
    ];
    if EXPLICIT_EXITS.contains(&cleaned.as_str()) {
        return true;
    }
    // Also catch "stop computer use mode" / "exit interactive mode" / "turn off screen control"
    const EXIT_VERBS: &[&str] = &["stop", "exit", "end", "quit", "disable", "turn off", "close", "leave", "cancel"];
    const EXIT_NOUNS: &[&str] = &[
        "computer use",
        "computer-use",
        "computer use mode",
        "interactive mode",
        "interactive computer use",
        "screen control",
        "skydive",
        "using my computer",
        "controlling my computer",
    ];
    for v in EXIT_VERBS {
        if let Some(rest) = cleaned.strip_prefix(v) {
            let rest = rest.trim().trim_start_matches("the ").trim();
            if EXIT_NOUNS.contains(&rest) {
                return true;
            }
        }
    }
    false
}

/// Broader exit check only valid when Interactive Computer Use is ALREADY active (e.g., "we're done", "you can stop").
fn is_active_session_exit(raw: &str) -> bool {
    if is_polite_exit(raw) {
        return true;
    }
    let cleaned = strip_polite_prefix(&lower_words(raw));
    matches!(
        cleaned.as_str(),
        "we're done"
            | "we are done"
            | "i'm done"
            | "im done"
            | "all done"
            | "you can stop"
            | "that's all"
            | "thats all"
            | "never mind we're done"
            | "stop listening"
            | "exit interactive"
            | "end session"
            | "stop session"
    )
}

fn is_negated_mode_request(words: &str) -> bool {
    const NEGATIONS: &[&str] = &[
        "don't do this in the background",
        "dont do this in the background",
        "do not do this in the background",
        "don't run this in the background",
        "dont run this in the background",
        "do not run this in the background",
        "don't run in the background",
        "do not run in the background",
        "not in the background",
        "don't background",
        "dont background",
        "do not background",
        "don't do it on your own",
        "dont do it on your own",
        "do not do it on your own",
        "don't do this on your own",
        "do not do this on your own",
        "not on your own",
        "don't go on your own",
        "don't work on your own",
        "don't handle this on your own",
        "don't run autonomously",
        "do not run autonomously",
        "not autonomously",
        "don't use my computer",
        "dont use my computer",
        "do not use my computer",
        "without using my computer",
        "don't control my computer",
        "do not control my computer",
        "don't take over my screen",
        "do not take over my screen",
        "don't touch my screen",
        "do not touch my screen",
        "no computer use",
        "without computer use",
        "without taking over",
    ];
    if NEGATIONS.iter().any(|p| contains_phrase(words, p)) {
        return true;
    }
    // Generic proximity negation: "don't / do not / never ... in the background / on your own / use my computer"
    let has_neg = contains_phrase(words, "don't")
        || contains_phrase(words, "dont")
        || contains_phrase(words, "do not")
        || contains_phrase(words, "never")
        || contains_phrase(words, "shouldn't")
        || contains_phrase(words, "should not")
        || contains_phrase(words, "avoid");
    if !has_neg {
        return false;
    }
    // Check if negation appears right before the mode cue (within 6 words).
    let toks: Vec<&str> = words.split_whitespace().collect();
    for (i, tok) in toks.iter().enumerate() {
        let is_neg_tok = matches!(*tok, "don't" | "dont" | "never" | "not" | "shouldn't" | "avoid" | "without");
        if !is_neg_tok {
            continue;
        }
        let end = (i + 7).min(toks.len());
        let window = toks[i..end].join(" ");
        for cue in [
            "in the background",
            "background",
            "on your own",
            "autonomously",
            "use my computer",
            "control my computer",
            "take over",
            "computer use",
        ] {
            if contains_phrase(&window, cue) {
                return true;
            }
        }
    }
    false
}

fn is_explanatory_question(raw: &str, words: &str) -> bool {
    let trimmed = raw.trim();
    let ends_question = trimmed.ends_with('?');
    const EXPLANATORY_STARTS: &[&str] = &[
        "why ",
        "how do i ",
        "how do you ",
        "how does ",
        "how to ",
        "how can i ",
        "what is ",
        "what's ",
        "whats ",
        "what are ",
        "what does ",
        "explain ",
        "can you explain ",
        "could you explain ",
        "tell me why ",
        "tell me how ",
        "describe ",
        "is the background ",
        "is this background ",
        "are background ",
        "when does ",
        "where does ",
        "does the background ",
        "did the background ",
        "debug why ",
        "help me understand ",
    ];
    if EXPLANATORY_STARTS.iter().any(|p| words.starts_with(p)) {
        return true;
    }
    // Diagnostic questions about background jobs/processes/threads/services
    if ends_question {
        const META_SUBJECTS: &[&str] = &[
            "background job",
            "background task",
            "background process",
            "background worker",
            "background thread",
            "background service",
            "background mode",
            "computer use",
            "in the background",
        ];
        const DIAGNOSTIC_WORDS: &[&str] = &[
            "failing", "failed", "broken", "stuck", "crashing", "error", "work", "works", "working", "mean",
            "difference", "happen", "happens", "happening", "process", "daemon", "systemd", "cron", "nohup",
        ];
        if META_SUBJECTS.iter().any(|s| contains_phrase(words, s))
            && DIAGNOSTIC_WORDS.iter().any(|w| contains_phrase(words, w))
        {
            return true;
        }
    }
    false
}

fn is_non_gui_collaborative_prose(words: &str) -> bool {
    // Only applies when there is NO explicit GUI/computer-use cue
    const GUI_CUES: &[&str] = &[
        "use my computer",
        "control my computer",
        "control the computer",
        "take over my screen",
        "take over my computer",
        "on my screen",
        "on my computer",
        "on my desktop",
        "on my mac",
        "my mouse",
        "my keyboard",
        "my browser",
        "click ",
        "computer use",
        "skydive",
        "watch my instructions",
        "i'll guide you",
        "ill guide you",
        "i will guide you",
        "guide you through",
    ];
    if GUI_CUES.iter().any(|c| contains_phrase(words, c)) {
        return false;
    }
    const NON_GUI_COLLAB: &[&str] = &[
        "walk through this code",
        "walk through the code",
        "walk through this file",
        "walk through this function",
        "review this code",
        "review the code",
        "review this pr",
        "read this code",
        "read through this",
        "debug this function",
        "debug this bug",
        "talk through",
        "think through",
        "brainstorm",
        "plan this together",
        "design this together",
        "go over this",
        "go through this code",
        "work through this problem",
        "work through this algorithm",
        "look at this code",
    ];
    NON_GUI_COLLAB.iter().any(|p| contains_phrase(words, p))
}

fn make_task_label(task: &str, fallback: &str) -> String {
    let cleaned = normalize_spaces(task);
    let trimmed = cleaned.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '.' | '!' | '?' | '-' | ' '));
    let src = if trimmed.is_empty() { fallback } else { trimmed };
    let mut out = String::new();
    for (i, ch) in src.chars().enumerate() {
        if i == 0 {
            for uc in ch.to_uppercase() {
                out.push(uc);
            }
        } else if i < 42 {
            out.push(ch);
        } else {
            out.push('…');
            break;
        }
    }
    out
}

fn strip_cue_from_task(raw: &str, cue: &str) -> String {
    let norm = normalize_spaces(raw);
    let low = norm.to_ascii_lowercase();
    let cleaned = if let Some(idx) = low.find(cue) {
        let before = norm[..idx].trim_end_matches([',', ';', ':', '-', ' ']);
        let after = norm[idx + cue.len()..].trim_start_matches([',', ';', ':', '.', '!', '?', '-', ' ']);
        format!("{before} {after}")
    } else {
        norm
    };
    let mut s = normalize_spaces(&cleaned);
    for lead in [
        "hey fridae ", "fridae ", "please ", "can you ", "could you ", "go ahead and ", "go ", "just ", "let's ", "lets ",
    ] {
        if s.to_ascii_lowercase().starts_with(lead) && s.len() > lead.len() + 3 {
            s = s[lead.len()..].trim().to_string();
        }
    }
    let stripped = strip_trailing_punct(&s).trim().to_string();
    if stripped.len() >= 3 { stripped } else { strip_trailing_punct(&normalize_spaces(raw)).trim().to_string() }
}

/// Deterministic natural-language intent classifier with strict routing guards.
pub fn classify(raw: &str, has_active_interactive: bool) -> Classification {
    let norm = normalize_spaces(raw);
    let trimmed = norm.trim();
    let standard = |reason: &str| Classification {
        mode: ExecutionMode::Standard,
        action: IntentAction::Standard,
        confidence: 1.0,
        task: trimmed.to_string(),
        task_label: make_task_label(trimmed, "Task"),
        reason: reason.to_string(),
        matched_cue: String::new(),
    };

    if trimmed.is_empty() {
        return standard("empty prompt");
    }
    // Guard 1: Slash commands are never hijacked.
    if trimmed.starts_with('/') {
        return standard("slash command");
    }

    let words = lower_words(trimmed);

    // Polite exit check (works both when active and when explicitly naming computer use).
    if is_polite_exit(trimmed) || (has_active_interactive && is_active_session_exit(trimmed)) {
        return Classification {
            mode: ExecutionMode::Standard,
            action: IntentAction::ExitInteractive,
            confidence: 0.96,
            task: String::new(),
            task_label: "Computer use ended".into(),
            reason: "polite exit from interactive computer use".into(),
            matched_cue: "exit_interactive".into(),
        };
    }

    // Guard 2: Negations ("don't do this in the background", "don't use my computer").
    if is_negated_mode_request(&words) {
        return standard("negated mode phrasing");
    }

    // Guard 3: Explanatory / diagnostic / how-to questions.
    if is_explanatory_question(trimmed, &words) {
        return standard("explanatory or diagnostic question");
    }

    // Guard 4: Non-GUI collaborative coding/reading prose ("walk through this code together").
    if !has_active_interactive && is_non_gui_collaborative_prose(&words) {
        return standard("non-GUI collaborative prose");
    }

    // Interactive Computer Use cues (checked before background so GUI delegation wins when explicit).
    const INTERACTIVE_STRONG: &[(&str, f32)] = &[
        ("i'll guide you through it", 0.95),
        ("ill guide you through it", 0.95),
        ("i will guide you through it", 0.95),
        ("i'll guide you through", 0.93),
        ("ill guide you through", 0.93),
        ("i will guide you through", 0.93),
        ("i'll guide you", 0.90),
        ("ill guide you", 0.90),
        ("watch my instructions", 0.94),
        ("follow my instructions", 0.91),
        ("follow my voice", 0.93),
        ("use my computer to", 0.95),
        ("use my computer and", 0.94),
        ("use my computer", 0.92),
        ("control my computer", 0.94),
        ("take over my computer", 0.95),
        ("take over my screen", 0.95),
        ("hop on my screen", 0.93),
        ("hop on my computer", 0.93),
        ("drive my computer", 0.95),
        ("drive my screen", 0.94),
        ("start computer use", 0.96),
        ("turn on computer use", 0.96),
        ("enable computer use", 0.96),
        ("interactive computer use", 0.96),
        ("guide you step by step on my", 0.92),
        ("do it together on my computer", 0.93),
        ("do this together on my screen", 0.93),
    ];

    for &(cue, conf) in INTERACTIVE_STRONG {
        if contains_phrase(&words, cue) {
            let task = strip_cue_from_task(trimmed, cue);
            return Classification {
                mode: ExecutionMode::InteractiveComputerUse,
                action: if has_active_interactive {
                    IntentAction::SteerInteractive
                } else {
                    IntentAction::StartInteractive
                },
                confidence: conf,
                task_label: make_task_label(&task, "Computer use"),
                task,
                reason: format!("matched interactive computer-use cue '{cue}'"),
                matched_cue: cue.into(),
            };
        }
    }

    // Autonomous Background Mode cues (handles trailing punctuation via `lower_words`).
    const BACKGROUND_STRONG: &[(&str, f32)] = &[
        ("in the background", 0.95),
        ("on your own", 0.92),
        ("by yourself", 0.88),
        ("while i grab coffee", 0.95),
        ("while i'm away", 0.94),
        ("while im away", 0.94),
        ("while i am away", 0.94),
        ("while i'm gone", 0.93),
        ("while im gone", 0.93),
        ("while i go", 0.89),
        ("while i step away", 0.94),
        ("while i work on something else", 0.94),
        ("while i do something else", 0.93),
        ("run autonomously", 0.95),
        ("handle autonomously", 0.94),
        ("do this autonomously", 0.95),
        ("autonomously", 0.86),
        ("without bugging me", 0.91),
        ("without asking me", 0.88),
        ("background worker", 0.90),
        ("run this in background", 0.94),
        ("do this in background", 0.94),
        ("handle this in background", 0.94),
    ];

    for &(cue, conf) in BACKGROUND_STRONG {
        if contains_phrase(&words, cue) {
            // Guard against technical mentions like "set the image in the background" / "css in the background" / "music in the background"
            if cue == "in the background" && is_visual_or_media_background(&words) {
                continue;
            }
            // Guard against bare "while i go ..." inside unrelated questions
            if cue == "while i go" && !has_delegation_verb(&words) {
                continue;
            }
            let task = strip_cue_from_task(trimmed, cue);
            return Classification {
                mode: ExecutionMode::AutonomousBackground,
                action: IntentAction::StartBackground,
                confidence: conf,
                task_label: make_task_label(&task, "Background task"),
                task,
                reason: format!("matched autonomous background cue '{cue}'"),
                matched_cue: cue.into(),
            };
        }
    }

    // "take care of [task] while I ..." pattern
    if (contains_phrase(&words, "take care of") || contains_phrase(&words, "handle"))
        && contains_phrase(&words, "while i")
    {
        let task = strip_cue_from_task(trimmed, "while i");
        return Classification {
            mode: ExecutionMode::AutonomousBackground,
            action: IntentAction::StartBackground,
            confidence: 0.90,
            task_label: make_task_label(&task, "Background task"),
            task,
            reason: "matched autonomous delegation with 'while I ...'".into(),
            matched_cue: "while i".into(),
        };
    }

    // If interactive computer use is already active, route normal follow-up commands as interactive steering.
    if has_active_interactive {
        return Classification {
            mode: ExecutionMode::InteractiveComputerUse,
            action: IntentAction::SteerInteractive,
            confidence: 0.88,
            task: trimmed.to_string(),
            task_label: make_task_label(trimmed, "Guiding"),
            reason: "active interactive computer-use session continuation".into(),
            matched_cue: "active_interactive".into(),
        };
    }

    standard("standard conversational prompt")
}

fn is_visual_or_media_background(words: &str) -> bool {
    const MEDIA_TERMS: &[&str] = &[
        "image in the background",
        "photo in the background",
        "color in the background",
        "colour in the background",
        "gradient in the background",
        "blur in the background",
        "wallpaper in the background",
        "music in the background",
        "song in the background",
        "audio in the background",
        "video in the background",
        "person in the background",
        "noise in the background",
        "css background",
        "background color",
        "background image",
    ];
    MEDIA_TERMS.iter().any(|t| contains_phrase(words, t))
}

fn has_delegation_verb(words: &str) -> bool {
    const VERBS: &[&str] = &[
        "do", "handle", "finish", "fix", "build", "run", "test", "refactor", "clean", "update", "write",
        "deploy", "implement", "take care", "work on", "check", "audit",
    ];
    VERBS.iter().any(|v| contains_phrase(words, v))
}

/// HTTP API handler for `POST /api/intent/classify`.
pub fn api_classify(body: &Value) -> Value {
    let text = body["text"].as_str().unwrap_or("");
    let chat_id = body["chat"].as_str().unwrap_or("");
    let active_interactive = body["has_active_interactive"]
        .as_bool()
        .unwrap_or_else(|| crate::execution_modes::is_interactive_for(chat_id));
    let c = classify(text, active_interactive);
    json!({
        "ok": true,
        "mode": c.mode.as_str(),
        "action": c.action.as_str(),
        "confidence": c.confidence,
        "task": c.task,
        "task_label": c.task_label,
        "reason": c.reason,
        "matched_cue": c.matched_cue,
        "directive": mode_directive(c.mode),
        "llm_prompt": LLM_CLASSIFIER_PROMPT,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_autonomous_background_prompts_including_trailing_punctuation() {
        for prompt in [
            "go do the test suite cleanup on your own.",
            "handle the migration in the background!",
            "take care of updating the docs while I grab coffee.",
            "Refactor the logger module on your own",
            "Run the benchmark suite in the background, please.",
            "Finish setting up CI autonomously.",
        ] {
            let res = classify(prompt, false);
            assert_eq!(res.mode, ExecutionMode::AutonomousBackground, "prompt: {prompt}");
            assert_eq!(res.action, IntentAction::StartBackground, "prompt: {prompt}");
            assert!(res.confidence >= 0.85, "prompt: {prompt}");
            assert!(!res.task_label.is_empty(), "prompt: {prompt}");
        }
    }

    #[test]
    fn routes_interactive_computer_use_prompts() {
        for prompt in [
            "do the form fillout, I'll guide you through it",
            "let's do the Spotify setup together, watch my instructions.",
            "use my computer to look up flights on Google",
            "take over my screen and organize my downloads",
            "control my computer to export that Figma frame",
        ] {
            let res = classify(prompt, false);
            assert_eq!(res.mode, ExecutionMode::InteractiveComputerUse, "prompt: {prompt}");
            assert_eq!(res.action, IntentAction::StartInteractive, "prompt: {prompt}");
            assert!(res.confidence >= 0.85, "prompt: {prompt}");
        }
    }

    #[test]
    fn guards_against_slash_negations_questions_and_non_gui_prose() {
        for prompt in [
            "/goal run tests in the background",
            "/swarm handle this on your own",
            "don't do this in the background",
            "Please do not run this in the background.",
            "don't use my computer for this, just explain the steps",
            "why is this background job failing?",
            "how do I run a process in the background?",
            "what is background mode in Fridae?",
            "walk through this code together",
            "let's review this code together",
            "debug this function together",
            "blur the image in the background of the hero banner",
        ] {
            let res = classify(prompt, false);
            assert_eq!(res.mode, ExecutionMode::Standard, "must not hijack: {prompt}");
            assert_eq!(res.action, IntentAction::Standard, "must not hijack: {prompt}");
        }
    }

    #[test]
    fn handles_polite_exits_and_active_steering() {
        for exit in [
            "hey fridae, please stop computer use",
            "Hey Fridae, please stop computer use.",
            "stop computer use!",
            "turn off computer use please",
            "done with computer use.",
        ] {
            let res = classify(exit, true);
            assert_eq!(res.action, IntentAction::ExitInteractive, "exit: {exit}");
            let res_inactive = classify(exit, false);
            assert_eq!(res_inactive.action, IntentAction::ExitInteractive, "explicit exit: {exit}");
        }

        let steer = classify("no, click the blue button on the left instead", true);
        assert_eq!(steer.mode, ExecutionMode::InteractiveComputerUse);
        assert_eq!(steer.action, IntentAction::SteerInteractive);

        let soft_exit = classify("okay thanks, we're done!", true);
        assert_eq!(soft_exit.action, IntentAction::ExitInteractive);
    }
}
