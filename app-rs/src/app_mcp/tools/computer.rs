//! `computer`: what a server Bot does on its own computer (`crate::computer`). The right to it is the turn's
//! (`agents::computer`), asked for anew before each step.
use super::{need, opt_bool, opt_int, text, words};
use crate::app_mcp::{Access, Call, Failure, Hints, Outcome, ToolDef, card, fail, invalid, obj_schema, prop_bool, prop_enum, prop_int, prop_str_max, tool_def};
use crate::computer::{self, sign_in::Ended, work::Act};
use crate::prelude::*;
use crate::store_util::flat_ws;

pub(super) const NAME: &str = "computer";
const ACTIONS: [&str; 24] = ["open", "read", "click", "fill", "type", "press", "scroll", "hover", "drag", "back", "forward", "reload", "tab", "close_tab", "wait", "answer", "look", "app", "logins", "sign_in", "ask_sign_in", "double_click", "give_file", "save_file"];

pub(super) fn definition() -> ToolDef {
    tool_def(NAME, "Use your computer",
        "Use your own computer: a real browser on a screen the user can watch. It stays as you leave it, sign-ins included. `open` a url, then `click` and `fill` by the refs ([e12]) in the page text each step returns. `sign_in` uses a saved login; `ask_sign_in` has the user do a sign-in, code or CAPTCHA on your screen. `look` gives a picture; for things without a ref, click x and y on it with its `view`. Never put a password in `text`.",
        schema, Hints::WRITE, |_| Access::WritesEnvironment, labels, run)
}

fn schema() -> Value {
    obj_schema(&[
        ("action", prop_enum(&ACTIONS, "")),
        ("url", prop_str_max(4096, "open.")),
        ("new_tab", prop_bool("open: beside the page that is there.")),
        ("ref", prop_str_max(16, "What to act on, e.g. e12.")),
        ("text", prop_str_max(20_000, "fill, type, wait (words to appear), answer. For a select: the option.")),
        ("enter", prop_bool("fill, type: press Enter after it.")),
        ("key", prop_str_max(64, "press: e.g. Enter, Tab, ctrl+a.")),
        ("direction", prop_enum(&["down", "up", "left", "right"], "scroll.")),
        ("x", prop_int(0, Some(1279), "click, drag: on the picture of `look`.")),
        ("y", prop_int(0, Some(799), "")),
        ("to_x", prop_int(0, Some(1279), "drag.")),
        ("to_y", prop_int(0, Some(799), "")),
        ("view", prop_str_max(32, "The picture x and y are from.")),
        ("button", prop_enum(&["left", "right", "middle"], "click at x and y.")),
        ("n", prop_int(1, Some(100), "tab, close_tab: which.")),
        ("from", prop_int(0, None, "read: the line to go on from.")),
        ("seconds", prop_int(1, Some(40), "wait.")),
        ("yes", prop_bool("answer: OK or Cancel to the page's own question.")),
        ("app", prop_enum(&["editor", "terminal"], "app.")),
        ("file", prop_str_max(1000, "give_file: a file's path, for the box or button `ref`. save_file: a download's name.")),
        ("login", prop_str_max(320, "sign_in: which, when several fit (its label or username).")),
        ("submit", prop_bool("sign_in: false only fills in.")),
        ("reason", prop_str_max(300, "ask_sign_in: one plain sentence for the user: what you need them to do and why.")),
    ], &["action"])
}

fn labels(args: &Object) -> (crate::app_mcp::Labels, crate::app_mcp::Summary) {
    match args.text("action") {
        "sign_in" => words("Use", "Using", "Used", "a saved login", "Used a saved login", "time", "times"),
        "ask_sign_in" => words("Ask", "Asking", "Asked", "you to sign in on its computer", "Asked for a sign-in", "time", "times"),
        "look" => words("Look at", "Looking at", "Looked at", "its screen", "Looked at its screen", "time", "times"),
        "open" => words("Open", "Opening", "Opened", "a website", "Opened", "website", "websites"),
        _ => words("Use", "Using", "Used", "its computer", "Used its computer", "time", "times"),
    }
}

