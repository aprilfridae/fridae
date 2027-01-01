//! A worker can operate only the disposable display attached to its current turn.
use super::{need, opt_int, words};
use crate::app_mcp::{
    Access, Call, Hints, Outcome, ToolDef, fail, invalid, obj_schema, prop_enum, prop_int,
    prop_str_max, tool_def,
};
use crate::cli_bot::desktop::{Action, Desktop};
use crate::prelude::*;

pub(super) const NAME: &str = "private_desktop";

pub(super) fn definition() -> ToolDef {
    tool_def(
        NAME,
        "Use the private desktop",
        "Use your offline Linux desktop for this turn only. Observe before each input and pass its view ID. If the image is missing, report that and stop. Never enter secrets. The desktop is discarded when the turn ends.",
        schema,
        Hints::WRITE,
        |_| Access::WritesEnvironment,
        |_| {
            words(
                "Use",
                "Using",
                "Used",
                "the private desktop",
                "Used",
                "desktop",
                "desktops",
            )
        },
        run,
    )
}

fn schema() -> Value {
    obj_schema(
        &[
            (
                "action",
                prop_enum(
                    &["observe", "editor", "terminal", "click", "type", "key"],
                    "Editor and terminal open a window.",
                ),
            ),
            ("view", prop_str_max(32, "Required for input.")),
            ("x", prop_int(0, Some(1279), "")),
            ("y", prop_int(0, Some(799), "")),
            ("text", prop_str_max(4096, "Text to type.")),
            (
                "key",
                prop_str_max(64, "Key or chord, e.g. Return or ctrl+s."),
            ),
        ],
        &["action"],
    )
}

fn run(call: &Call, args: &Object) -> Outcome {
    let denied = || {
        fail(
            "capability_denied",
            "Only an active CLI Bot worker on a headless Linux server can use its private desktop.",
        )
    };
    let a = agents::get(&call.scope.chat).ok_or_else(denied)?;
    let lease = a
        .desktop()
        .filter(|l| l.scope == *call.scope)
        .ok_or_else(denied)?;
    let check = || {
        if call.cancelled.get() {
            return Err(fail(
                "cancelled",
                "Desktop call cancelled. Observe again before continuing.",
            ));
        }
        if !a
            .desktop()
            .is_some_and(|current| Arc::ptr_eq(&current, &lease))
        {
            return Err(denied());
        }
        Ok(())
    };
    let mut slot = lease.screen.try_lock().map_err(|_| {
        fail(
            "orchestration_error",
            "A desktop operation is in progress. Observe again when it finishes.",
        )
    })?;
    check()?;
    let action = need(args, "action", "Choose a desktop action.")?;
    let error = |message: String| fail("orchestration_error", message);
    if action == "observe" {
        if slot.is_none() {
            *slot = Some(Desktop::open().map_err(error)?);
            check()?;
        }
        let frame = slot.as_mut().unwrap().observe().map_err(error)?;
        check()?;
        *lock(&call.png) = Some(frame.png);
        return Ok(json!({"view":frame.id,"width":1280,"height":800}));
    }
    let view = need(args, "view", "Observe before acting.")?;
    let coord = |key, hi| {
        opt_int(args, key, 0, hi)?
            .map(|v| v as u32)
            .ok_or_else(|| invalid("A click needs x and y."))
    };
    let input = match action {
        "editor" => Action::Editor,
        "terminal" => Action::Terminal,
        "click" => Action::Click(coord("x", 1279)?, coord("y", 799)?),
        "type" => Action::Type(
            args.str("text")
                .ok_or_else(|| invalid("Provide text to type."))?,
        ),
        "key" => Action::Key(need(args, "key", "Provide a key.")?),
        _ => return Err(invalid("Unknown desktop action.")),
    };
    let desktop = slot
        .as_mut()
        .ok_or_else(|| invalid("Observe before acting."))?;
    desktop.act(view, input).map_err(error)?;
    check()?;
    Ok(json!({"sent":true,"next":"Observe before acting again."}))
}
