//! Model-agnostic computer use tools (`screen_look`, `screen_act`, `screen_guide`) available to any chat
//! that has Computer Use enabled in Fridae. Works with Claude, Gemini, ChatGPT, Cursor, and OpenCode.

use serde_json::{Map, Value, json};

use super::{reads, words, writes_environment};
use crate::app_mcp::{Call, Hints, Labels, Outcome, Summary, ToolDef, access, fail, prop_bool, prop_str, tool_def};
use crate::skydive::{self, GuideItem};

pub fn defs() -> Vec<ToolDef> {
    vec![
        tool_def(
            "screen_look",
            "Look at the screen",
            "Read the latest change-gated frame(s) from the continuous screen stream (or capture fresh), returning image path(s), window coordinates, stream status, and open apps.",
            schema_look,
            Hints::READ,
            reads,
            labels_look,
            look,
        ),
        tool_def(
            "screen_act",
            "Control the screen",
            "Run one-command-per-line computer-use actions (`click X Y`, `double X Y`, `scroll X Y DX DY`, `type \"text\"`, `press cmd+l`, `open \"App\"`, `wait MS`) in this chat's active mode (background, drive, or dry_run).",
            schema_act,
            Hints::WRITE,
            writes_environment,
            labels_act,
            act,
        ),
        tool_def(
            "screen_guide",
            "Draw guide overlays",
            "Show or clear click-through Guide annotations (`box`, `arrow`, `step`, `label`, `answer`) on screen without clicking or typing.",
            schema_guide,
            Hints::WRITE,
            writes_environment,
            labels_guide,
            guide,
        ),
    ]
}

fn schema_look() -> Value {
    json!({
        "type": "object",
        "properties": {
            "frames": {
                "type": "integer",
                "minimum": 1,
                "maximum": 6,
                "description": "How many recent change-gated stream frames to return (default 1; pass 2-4 to see recent motion/animations)."
            },
            "fresh": prop_bool("Force an immediate fresh OS capture instead of using a warm buffered stream frame.")
        },
        "additionalProperties": false
    })
}

fn schema_act() -> Value {
    json!({
        "type": "object",
        "properties": {
            "commands": {
                "type": "array",
                "items": { "type": "string" },
                "description": "One-command-per-line actions, e.g. [\"click 420 260\", \"type \\\"Coastal ambience\\\"\", \"press return\"]."
            }
        },
        "required": ["commands"],
        "additionalProperties": false
    })
}

fn schema_guide() -> Value {
    json!({
        "type": "object",
        "properties": {
            "clear": prop_bool("Clear existing guide overlays before adding new items (or alone to clear everything)."),
            "answer": prop_str("Optional written guide card text (supports short steps and code/keycaps)."),
            "items": {
                "type": "array",
                "description": "Guide overlay shapes: {kind: box|arrow|step|label|answer, x, y, w?, h?, x2?, y2?, num?, text?}.",
                "items": { "type": "object" }
            }
        },
        "additionalProperties": false
    })
}

fn labels_look(_: &Map<String, Value>) -> (Labels, Summary) {
    words("Look", "Looking at the screen", "Looked at the screen", "screen", "Looked at", "screen", "screens")
}

fn labels_act(_: &Map<String, Value>) -> (Labels, Summary) {
    words("Act", "Controlling the screen", "Acted on the screen", "screen", "Ran", "screen action", "screen actions")
}

fn labels_guide(_: &Map<String, Value>) -> (Labels, Summary) {
    words("Guide", "Drawing guide overlay", "Drew guide overlay", "guide", "Drew", "guide", "guides")
}

fn look(call: &Call, args: &Map<String, Value>) -> Outcome {
    let _caller = access::read_caller(call.scope)?;
    if !skydive::is_enabled_for(&call.scope.chat) {
        return Err(fail("disabled", "Computer use is off for this chat. Turn on Screen in the composer first."));
    }
    let frames = args.get("frames").and_then(Value::as_u64).unwrap_or(1).clamp(1, 6) as usize;
    let fresh = args.get("fresh").and_then(Value::as_bool).unwrap_or(false);
    Ok(skydive::look_buffered(&call.scope.chat, frames, fresh))
}

fn act(call: &Call, args: &Map<String, Value>) -> Outcome {
    let _caller = access::writing_caller(call.scope)?;
    let cmds: Vec<String> = args
        .get("commands")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default();
    if cmds.is_empty() {
        return Err(fail("invalid_request", "Pass a non-empty `commands` array."));
    }
    skydive::run_actions(&call.scope.chat, &cmds).map_err(|e| fail("skydive_error", e))
}

fn guide(call: &Call, args: &Map<String, Value>) -> Outcome {
    let _caller = access::writing_caller(call.scope)?;
    if !skydive::is_enabled_for(&call.scope.chat) {
        return Err(fail("disabled", "Computer use is off for this chat. Turn on Screen in the composer first."));
    }
    let clear = args.get("clear").and_then(Value::as_bool).unwrap_or(false);
    let mut items = Vec::new();
    if let Some(arr) = args.get("items").and_then(Value::as_array) {
        for v in arr {
            let kind = v["kind"].as_str().unwrap_or("box").to_string();
            items.push(GuideItem {
                id: v["id"].as_str().unwrap_or("").to_string(),
                kind,
                x: v["x"].as_f64().unwrap_or(0.0),
                y: v["y"].as_f64().unwrap_or(0.0),
                w: v["w"].as_f64().unwrap_or(0.0),
                h: v["h"].as_f64().unwrap_or(0.0),
                x2: v["x2"].as_f64().unwrap_or(0.0),
                y2: v["y2"].as_f64().unwrap_or(0.0),
                num: v["num"].as_u64().unwrap_or(0) as u32,
                text: v["text"].as_str().unwrap_or("").to_string(),
            });
        }
    }
    if let Some(ans) = args.get("answer").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) {
        items.push(GuideItem {
            id: String::new(),
            kind: "answer".into(),
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            x2: 0.0,
            y2: 0.0,
            num: 0,
            text: ans.trim().to_string(),
        });
    }
    if clear && items.is_empty() {
        skydive::clear_guide();
        return Ok(json!({"ok": true, "cleared": true, "items": []}));
    }
    let active = skydive::add_guide_items(items, clear);
    Ok(json!({"ok": true, "items": active}))
}