fn act_of(args: &Object, action: &str, folder: Option<String>) -> Result<Act, Failure> {
    let r = || need(args, "ref", "Give the `ref` of what you mean.").map(str::to_string);
    let place = |k: &str, hi| opt_int(args, k, 0, hi)?.ok_or_else(|| invalid("Give x and y."));
    let view = || need(args, "view", "Look at the screen first, and give the `view` of that picture with x and y.").map(str::to_string);
    // (kept as it is: the space at the end of a line is a space)
    let raw = || args.str("text").map(str::to_string).ok_or_else(|| invalid("Give `text`."));
    let enter = opt_bool(args, "enter")? == Some(true);
    let twice = action == "double_click";
    Ok(match action {
        "open" => Act::Open { url: need(args, "url", "Give the `url`.")?.into(), new_tab: opt_bool(args, "new_tab")? == Some(true) },
        "read" => Act::Read { from: opt_int(args, "from", 0, 1_000_000)?.unwrap_or(0) as usize },
        "click" | "double_click" if text(args, "ref").is_some() => Act::Click { r: r()?, twice },
        "click" | "double_click" if args.get("x").is_none() => return Err(invalid("Give the `ref` of what to press, or x, y and `view`.")),
        "click" | "double_click" => Act::ClickAt { x: place("x", 1279)?, y: place("y", 799)?, view: view()?, button: match text(args, "button") { Some("right") => 3, Some("middle") => 2, _ => 1 }, twice },
        "drag" => Act::Drag { x: place("x", 1279)?, y: place("y", 799)?, to_x: place("to_x", 1279)?, to_y: place("to_y", 799)?, view: view()? },
        "hover" => Act::Hover { r: r()? },
        "fill" => Act::Fill { r: r()?, text: raw()?, enter },
        "type" => Act::Type { text: raw()?, enter },
        "press" => Act::Press { key: need(args, "key", "Give the `key`.")?.into() },
        "scroll" => { let (dx, dy) = match text(args, "direction") { Some("up") => (0, -1), Some("left") => (-1, 0), Some("right") => (1, 0), _ => (0, 1) }; Act::Scroll { r: text(args, "ref").map(str::to_string), dx, dy } }
        "back" => Act::Back,
        "forward" => Act::Forward,
        "reload" => Act::Reload,
        "tab" | "close_tab" => Act::Tab { n: opt_int(args, "n", 1, 100)?.ok_or_else(|| invalid("Give the tab's number, `n`."))? as usize, close: action == "close_tab" },
        "wait" => Act::Wait { text: text(args, "text").map(str::to_string), secs: opt_int(args, "seconds", 1, 40)?.unwrap_or(10) as u64 },
        "answer" => Act::Answer { yes: opt_bool(args, "yes")?.ok_or_else(|| invalid("Give `yes`: true or false."))?, text: text(args, "text").map(str::to_string) },
        "look" => Act::Look,
        "app" => Act::App { terminal: match text(args, "app") { Some("terminal") => true, Some("editor") => false, _ => return Err(invalid("Which `app`: editor or terminal?")) } },
        "give_file" => Act::GiveFile { r: text(args, "ref").map(str::to_string), file: need(args, "file", "Give the `file`'s path.")?.into(), folder: folder.map(PathBuf::from) },
        "save_file" => Act::SaveFile { name: need(args, "file", "Give the download's name as `file`.")?.into() },
        "logins" => Act::Logins,
        "sign_in" => Act::SignIn { login: text(args, "login").map(str::to_string), submit: opt_bool(args, "submit")? != Some(false) },
        _ => return Err(invalid(format!("Unknown action. Use {}.", ACTIONS.join(", ")))),
    })
}

fn run(call: &Call, args: &Object) -> Outcome {
    let denied = || fail("capability_denied", "Only a Bot on a headless Linux server has a computer, while its own turn runs.");
    let agent = agents::get(&call.scope.chat).ok_or_else(denied)?;
    let lease = agent.computer_for(call.scope).ok_or_else(denied)?;
    let action = need(args, "action", "Choose an `action`.")?;
    let c = computer::of(&lease.owner);
    let bad = |m: String| fail("orchestration_error", m);
    let over = || call.cancelled.get() || agent.computer_for(call.scope).is_none();
    if action == "ask_sign_in" {
        let reason = flat_ws(need(args, "reason", "Say in `reason` what the user has to do.")?);
        return match computer::sign_in::ask(&c, &agent, &call.scope.ai, &reason, call.cancelled).map_err(bad)? {
            Ended::On(page) => Ok(page),
            Ended::Waiting => Ok(json!({"waiting": true, "next": "The card is still open: the user may be at it. Call ask_sign_in again now to go on waiting. If you end your turn, the card closes."})),
            Ended::Not(card::Answer::TimedOut) => Err(fail("timed_out", "The user did not get to it in time. Say in your reply what you need, and end with STATUS: NEEDS YOU.")),
            Ended::Not(how) => Err(card::failure_of(&how).unwrap_or_else(|| bad("The card closed.".into()))),
        };
    }
    let (out, picture) = c.act(&agent.id, act_of(args, action, agent.work_folder().or_else(|| agent.project()))?, &over).map_err(bad)?;
    if over() { return Err(fail("cancelled", "The call was cancelled. The step may have happened: read the page before you go on.")); }
    if let Some(p) = picture { *lock(&call.picture) = Some(("image/jpeg", p)); }
    Ok(out)
}

#[cfg(all(test, target_os = "linux"))]
#[path = "computer_tests.rs"]
mod tests;
