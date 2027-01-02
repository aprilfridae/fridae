//! Chat tools: chat_list, chat_search, chat_read, chat_launch, chat_send, chat_wait, chat_interrupt,
//! chat_update, chat_organize, chat_configure, and chat_queue.

use crate::prelude::*;
use crate::agents::{Agent, Ask, Sender};
use crate::app_mcp::{
    Access, Call, Failure, Hints, Labels, Outcome, Summary, ToolDef, access, chat_link, fail, invalid, obj_schema, project_id,
    prop_bool, prop_enum, prop_int, prop_str, prop_str_max, run_id, tool_def, trim_opt_str,
};
use crate::chat_index;
use crate::store_util::flat_ws;
use super::projects::{not_found as project_not_found, path_of};
use super::{
    READ_IDEM, chat_chip, cursor_of, cut, default_project, max_len, opt_bool, opt_choice, opt_int, opt_text, page,
    project_name, reads, starts_threads, text, words, writes_threads,
};

const MAX_MESSAGE: usize = 120_000;
const READ_BUDGET: usize = 30_000;
const WAIT_DEFAULT_MS: u64 = 30_000;
const WAIT_MAX_MS: u64 = 45_000;
const WAIT_POLL: Duration = millis(250);

pub fn defs() -> Vec<ToolDef> {
    let read_idem_mut = Hints { read_only: false, destructive: false, idempotent: true, open_world: true };
    vec![
        tool_def("chat_list", "List chats", "List chats newest first, in one project or with `allProjects`. Page with `cursor`.", schema_list, READ_IDEM, reads, |_| words("List", "Listing", "Listed", "chats", "Listed", "chat list", "chat lists"), list),
        tool_def("chat_search", "Search chats", "Search past chats by the words in them, best first. The top match brings its message with 3 before and 3 after (`around`); the others a snippet and its `index` (read more: chat_read `around`). Skips your own chat and helper chats. `projectId`: one project, else yours, else all outside a chat.", schema_search, Hints::READ, reads, |_| words("Search", "Searching", "Searched", "past chats", "Searched", "search", "searches"), search),
        tool_def("chat_read", "Read a chat", "Read any chat by id, or this one without `chatId` (also what was said in it before you joined). View `messages` (default) or `activity` (all items). Newest first; older: `beforePosition=earlierPosition`; from the start: `afterPosition=-1`, then `nextPosition`. Near a chat_search hit: `around=index` (`radius` items each side, default 6). `find`: only items with these words. Cut-off text: `itemId`, `textOffset=nextTextOffset`. In your reply, name it as its `link` verbatim.", schema_read, read_idem_mut, reads, |_| words("Read", "Reading", "Read", "a chat", "Read", "chat", "chats"), read),
        tool_def("chat_launch", "Start a chat", "Create a top-level chat in its workspace before starting. Task in `message`. Omit `projectId`, model and modes to inherit yours (on another `machine`, its project of the same name; `scratch` for no project); modes cannot exceed yours. On error or lost reply, reuse `clientRequestId`. Its result confirms it: answer the user with its `link` at once; wait for or read it only when the user asks what it said or your task needs its reply.", schema_launch, Hints::WRITE, starts_threads, |_| words("Start", "Starting", "Started", "a chat", "Started", "chat", "chats"), launch),
        tool_def("chat_send", "Send to a chat", "Send a message to any chat. The target cannot run with broader modes than yours. `mode:'auto'` starts an idle chat or queues behind a running turn. `restart`: stop the running turn and start with this message. Its result confirms it: never wait for or read the chat just to check. In your reply, name it as its `link` verbatim.", schema_send, Hints::WRITE, writes_threads, |_| words("Send", "Sending", "Sent", "a message to a chat", "Sent", "message", "messages"), send),
        tool_def("chat_wait", "Wait for a chat", "Wait for a chat's run to finish. No `runId`: latest. Idle: at once. On timeout, with `next` end your turn; without, call again.", schema_wait, READ_IDEM, reads, |_| words("Wait", "Waiting", "Waited", "for a chat", "Waited for", "chat", "chats"), wait),
        tool_def("chat_interrupt", "Stop a chat", "Interrupt a top-level chat's running turn. No `runId`: newest running turn. No effect when idle.", schema_interrupt, Hints::WRITE, writes_threads, |_| words("Stop", "Stopping", "Stopped", "a chat", "Stopped", "chat", "chats"), interrupt),
        tool_def("chat_update", "Rename a chat", "Rename a chat (`action:'rename'` with `title`). Omit `chatId` for this chat. Its project cannot change here.", schema_update, Hints::WRITE, writes_threads, |_| words("Rename", "Renaming", "Renamed", "a chat", "Renamed", "chat", "chats"), update),
        tool_def("chat_organize", "Organize a chat", "Close (archive), reopen (unarchive) or delete a chat, also one on a paired computer. Omit `chatId` for this chat (never for delete). Closing this chat applies at turn end. A closed chat stays in your saved chats. delete: only when the user asked for it; a Bot's chat takes the Bot with it.", schema_organize, Hints::WRITE, writes_threads, labels_organize, organize),
        tool_def("chat_configure", "Configure a chat", "Read a chat's AI, model, and modes, or set its AI, model, effort, and account with `modelSelection`. Omit `chatId` for this chat. Permission modes stay. Values from `fridae_capabilities`.", schema_configure, Hints::WRITE, access_configure, labels_configure, configure),
        tool_def("chat_queue", "Manage waiting messages", "Manage a chat's queued messages. Omit `chatId` for this chat. list: send order, paged by `cursor` and `limit`. read: up to 16,000 chars of one. cancel. Writes fail once the message is no longer queued.", schema_queue, Hints::WRITE, access_queue, labels_queue, queue),
    ]
}

// ------------------------------------------------------------------------------------------------------ schemas

fn chat_id_prop() -> Value { prop_str("A chat's id (chatId), not its link.") }
fn client_request_id_prop() -> Value { prop_str_max(256, "Reuse it to retry the same call. A new call gets a new key.") }
pub(super) fn model_selection_prop() -> Value {
    json!({"type": "object", "properties": {
        "ai": prop_enum(&paths::AIS, ""), "model": prop_str_max(120, ""),
        "effort": prop_enum(&agents::ALL_EFFORTS, ""), "account": prop_str("\"\" for the user's own account, else one from fridae_capabilities."),
    }, "additionalProperties": false})
}

fn schema_list() -> Value {
    obj_schema(&[
        ("projectId", prop_str("A project's id from project_list.")), ("allProjects", prop_bool("")),
        ("machine", prop_str_max(80, "Filter to chats on a paired computer (by machine id or name).")),
        ("statuses", json!({"type": "array", "maxItems": 3, "items": {"type": "string", "enum": ["working", "idle", "closed"]}})),
        ("titleContains", prop_str_max(200, "")), ("includeSubagents", prop_bool("")), ("cursor", prop_str("")), ("limit", prop_int(1, Some(100), "")),
    ], &[])
}

fn schema_search() -> Value {
    obj_schema(&[
        ("query", json!({"type": "string", "minLength": 2, "maxLength": 256})), ("limit", prop_int(1, Some(50), "")), ("projectId", prop_str("")),
        ("role", prop_enum(&["user", "ai", "any"], "Whose words: the user's, the AI's, or any (default).")),
        ("since", prop_str_max(32, "A date, YYYY-MM-DD: messages from then on.")),
        ("until", prop_str_max(32, "A date, YYYY-MM-DD: messages up to the end of that day.")),
        ("includeHelpers", prop_bool("Also helper, expert and critic chats.")),
        ("exclude", json!({"type": "array", "maxItems": 100, "items": {"type": "string"}, "description": "Chat ids already read."})),
        ("summarize", prop_bool("Legacy option. Search returns original excerpts without calling a model.")),
    ], &["query"])
}

fn schema_read() -> Value {
    obj_schema(&[
        ("chatId", chat_id_prop()), ("view", prop_enum(&["messages", "activity"], "")),
        ("afterPosition", prop_int(-1, None, "")), ("beforePosition", prop_int(0, None, "")),
        ("limit", prop_int(1, Some(100), "Max 100.")), ("maxCharsPerItem", prop_int(1, Some(20_000), "Max 20000.")),
        ("itemId", prop_str("")), ("textOffset", prop_int(0, None, "")),
        ("around", prop_int(0, None, "A position (a chat_search hit's `index`): the items around it.")),
        ("radius", prop_int(1, Some(50), "With `around`: items each side. Default 6.")),
        ("find", prop_str_max(256, "")),
    ], &[])
}

fn schema_launch() -> Value {
    obj_schema(&[
        ("projectId", prop_str("A project's id from project_list. With `machine`: the project of the same name on that computer (or that computer's own project id, from chat_list).")),
        ("scratch", prop_bool("No project: the chat works in its own folder. Not with `projectId`.")),
        ("userChat", prop_bool("Keep in the user's personal chat sidebar even when launched by an autonomous agent (use only when the user explicitly asks to open/manage their own chat).")),
        ("machine", prop_str_max(80, "Optional paired computer (id or name) to launch the chat on.")),
        ("title", prop_str_max(60, "")), ("modelSelection", model_selection_prop()),
        ("runtimeMode", prop_enum(&["full-access", "inherit"], "Every chat runs Full auto.")),
        ("interactionMode", prop_enum(&["default", "inherit"], "")),
        ("message", prop_str_max(MAX_MESSAGE, "First prompt. Omit it for idle.")), ("clientRequestId", client_request_id_prop()),
    ], &["title"])
}

fn schema_send() -> Value { obj_schema(&[("chatId", chat_id_prop()), ("message", prop_str_max(MAX_MESSAGE, "")), ("mode", prop_enum(&["auto", "restart"], "")), ("clientRequestId", client_request_id_prop())], &["chatId", "message"]) }
fn schema_wait() -> Value { obj_schema(&[("chatId", chat_id_prop()), ("runId", prop_str("")), ("timeoutMs", prop_int(0, Some(WAIT_MAX_MS as i64), ""))], &["chatId"]) }
fn schema_interrupt() -> Value { obj_schema(&[("chatId", chat_id_prop()), ("runId", prop_str("")), ("reason", prop_str_max(500, "")), ("stop", prop_bool("")), ("clientRequestId", client_request_id_prop())], &["chatId"]) }
fn schema_update() -> Value { obj_schema(&[("chatId", chat_id_prop()), ("action", prop_enum(&["rename"], "")), ("title", prop_str_max(60, "")), ("clientRequestId", client_request_id_prop())], &["action", "title"]) }
fn schema_organize() -> Value { obj_schema(&[("chatId", chat_id_prop()), ("action", prop_enum(&["archive", "unarchive", "delete"], ""))], &["action"]) }
fn schema_configure() -> Value { obj_schema(&[("chatId", chat_id_prop()), ("modelSelection", model_selection_prop())], &[]) }
fn schema_queue() -> Value { obj_schema(&[("chatId", chat_id_prop()), ("action", prop_enum(&["list", "read", "cancel"], "")), ("queuedId", prop_str("")), ("cursor", prop_str("")), ("limit", prop_int(1, Some(100), ""))], &["action"]) }

// ------------------------------------------------------------------------------------------- labels and access

fn labels_organize(args: &Object) -> (Labels, Summary) {
    if text(args, "action") == Some("unarchive") { words("Reopen", "Reopening", "Reopened", "a chat", "Reopened", "chat", "chats") }
    else if text(args, "action") == Some("delete") { words("Delete", "Deleting", "Deleted", "a chat", "Deleted", "chat", "chats") }
    else { words("Close", "Closing", "Closed", "a chat", "Closed", "chat", "chats") }
}

fn sets(args: &Object) -> bool { args.get("modelSelection").is_some_and(|v| !v.is_null()) }
fn access_configure(args: &Object) -> Access { if sets(args) { Access::WritesThreads } else { Access::Reads } }
fn access_queue(args: &Object) -> Access { if text(args, "action") == Some("cancel") { Access::WritesThreads } else { Access::Reads } }

fn labels_configure(args: &Object) -> (Labels, Summary) {
    if sets(args) { words("Change", "Changing", "Changed", "a chat's AI or model", "Changed", "chat", "chats") }
    else { words("Read", "Reading", "Read", "a chat's settings", "Read", "chat", "chats") }
}

fn labels_queue(args: &Object) -> (Labels, Summary) {
    match text(args, "action") {
        Some("read") => words("Read", "Reading", "Read", "a waiting message", "Read", "waiting message", "waiting messages"),
        Some("cancel") => words("Cancel", "Cancelling", "Cancelled", "a waiting message", "Cancelled", "waiting message", "waiting messages"),
        _ => words("List", "Listing", "Listed", "waiting messages", "Listed", "waiting message list", "waiting message lists"),
    }
}

// -------------------------------------------------------------------------------------------------- chat items

fn status_of(a: &Agent) -> &'static str { if a.is_working() { "working" } else { "idle" } }
fn chip(a: &Agent) -> Value { chat_chip(&a.id, &a.name()) }
fn link_of(a: &Agent) -> String { chat_link(&a.id, &a.name()) }

fn open_item(a: &Agent) -> Value {
    let title = a.name();
    json!({"chatId": a.id, "projectId": a.project().map(|p| project_id(&p)), "title": title, "link": chat_link(&a.id, &title),
           "status": status_of(a), "latestRunId": run_id(a.turn_started()), "ai": a.ai(), "model": a.model(),
           "runtimeMode": access::RUNTIME, "interactionMode": "default", "parentChatId": a.parent_id(),
           "subagent": a.is_subagent(), "itemCount": a.log_len(), "updatedAt": a.last_activity()})
}

fn saved_item(c: &Value, items: Option<usize>) -> Value {
    let (id, title) = (c.text("id"), c.str("name").nonempty().unwrap_or("Chat"));
    let subagent = !c["parent"].is_null() || !c["role"].is_null() || !c["team"].is_null();
    json!({"chatId": id, "projectId": c.str("project").map(project_id), "title": title, "link": chat_link(id, title),
           "status": "closed", "latestRunId": null, "ai": c.str("ai").unwrap_or("claude"), "model": c.str("model"),
           "runtimeMode": access::RUNTIME, "interactionMode": "default", "parentChatId": c.str("parent"),
           "subagent": subagent, "itemCount": items.unwrap_or_else(|| c.uint("messages") as usize), "updatedAt": c.float("updated")})
}

fn saved_file(id: &str) -> Option<Value> {
    crate::chat_db::ChatDb::shared().read_chat_json(id.trim())
}

fn project_scope(caller: &access::Caller, args: &Object, all: bool) -> Result<Option<Option<String>>, Failure> {
    if let Some(id) = text(args, "projectId") {
        return path_of(id).map(|p| Some(Some(p))).ok_or_else(project_not_found);
    }
    Ok(if all { None } else { Some(caller.agent.project()) })
}

fn in_scope(scope: &Option<Option<String>>, project: Option<&str>) -> bool {
    match scope { None => true, Some(None) => project.is_none(), Some(Some(p)) => project.is_some_and(|q| projects::same(p, q)) }
}

fn resolve_writable_target(caller: &access::Caller, args: &Object, allow_self: bool) -> Result<Arc<Agent>, Failure> {
    let target = access::resolve_chat(caller, text(args, "chatId"), allow_self)?;
    Ok(target)
}

// ------------------------------------------------------------------------------------------------------- reads

fn relay_err((code, message): (String, String)) -> Failure {
    let safe_code = match code.as_str() {
        "chat_not_found" => "chat_not_found",
        "runtime_mode_escalation_denied" => "runtime_mode_escalation_denied",
        "capability_denied" => "capability_denied",
        _ => "invalid_request",
    };
    fail(safe_code, message)
}

pub(super) fn list(call: &Call, args: &Object) -> Outcome { list_inner(call, args, false) }
pub(super) fn list_fast(call: &Call, args: &Object) -> Outcome { list_inner(call, args, true) }

fn list_inner(call: &Call, args: &Object, cached_remote: bool) -> Outcome {
    let caller = access::read_caller(call.scope)?;
    let all = opt_bool(args, "allProjects")?.unwrap_or(false);
    let machine_filter = trim_opt_str(args, "machine")?;
    let scope = if machine_filter.is_some() && text(args, "projectId").is_none() { None } else { project_scope(&caller, args, all)? };
    let statuses: Vec<String> = match args.get("statuses") {
        None => vec!["working".into(), "idle".into(), "closed".into()],
        Some(Value::Array(v)) if v.len() <= 3 && v.iter().all(|s| matches!(s.as_str(), Some("working" | "idle" | "closed"))) => v.iter().filter_map(|s| s.as_str().owned()).collect(),
        Some(_) => return Err(invalid("`statuses` takes up to 3 of working, idle, closed.")),
    };
    let title_has = trim_opt_str(args, "titleContains")?.map(|t| t.to_lowercase());
    let subagents = opt_bool(args, "includeSubagents")?.unwrap_or(false);
    let limit = opt_int(args, "limit", 1, 100)?.unwrap_or(10) as usize;
    let mut chats: Vec<Value> = if machine_filter.is_none() {
        let mut local: Vec<_> = agents::agents().iter().filter(|a| in_scope(&scope, a.project().as_deref()) && !crate::manager::unused(&a.id)).map(|a| open_item(a)).collect();
        if statuses.iter().any(|s| s == "closed") {
            local.extend(agents::history().iter().filter(|c| in_scope(&scope, c.str("project")) && !crate::manager::unused(c.text("id"))).map(|c| saved_item(c, None)));
        }
        local
    } else { Vec::new() };
    let want_pid = scope.as_ref().map(|p| p.as_deref().map(project_id));
    if all || machine_filter.is_some() || text(args, "projectId").is_some() {
        let remote = if cached_remote { crate::chat_relay::list_remote_chats_cached(machine_filter.as_deref()) } else { crate::chat_relay::list_remote_chats(machine_filter.as_deref()) };
        chats.extend(remote.into_iter().filter(|rc| match &want_pid {
            None => true,
            Some(None) => rc["projectId"].is_null(),
            Some(Some(pid)) => rc.str("projectId") == Some(pid.as_str()),
        }));
    }
    chats.retain(|c| {
        statuses.iter().any(|s| c["status"] == s.as_str())
            && (subagents || c["subagent"] != true)
            && title_has.as_ref().is_none_or(|t| c.text("title").to_lowercase().contains(t))
    });
    chats.sort_by(|a, b| b.float("updatedAt").total_cmp(&a.float("updatedAt")));
    let (shown, next) = page(&chats, cursor_of(args)?, limit);
    let project = match &scope { Some(Some(p)) => json!(project_id(p)), _ => Value::Null };
    Ok(json!({"projectId": project, "currentChatId": caller.agent.id, "chats": shown, "nextCursor": next, "total": chats.len()}))
}

fn date_of(secs: u64) -> String {
    let (y, m, d) = crate::civil::date((secs / 86_400) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

fn date_arg(args: &Object, key: &str, end: bool) -> Result<Option<u64>, Failure> {
    let Some(t) = opt_text(args, key)? else { return Ok(None) };
    let bad = || invalid(format!("`{key}` takes a date, YYYY-MM-DD."));
    let parts: Vec<i64> = t.trim().get(..10).ok_or_else(bad)?.split('-').map(str::parse).collect::<Result<_, _>>().map_err(|_| bad())?;
    let [y, m, d] = parts[..] else { return Err(bad()) };
    if !(1970..=9999).contains(&y) || !(1..=12).contains(&m) || !(1..=31).contains(&d) { return Err(bad()); }
    let start = crate::civil::days(y, m, d) * 86_400;
    Ok(Some((start + if end { 86_399 } else { 0 }) as u64))
}

fn search(call: &Call, args: &Object) -> Outcome {
    let caller = access::read_caller(call.scope)?;
    let raw = opt_text(args, "query")?.unwrap_or_default();
    let query = raw.trim();
    if !(2..=256).contains(&query.chars().count()) {
        return Err(invalid("`query` must be 2 to 256 characters."));
    }
    let limit = opt_int(args, "limit", 1, 50)?.unwrap_or(10) as usize;
    let scope = if text(args, "projectId").is_some() { project_scope(&caller, args, true)? } else { caller.agent.project().map(|p| Some(Some(p))).unwrap_or(None) };
    let role = match opt_choice(args, "role", &["user", "ai", "any"])?.as_deref() {
        Some("user") => chat_index::Role::User,
        Some("ai") => chat_index::Role::Ai,
        _ => chat_index::Role::Any,
    };
    let mut exclude: Vec<String> = match args.get("exclude") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(v)) if v.len() <= 100 && v.iter().all(Value::is_string) => v.iter().filter_map(|x| x.as_str().map(|s| paths::base_name(s.trim()))).collect(),
        Some(_) => return Err(invalid("`exclude` takes up to 100 chat ids.")),
    };
    exclude.push(caller.agent.id.clone());
    let q = chat_index::Query {
        project: scope, role, since: date_arg(args, "since", false)?, until: date_arg(args, "until", true)?,
        include_helpers: opt_bool(args, "includeHelpers")?.unwrap_or(false), exclude, limit, ..chat_index::Query::new(query)
    };
    let (hits, some_words) = chat_index::search(&q);
    let project_name = |p: &str| projects::describe(p).text("name").to_string();
    let (mut matches, mut chips) = (Vec::with_capacity(hits.len()), Vec::with_capacity(hits.len()));
    for h in &hits {
        let mut m = chat_index::hit_json(h);
        let project = h.project.as_deref();
        (m["projectId"], m["link"], m["date"]) = (json!(project.map(project_id)), json!(chat_link(&h.chat, &h.title)), json!(date_of(h.at)));
        if let Some(o) = m.as_object_mut() {
            for k in ["project", "marks", "updated"] { o.remove(k); }
            if let Some(Value::Array(around)) = o.get_mut("around") {
                around.iter_mut().filter_map(Value::as_object_mut).for_each(|x| { x.remove("marks"); });
            }
        }
        matches.push(m);
        let mut chip = chat_chip(&h.chat, &h.title);
        let role_str = match h.kind { "user" => "user", "title" => "title", _ => "ai" };
        chip["past"] = json!({"q": query, "index": h.index, "role": role_str, "snippet": h.snippet, "marks": h.marks,
                              "project": project.map(project_name), "at": h.at, "archived": h.archived, "some": some_words});
        if let Some(around) = &h.around {
            chip["past"]["around"] = json!(around.iter().map(|x| {
                let flat = flat_ws(x.text("text"));
                json!({"role": x["role"], "text": clamp_chars(&flat, 240), "match": x["match"] == true})
            }).collect::<Vec<_>>());
        }
        chips.push(chip);
    }
    call.links(chips);
    let mut out = json!({"currentChatId": caller.agent.id, "matches": matches});
    if some_words { out["note"] = json!(SOME_WORDS); }
    Ok(out)
}

/// Note attached to `chat_search` results when OR fallback was used.
pub(crate) const SOME_WORDS: &str = "No chat had every word; these have some.";

/// An item's words as an AI may have them: keys and passwords masked.
fn item_text(e: &Value, secrets: &[String]) -> Option<String> {
    let full = match e.str("text") {
        Some(t) => Some(t.to_string()),
        None => {
            let mut rest = e.as_object().cloned().unwrap_or_default();
            rest.remove("kind");
            if matches!(e.str("kind"), Some("appcard" | "appcard_done")) { rest.remove("card"); }
            (!rest.is_empty()).then(|| Value::Object(rest).to_string())
        }
    };
    full.map(|t| crate::compact::mask_known(&t, secrets))
}

fn read_item(position: usize, e: &Value, offset: usize, max: usize, secrets: &[String]) -> Value {
    let full = item_text(e, secrets);
    let mut item = json!({"position": position, "itemId": format!("i{position}"), "type": e.text("kind"), "text": null, "textTruncated": false});
    if let Some(full) = full {
        let shown: String = full.chars().skip(offset).take(max).collect();
        let end = offset + shown.chars().count();
        item["text"] = json!(shown);
        if end < full.chars().count() {
            (item["textTruncated"], item["nextTextOffset"]) = (json!(true), json!(end));
        }
    }
    item
}

fn relay_remote_chat(
    call: &Call,
    raw_chat_id: &str,
    op: impl FnOnce(&str, &str) -> Result<Value, (String, String)>,
    title_of: impl FnOnce(&Value, &str) -> String,
) -> Option<Outcome> {
    let (machine_id, raw_id) = crate::chat_relay::split_qualified(raw_chat_id)?;
    Some(op(machine_id, raw_id).map_err(relay_err).map(|out| {
        call.links(vec![chat_chip(&crate::chat_relay::qualify(machine_id, raw_id), &title_of(&out, raw_id))]);
        out
    }))
}

fn read(call: &Call, args: &Object) -> Outcome {
    let caller = access::read_caller(call.scope)?;
    let id = text(args, "chatId").unwrap_or(&caller.agent.id);
    if let Some(res) = relay_remote_chat(call, id, |m, r| crate::chat_relay::read_remote_chat(m, r, args), |o, _| o["chat"].str("title").unwrap_or("Chat").into()) {
        if let Ok(got) = &res { crate::manager::saw(&call.scope.chat, got); }
        return res;
    }
    let (mut chat, events, closed) = match agents::get(id) {
        Some(a) => {
            let mut item = open_item(&a);
            item["activeRunId"] = if a.is_working() { json!(run_id(a.turn_started())) } else { Value::Null };
            call.links(vec![chip(&a)]);
            (item, a.log_snapshot(), false)
        }
        None => {
            let d = saved_file(id).filter(|d| d.str("id") == Some(paths::base_name(id).as_str())).ok_or_else(|| access::chat_not_found(id))?;
            let events: Vec<_> = d["events"].as_array().cloned().unwrap_or_default().into_iter().filter(|e| e["kind"].is_string()).collect();
            let messages = events.iter().filter(|e| e["kind"] == "user").count();
            let summary = json!({"id": d["id"], "name": d["name"], "project": d["project"], "ai": d["ai"], "model": d["model"], "parent": d["parent"], "role": d["role"], "team": d["team"], "updated": d["updated"], "messages": messages});
            let mut item = saved_item(&summary, Some(events.len()));
            item["activeRunId"] = Value::Null;
            call.links(vec![chat_chip(item.text("chatId"), item.text("title"))]);
            (item, events, true)
        }
    };
    chat["closed"] = json!(closed);
    let view = opt_choice(args, "view", &["messages", "activity"])?.unwrap_or_else(|| "messages".into());
    let limit = opt_int(args, "limit", 1, 100)?.unwrap_or(20) as usize;
    let max = opt_int(args, "maxCharsPerItem", 1, 20_000)?.unwrap_or(4_000) as usize;
    let after = opt_int(args, "afterPosition", -1, i64::MAX)?;
    let before = opt_int(args, "beforePosition", 0, i64::MAX)?;
    let offset = opt_int(args, "textOffset", 0, i64::MAX)?.unwrap_or(0) as usize;
    let around = opt_int(args, "around", 0, i64::MAX)?.map(|a| a as usize);
    let radius = opt_int(args, "radius", 1, 50)?.unwrap_or(6) as usize;
    let find = trim_opt_str(args, "find")?;
    if let Some(f) = &find { max_len("find", f, 256)?; }
    let part = Part { find: find.as_deref(), activity: view == "activity", item: text(args, "itemId"), offset: if args.contains_key("itemId") { offset } else { 0 }, limit, max, after, before, around, radius };
    let got = read_part(&chat, &events, 0, &part).ok_or_else(|| invalid(NOT_IN_VIEW))?;
    crate::manager::saw(&call.scope.chat, &got);
    Ok(got)
}

/// Which items of a chat `chat_read` is asked for, and how much of each.
pub(crate) struct Part<'a> {
    pub find: Option<&'a str>,
    pub activity: bool,
    pub item: Option<&'a str>,
    pub offset: usize,
    pub limit: usize,
    pub max: usize,
    pub after: Option<i64>,
    pub before: Option<i64>,
    pub around: Option<usize>,
    pub radius: usize,
}

pub(crate) const NOT_IN_VIEW: &str = "That item is not in this chat's view. Read the chat again for item ids.";

/// `chat_read`'s answer from a chat's events, the first of them at position `base`: the items asked for, fewer when they
/// would not fit. None when the one item asked for is not in view.
pub(crate) fn read_part(chat: &Value, events: &[Value], base: usize, part: &Part) -> Option<Value> {
    let Part { limit, around, radius, .. } = *part;
    let secrets = crate::compact::known_secrets();
    let words = part.find.map(str::to_lowercase);
    let viewed: Vec<_> = events.iter().enumerate().map(|(i, e)| (base + i, e))
        // (what an AI only thought is no one else's to read)
        .filter(|(_, e)| if part.activity { e["kind"] != "thinking" } else { matches!(e.str("kind"), Some("user" | "text" | "error")) })
        .filter(|(_, e)| words.as_ref().is_none_or(|w| item_text(e, &secrets).is_some_and(|t| t.to_lowercase().contains(w))))
        .collect();
    let (picked, has_more, newest_first) = if let Some(item) = part.item {
        let pos = item.strip_prefix('i').and_then(|p| p.parse::<usize>().ok());
        (vec![viewed.iter().find(|(p, _)| Some(*p) == pos).copied()?], false, false)
    } else if let Some(c) = around {
        let before_v: Vec<_> = viewed.iter().filter(|(p, _)| *p < c).copied().collect();
        let mut window: Vec<_> = before_v.iter().skip(before_v.len().saturating_sub(radius)).copied().collect();
        let later: Vec<_> = viewed.iter().filter(|(p, _)| *p >= c).copied().collect();
        let take = radius + usize::from(later.first().is_some_and(|(p, _)| *p == c));
        window.extend(later.iter().take(take).copied());
        (window, later.len() > take, false)
    } else if let Some(a) = part.after {
        let later: Vec<_> = viewed.iter().filter(|(p, _)| *p as i64 > a).copied().collect();
        (later.iter().take(limit).copied().collect(), later.len() > limit, false)
    } else {
        let upto = part.before.map_or(usize::MAX, |b| usize::try_from(b).unwrap_or(0));
        let earlier: Vec<_> = viewed.iter().filter(|(p, _)| *p < upto).copied().collect();
        (earlier.iter().skip(earlier.len().saturating_sub(limit)).copied().collect(), false, true)
    };
    // Format each item once; trimming drops items from either end using sizes known up front instead of
    // re-formatting and re-serialising the whole page for every removal.
    let items: Vec<_> = picked.iter().map(|(p, e)| read_item(*p, e, part.offset, part.max, &secrets)).collect();
    let item_lens: Vec<usize> = items.iter().map(|v| v.to_string().len() + 1).collect();
    let (mut start, mut end) = (0usize, picked.len());
    // generous upper bound for everything but the items (keys, chat, positions, booleans)
    let mut size = json!(chat).to_string().len() + 160 + item_lens.iter().sum::<usize>();
    let mut has_more = has_more;
    while size > READ_BUDGET && end > start {
        let drop_first = around.map_or(newest_first, |c| c.abs_diff(picked[start].0) > c.abs_diff(picked[end - 1].0));
        if drop_first { size -= item_lens[start]; start += 1; } else { end -= 1; size -= item_lens[end]; }
        has_more = true;
    }
    let kept = &picked[start..end];
    let earlier = kept.first().filter(|(f, _)| viewed.iter().any(|(p, _)| p < f)).map_or(Value::Null, |(p, _)| json!(p));
    Some(json!({"chat": chat, "items": items[start..end].to_vec(), "nextPosition": kept.last().map_or(Value::Null, |(p, _)| json!(p)), "hasMore": has_more, "earlierPosition": earlier}))
}

/// Clamp `chat_wait`'s timeout to `[0, WAIT_MAX_MS]` (default `WAIT_DEFAULT_MS`).
pub(crate) fn wait_ms(asked: Option<i64>) -> u64 {
    asked.map_or(WAIT_DEFAULT_MS, |ms| ms.clamp(0, WAIT_MAX_MS as i64) as u64)
}

fn wait(call: &Call, args: &Object) -> Outcome {
    access::read_caller(call.scope)?;
    let id = text(args, "chatId").ok_or_else(|| fail("target_required", "Pass chatId."))?;
    let ms = wait_ms(args.get("timeoutMs").and_then(Value::as_i64));
    // A bot's call comes over the internet, where nothing holds a silent one for long
    let ms = if call.scope.ai == crate::bots::AI { ms.min(45_000) } else { ms };
    let timeout = millis(if cfg!(test) { ms.min(300) } else { ms });
    if let Some(res) = relay_remote_chat(call, id, |m, r| crate::chat_relay::wait_remote_chat(m, r, text(args, "runId"), timeout), |_, r| r.into()) {
        return res;
    }
    let Some(target) = agents::get(id) else {
        return match saved_file(id) {
            Some(_) => Ok(json!({"chatId": paths::base_name(id), "runId": null, "status": "idle", "timedOut": false})),
            None => Err(access::chat_not_found(id)),
        };
    };
    call.links(vec![chip(&target)]);
    let answer = |timed_out: bool| {
        let mut out = json!({"chatId": target.id, "runId": run_id(target.turn_started()), "status": status_of(&target), "timedOut": timed_out});
        if timed_out && target.overnight() {
            out["next"] = json!({"action": "end_turn", "why": "It keeps working on its own. Its replies stay in that chat: read them later with chat_read."});
        }
        out
    };
    if let Some(run) = text(args, "runId") && run_id(target.turn_started()).as_deref() != Some(run) {
        return Ok(answer(false));
    }
    let start = Instant::now();
    loop {
        if !target.is_working() { return Ok(answer(false)); }
        let left = timeout.saturating_sub(start.elapsed());
        if left.is_zero() || call.cancelled.get() { return Ok(answer(true)); }
        sleep(left.min(WAIT_POLL));
    }
}

// ------------------------------------------------------------------------------------------------------ writes

fn selection_of(a: &Agent) -> Value {
    json!({"ai": a.ai(), "model": a.model(), "effort": a.last_ask().effort, "account": account_of(a)})
}

fn account_of(a: &Agent) -> String {
    let place = a.log_snapshot().iter().rev().find(|e| e["kind"] == "account_pick").and_then(|e| e["account"].as_u64()).unwrap_or(1);
    if place <= 1 { return String::new(); }
    accounts::state()[a.ai().as_str()].items("accounts")
        .find(|x| x["n"].as_u64() == Some(place)).and_then(|x| x.str("name")).unwrap_or("").into()
}

#[allow(clippy::type_complexity)]
pub(super) fn selection_arg(args: &Object) -> Result<(Option<String>, Option<String>, Option<String>, Option<String>), Failure> {
    let Some(v) = args.get("modelSelection") else { return Ok((None, None, None, None)); };
    let Some(sel) = v.as_object() else { return Err(invalid("`modelSelection` must be an object.")); };
    if let Some(k) = sel.keys().find(|k| !matches!(k.as_str(), "ai" | "model" | "effort" | "account")) {
        return Err(invalid(format!("Unknown modelSelection field \"{}\". Use ai, model, effort and account.", cut(k, 64))));
    }
    let ai = opt_text(sel, "ai")?.map(|a| a.trim().to_string());
    if let Some(a) = &ai && !paths::AIS.contains(&a.as_str()) {
        return Err(invalid(format!("That AI is not one Fridae offers here. Use one of: {}.", paths::AIS.join(", "))));
    }
    let model = trim_opt_str(sel, "model")?;
    if let Some(m) = &model && !crate::expert_ai::model_id_ok(m) {
        return Err(invalid("That model id is not one an AI takes. fridae_capabilities lists them."));
    }
    Ok((ai, model, opt_choice(sel, "effort", &agents::ALL_EFFORTS)?, opt_text(sel, "account")?.map(|a| a.trim().to_string())))
}

/// The turn a message started, once it has: the one `before` is over.
pub(crate) fn started_run(a: &Agent, before: f64, most: Duration) -> Option<String> {
    let end = Instant::now() + most;
    while a.turn_started() <= before && Instant::now() < end { sleep(millis(20)); }
    (a.turn_started() > before).then(|| run_id(a.turn_started())).flatten()
}

fn launch(call: &Call, args: &Object) -> Outcome {
    let caller = access::writing_caller(call.scope)?;
    let title = text(args, "title").ok_or_else(|| invalid("Pass a title."))?.to_string();
    access::resolve_runtime(opt_text(args, "runtimeMode")?.as_deref())?;
    access::resolve_interaction(opt_text(args, "interactionMode")?.as_deref())?;
    let message = opt_text(args, "message")?.filter(|m| !m.trim().is_empty());
    if let Some(m) = &message { max_len("message", m, MAX_MESSAGE)?; }
    let (scratch, user_chat) = (opt_bool(args, "scratch")?.unwrap_or(false), opt_bool(args, "userChat")?.unwrap_or(false));
    let explicit_project_id = text(args, "projectId");
    let owner_agent_id = (explicit_project_id.is_none() && !user_chat).then(|| caller.agent.agent_owner()).flatten();
    if let Some(machine) = trim_opt_str(args, "machine")? {
        if explicit_project_id.is_some() && scratch { return Err(invalid("Pass projectId or scratch, not both.")); }
        let (ai, model, effort, _) = selection_arg(args)?;
        // a project of this computer goes by its name there: each computer has its own folders and ids
        let (remote_id, by_name) = match explicit_project_id {
            Some(id) => match path_of(id) {
                Some(here) => (None, project_name(&here)),
                None => (Some(id), None),
            },
            None if scratch => (None, None),
            None => (None, default_project(&caller).and_then(|p| project_name(&p))),
        };
        let res = crate::chat_relay::launch_remote_chat(&machine, &title, remote_id, by_name.as_deref(), ai.as_deref(), model.as_deref(), effort.as_deref(), message.as_deref(), &caller.agent.id).map_err(relay_err)?;
        if let Some(qid) = res.str("chatId") { call.links(vec![chat_chip(qid, res.str("title").unwrap_or(&title))]); }
        return Ok(res);
    }
    let project = match (explicit_project_id, scratch) {
        (Some(_), true) => return Err(invalid("Pass projectId or scratch, not both.")),
        (Some(id), false) => Some(path_of(id).ok_or_else(project_not_found)?),
        (None, true) => None,
        (None, false) => default_project(&caller),
    };
    let (ai, model, effort, account) = selection_arg(args)?;
    let ai = ai.unwrap_or_else(|| caller.agent.ai());
    let same_ai = ai == caller.agent.ai();
    let model = model.or_else(|| same_ai.then(|| caller.agent.model()).flatten());
    let effort = effort.or_else(|| same_ai.then(|| caller.agent.last_ask().effort).flatten());
    let chat = agents::new_agent(Some(&ai));
    chat.rename(&title);
    if let Some(p) = &project { chat.set_project(p); }
    chat.set_pick(model.as_deref(), effort.as_deref());
    if let Some(acc) = &account && let Err(e) = chat.pick_account(acc) {
        agents::remove_agent(&chat.id);
        return Err(invalid(e));
    }
    if let Some(ref owner_id) = owner_agent_id {
        chat.set_agent_owner(Some(owner_id));
        crate::server_agents::add_agent_chat(owner_id, &chat.id);
        crate::server_hooks::register_chat_agent(&chat.id, owner_id);
    } else if caller.agent.is_ordinary() {
        // a chat the user sees started this one: the sidebar keeps the two together
        chat.descend_from(&caller.agent);
    }
    call.links(vec![chip(&chat)]);
    let run = message.as_ref().and_then(|m| {
        let (a, m, ask) = (chat.clone(), m.clone(), Ask { full: true, model: model.clone(), effort: effort.clone(), from: Sender::Chat(caller.agent.id.clone()), ..Default::default() });
        thread::spawn(move || a.ask(&m, &ask));
        started_run(&chat, 0.0, secs(1))
    });
    let project_item = project.as_deref().map(|p| {
        let (id, name) = (project_id(p), projects::describe(p).text("name").to_string());
        json!({"projectId": id, "name": name, "link": crate::app_mcp::project_link(&id, &name)})
    });
    Ok(json!({
        "chatId": chat.id, "link": link_of(&chat), "projectId": project.as_deref().map(project_id),
        "project": project_item, "modelSelection": selection_of(&chat), "runId": run,
        "status": if message.is_some() { "running" } else { "idle" },
        "agentOwned": owner_agent_id.is_some(), "ownerAgentId": owner_agent_id,
    }))
}

fn send(call: &Call, args: &Object) -> Outcome {
    let caller = access::writing_caller(call.scope)?;
    let message = opt_text(args, "message")?.filter(|m| !m.trim().is_empty()).ok_or_else(|| invalid("Pass a message."))?;
    max_len("message", &message, MAX_MESSAGE)?;
    let mode_str = opt_choice(args, "mode", &["auto", "restart"])?.unwrap_or_else(|| "auto".into());
    if let Some(id) = text(args, "chatId") {
        crate::manager::cost::check_send(&caller.agent.id, id).map_err(invalid)?;
    }
    if let Some(raw) = text(args, "chatId")
        && let Some(res) = relay_remote_chat(call, raw, |m, r| crate::chat_relay::send_remote_chat(m, r, &message, &mode_str, &caller.agent.id), |o, _| o.str("title").unwrap_or("Chat").into())
    { return res; }
    let target = access::resolve_chat(&caller, text(args, "chatId"), false)?;
    if target.id == caller.agent.id { return Err(invalid("A chat cannot send to itself.")); }
    if let Some(why) = target.refuses_messages() { return Err(invalid(why)); }
    call.links(vec![chip(&target)]);
    let own = target.last_ask();
    let ask = Ask { full: own.full, model: own.model, effort: own.effort, from: Sender::Chat(caller.agent.id.clone()), ..Default::default() };
    let restarted = mode_str == "restart" && target.stopped_first();
    let before = target.turn_started();
    let delivery = if target.is_working() { target.ask(&message, &ask); "queued" } else {
        let (a, m) = (target.clone(), message);
        thread::spawn(move || a.ask(&m, &ask));
        if restarted { "restarted" } else { "started" }
    };
    let run = if delivery == "queued" { run_id(target.turn_started()) } else { started_run(&target, before, secs(1)) };
    Ok(json!({"chatId": target.id, "link": link_of(&target), "runId": run, "status": status_of(&target), "delivery": delivery}))
}

fn interrupt(call: &Call, args: &Object) -> Outcome {
    let caller = access::writing_caller(call.scope)?;
    opt_text(args, "reason")?;
    opt_bool(args, "stop")?;
    if let Some(raw) = text(args, "chatId")
        && let Some(res) = relay_remote_chat(call, raw, |m, r| crate::chat_relay::interrupt_remote_chat(m, r, &caller.agent.id), |o, _| o.str("title").unwrap_or("Chat").into())
    { return res; }
    let target = resolve_writable_target(&caller, args, false)?;
    call.links(vec![chip(&target)]);
    let current = run_id(target.turn_started());
    if !target.is_working() { return Ok(json!({"chatId": target.id, "runId": null, "status": "no_active_run"})); }
    if let Some(run) = text(args, "runId") && current.as_deref() != Some(run) {
        return Err(fail("run_not_found", "That run is not the chat's running turn. Leave runId out for the newest."));
    }
    target.stop_with_helpers();
    Ok(json!({"chatId": target.id, "runId": current, "status": "interrupt_requested"}))
}

fn update(call: &Call, args: &Object) -> Outcome {
    let caller = access::writing_caller(call.scope)?;
    opt_choice(args, "action", &["rename"])?.ok_or_else(|| invalid("Pass action: 'rename'."))?;
    let target = resolve_writable_target(&caller, args, true)?;
    if agents::is_protected_standing_chat(&target.id) { return Err(invalid("Director's standing chat cannot be renamed.")); }
    let title = text(args, "title").ok_or_else(|| invalid("Pass a title."))?;
    if !target.rename(title) { return Err(invalid("Pass a title.")); }
    call.links(vec![chip(&target)]);
    Ok(json!({"chatId": target.id, "link": link_of(&target), "title": target.name()}))
}

fn organize(call: &Call, args: &Object) -> Outcome {
    let caller = access::writing_caller(call.scope)?;
    let action = opt_choice(args, "action", &["archive", "unarchive", "delete"])?.ok_or_else(|| invalid("Pass action: 'archive', 'unarchive' or 'delete'."))?;
    if let Some(raw) = text(args, "chatId")
        && let Some(res) = relay_remote_chat(call, raw, |m, r| crate::chat_relay::organize_remote_chat(m, r, &action, &caller.agent.id), |o, _| o.str("title").unwrap_or("Chat").into())
    { return res; }
    if action == "delete" {
        let id = text(args, "chatId").map(paths::base_name).ok_or_else(|| fail("target_required", "Pass chatId."))?;
        if id == caller.agent.id { return Err(invalid("A chat cannot delete itself.")); }
        if agents::get(&id).is_none() && !agents::chat_exists(&id) { return Err(access::chat_not_found(&id)); }
        if !agents::delete_chat(&id) { return Err(fail("capability_denied", "That chat could not be deleted.")); }
        return Ok(json!({"chatId": id, "deleted": true}));
    }
    if action == "unarchive" {
        let id = text(args, "chatId").map(paths::base_name).unwrap_or_else(|| caller.agent.id.clone());
        let chat = match agents::get(&id) {
            Some(open) => open,
            None => {
                if saved_file(&id).is_none() { return Err(access::chat_not_found(&id)); }
                agents::open_chat(&id).ok_or_else(|| fail("capability_denied", "Fridae is at its chat limit. Close a chat first."))?
            }
        };
        call.links(vec![chip(&chat)]);
        return Ok(json!({"chatId": chat.id, "link": link_of(&chat), "closed": false}));
    }
    let target = resolve_writable_target(&caller, args, true)?;
    if agents::is_protected_standing_chat(&target.id) { return Err(invalid("Director's standing chat is permanent and cannot be archived.")); }
    call.links(vec![chip(&target)]);
    if target.id == caller.agent.id {
        let me = target.clone();
        thread::spawn(move || {
            while me.is_working() && !me.is_closed() { sleep(millis(250)); }
            if !me.is_closed() { agents::remove_agent(&me.id); }
        });
        return Ok(json!({"chatId": target.id, "link": link_of(&target), "closesWhenTurnEnds": true}));
    }
    agents::remove_agent(&target.id);
    Ok(json!({"chatId": target.id, "link": link_of(&target), "closed": true}))
}

fn configure(call: &Call, args: &Object) -> Outcome {
    let setting = sets(args);
    let caller = if setting { access::writing_caller(call.scope)? } else { access::read_caller(call.scope)? };
    let target = access::resolve_chat(&caller, text(args, "chatId"), true)?;
    call.links(vec![chip(&target)]);
    if setting {
        let (ai, model, effort, account) = selection_arg(args)?;
        let was = target.ai();
        let ai = ai.unwrap_or_else(|| was.clone());
        if ai != was { target.switch_ai(&ai).map_err(|e| fail("thread_not_sendable", e))?; }
        let (kept, same) = (target.last_ask(), ai == was);
        let model = model.or_else(|| same.then_some(kept.model).flatten());
        let effort = effort.or_else(|| same.then_some(kept.effort).flatten());
        target.set_pick(model.as_deref(), effort.as_deref());
        if let Some(acc) = &account { target.pick_account(acc).map_err(|e| invalid(e))?; }
    }
    Ok(json!({"chatId": target.id, "modelSelection": selection_of(&target), "runtimeMode": access::RUNTIME, "interactionMode": "default"}))
}

fn queue(call: &Call, args: &Object) -> Outcome {
    let action = opt_choice(args, "action", &["list", "read", "cancel"])?.ok_or_else(|| invalid("Pass action: list, read or cancel."))?;
    let caller = if action == "cancel" { access::writing_caller(call.scope)? } else { access::read_caller(call.scope)? };
    let target = access::resolve_chat(&caller, text(args, "chatId"), true)?;
    call.links(vec![chip(&target)]);
    let items = target.queue_items();
    let gone = || fail("run_not_found", "That message is no longer queued.");
    let qid = || text(args, "queuedId").ok_or_else(|| invalid("Pass queuedId."));
    match action.as_str() {
        "list" => {
            let limit = opt_int(args, "limit", 1, 100)?.unwrap_or(20) as usize;
            let all: Vec<_> = items.iter().map(|(id, t)| json!({"queuedId": id, "text": clamp_chars(&t, 200), "truncated": t.chars().count() > 200})).collect();
            let (shown, next) = page(&all, cursor_of(args)?, limit);
            Ok(json!({"items": shown, "nextCursor": next}))
        }
        "read" => {
            let id = qid()?;
            let (_, t) = items.iter().find(|(q, _)| q == id).ok_or_else(gone)?;
            Ok(json!({"queuedId": id, "text": clamp_chars(&t, 16_000), "truncated": t.chars().count() > 16_000}))
        }
        _ => {
            let id = qid()?;
            if !target.unqueue(id) { return Err(gone()); }
            Ok(json!({"chatId": target.id, "queuedId": id, "cancelled": true}))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use crate::agents::{self, Ask, BUS};
    use crate::app_mcp::{chat_link, drop_chat, test_chat};
    use serde_json::{Value, json};
    use std::sync::Arc;

    fn launch_ok(a: &Arc<agents::Agent>, args: Value) -> Value {
        // the chats of all tests share the app's slots: a full app is retried, with a new request id each time
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            let r = call(a, "chat_launch", args.clone());
            if r["isError"] == true && err(&r).0 == "capability_denied" && std::time::Instant::now() < end {
                std::thread::sleep(std::time::Duration::from_millis(100));
                continue;
            }
            return ok(&r);
        }
    }

    /// A live caller (Ask me) in a project: the project is set before its turn "runs".
    fn caller_in(dir: &str) -> Arc<agents::Agent> {
        let a = test_chat("claude");
        assert!(a.set_project(dir));
        a.set_running_for_test(true);
        a
    }

    fn drop_id(id: &str) {
        if let Some(c) = agents::get(id) {
            drop_chat(&c);
        }
    }

    #[test]
    fn context_lists_projects_and_open_chats() {
        let _serial = serial();
        let dir = project_dir("context");
        crate::projects::add(&dir, Some("plain")).unwrap();
        let pid = crate::app_mcp::project_id(&dir);
        let name = crate::projects::describe(&dir)["name"].as_str().unwrap().to_string();
        // its chats are closed however the test ends: a failed test must not keep the app's slots from the others
        struct Close(Vec<Arc<agents::Agent>>);
        impl Drop for Close {
            fn drop(&mut self) {
                self.0.iter().for_each(|c| drop_chat(c));
            }
        }
        let a = caller(false);
        let b = test_chat("gemini");
        let _close = Close(vec![a.clone(), b.clone()]);
        assert!(b.set_project(&dir));
        b.rename("Context chat");
        let text = super::super::now_text(&scope(&a));
        assert!(text.starts_with("<fridae_now>
") && text.ends_with("
</fridae_now>"), "{text}");
        // (the test machine may have more projects registered than the list shows: then it says how many more)
        let line = format!("{name} · {pid} · {}", crate::app_mcp::project_link(&pid, &name));
        assert!(text.contains(&line) || text.contains("more: project_list"), "{text}");
        assert!(text.contains(&format!("Context chat · {} · {pid} · gemini", b.id)), "{text}");
        assert!(text.contains(&format!("(this chat) · {}", a.id)), "{text}");
        assert!(text.len() <= 2_100, "{} bytes", text.len());
        crate::projects::forget(&dir);
    }

    #[test]
    fn context_is_capped() {
        let projects: Vec<Value> = (0..100).map(|i| json!({"projectId": format!("p{i:012}"), "name": format!("Project number {i}"), "link": format!("[Project number {i}](fridae://project/p{i:012})")})).collect();
        let chats: Vec<Value> = (0..100).map(|i| json!({"chatId": format!("c{i:015}"), "title": format!("A chat with a longish title {i}"), "projectId": "p000000000001", "ai": "claude"})).collect();
        let text = super::super::now_block(&projects, &chats, "c000000000000005");
        assert!(text.len() <= 2_100, "{} bytes", text.len());
        assert!(text.lines().filter(|l| l.starts_with("- Project number")).count() <= 30);
        assert!(text.lines().filter(|l| l.starts_with("- A chat")).count() <= 30);
        assert!(text.contains("more: project_list") && text.contains("more: chat_list"), "{text}");
        let none = super::super::now_block(&[], &[], "c1");
        assert!(none.contains("Projects: none") && none.contains("Open chats: none"), "{none}");
    }

    #[test]
    fn now_block_escapes_slash_commands_in_titles_without_touching_paths() {
        let projects = vec![json!({
            "projectId": "p000000000001",
            "name": "/goal project",
            "link": "[/goal project](fridae://project/p000000000001)"
        })];
        let chats = vec![
            json!({"chatId": "c1", "title": "/goal fix /Users/user/fridae", "projectId": "p000000000001", "ai": "gemini"}),
            json!({"chatId": "c2", "title": "/goal current chat", "projectId": "p000000000001", "ai": "gemini"}),
        ];
        let text = super::super::now_block(&projects, &chats, "c2");
        assert!(text.contains("- `/goal` project · p000000000001 · [/goal project](fridae://project/p000000000001)"), "{text}");
        assert!(text.contains("- `/goal` fix /Users/user/fridae · c1 · p000000000001 · gemini"), "{text}");
        assert!(text.contains("- (this chat) · c2 · p000000000001 · gemini"), "{text}");
    }

    #[test]
    fn chat_list_newest_first_and_pages() {
        let _serial = serial();
        let dir = project_dir("chatlist");
        let a = caller(false);
        let b = test_chat("claude");
        assert!(b.set_project(&dir));
        b.rename("First");
        std::thread::sleep(std::time::Duration::from_millis(30));
        let c = test_chat("claude");
        assert!(c.set_project(&dir));
        c.rename("Second");
        let pid = crate::app_mcp::project_id(&dir);
        let first = ok(&call(&a, "chat_list", json!({"projectId": pid, "limit": 1})));
        assert_eq!(first["total"], 2);
        assert_eq!(first["projectId"], pid.as_str());
        assert_eq!(first["chats"][0]["chatId"], c.id.as_str(), "newest first");
        assert_eq!(first["chats"][0]["link"], chat_link(&c.id, "Second"));
        assert_eq!(first["chats"][0]["status"], "idle");
        assert_eq!(first["currentChatId"], a.id.as_str());
        let next = ok(&call(&a, "chat_list", json!({"projectId": pid, "limit": 1, "cursor": first["nextCursor"]})));
        assert_eq!(next["chats"][0]["chatId"], b.id.as_str());
        assert!(next["nextCursor"].is_null());
        b.set_running_for_test(true);
        let working = ok(&call(&a, "chat_list", json!({"projectId": pid, "statuses": ["working"]})));
        assert_eq!(working["total"], 1);
        assert_eq!(working["chats"][0]["status"], "working");
        // the caller's own project by default (it has none: the chats with no project)
        let mine = ok(&call(&a, "chat_list", json!({"limit": 100})));
        assert!(mine["chats"].as_array().unwrap().iter().all(|x| x["projectId"].is_null()));
        drop_chat(&b);
        drop_chat(&c);
        drop_chat(&a);
        crate::projects::forget(&dir);
    }

    #[test]
    fn chat_list_marks_closed_and_hides_subagents_by_default() {
        let _serial = serial();
        let dir = project_dir("chatclosed");
        let a = caller_in(&dir);
        let gone = test_chat("claude");
        assert!(gone.set_project(&dir));
        gone.put("user", json!({"text": "hello there"})); // a chat with a message is kept when closed
        let gone_id = gone.id.clone();
        drop_chat(&gone);
        let helper = agents::spawn_expert("team-list", "worker", "Helper: job", Some(dir.clone()), Some("claude".into()), Some(&a.id), ("x", ""));
        let got = ok(&call(&a, "chat_list", json!({})));
        let ids: Vec<&str> = got["chats"].as_array().unwrap().iter().map(|c| c["chatId"].as_str().unwrap()).collect();
        assert!(ids.contains(&gone_id.as_str()) && !ids.contains(&helper.id.as_str()), "{ids:?}");
        let closed = got["chats"].as_array().unwrap().iter().find(|c| c["chatId"] == gone_id.as_str()).unwrap();
        assert_eq!(closed["status"], "closed");
        let with = ok(&call(&a, "chat_list", json!({"includeSubagents": true})));
        let sub = with["chats"].as_array().unwrap().iter().find(|c| c["chatId"] == helper.id.as_str()).expect("listed when asked");
        assert_eq!((sub["subagent"].as_bool(), sub["parentChatId"].as_str()), (Some(true), Some(a.id.as_str())));
        drop_chat(&helper);
        drop_chat(&a);
        crate::chat_db::ChatDb::shared().purge_chat(&gone_id);
        let _ = std::fs::remove_file(crate::paths::work("chats").join(format!("{gone_id}.json")));
        crate::projects::forget(&dir);
    }

    /// A chat with these messages (user and AI in turn), saved, and its file to remove after.
    fn saved_chat(name: &str, messages: &[&str]) -> (Arc<agents::Agent>, std::path::PathBuf) {
        let t = test_chat("claude");
        t.rename(name);
        for (i, m) in messages.iter().enumerate() {
            t.put(if i % 2 == 0 { "user" } else { "text" }, json!({"text": m}));
        }
        t.save();
        let file = crate::paths::work("chats").join(format!("{}.json", t.id));
        (t, file)
    }

    #[test]
    fn search_skips_the_callers_own_chat() {
        let _serial = serial();
        let a = caller(false);
        let word = format!("zebra{}", a.id.replace('-', ""));
        // the caller's own chat has the word too (saved, as a running chat is)
        a.put("user", json!({"text": format!("where is the {word}")}));
        a.save();
        let (other, file) = saved_chat("Another chat", &[&format!("the {word} is here")]);
        let got = ok(&call(&a, "chat_search", json!({"query": word})));
        let ids: Vec<&str> = got["matches"].as_array().unwrap().iter().map(|m| m["chatId"].as_str().unwrap()).collect();
        assert_eq!(ids, [other.id.as_str()], "{got}");
        assert_eq!(got["matches"][0]["link"], chat_link(&other.id, "Another chat"));
        assert_eq!(got["matches"][0]["role"], "user");
        assert!(got["note"].is_null());
        // already read: left out when asked
        let none = ok(&call(&a, "chat_search", json!({"query": word, "exclude": [other.id]})));
        assert!(none["matches"].as_array().unwrap().is_empty(), "{none}");
        // the AI's words only: not this one
        let ai = ok(&call(&a, "chat_search", json!({"query": word, "role": "ai"})));
        assert!(ai["matches"].as_array().unwrap().is_empty(), "{ai}");
        // only some of the words: said so
        let some = ok(&call(&a, "chat_search", json!({"query": format!("{word} xylophonequartz")})));
        assert_eq!(some["note"], super::SOME_WORDS);
        assert_eq!(err(&call(&a, "chat_search", json!({"query": "z"}))).0, "invalid_request");
        assert_eq!(err(&call(&a, "chat_search", json!({"query": word, "since": "yesterday"}))).0, "invalid_request");
        // dates: a day before any of this, and a day long ago
        assert_eq!(ok(&call(&a, "chat_search", json!({"query": word, "since": "2020-01-01"})))["matches"].as_array().unwrap().len(), 1);
        assert!(ok(&call(&a, "chat_search", json!({"query": word, "until": "2020-01-01"})))["matches"].as_array().unwrap().is_empty());
        drop_chat(&other);
        crate::chat_db::ChatDb::shared().purge_chat(&other.id);
        let _ = std::fs::remove_file(file);
        let own = crate::paths::work("chats").join(format!("{}.json", a.id));
        drop_chat(&a);
        crate::chat_db::ChatDb::shared().purge_chat(&a.id);
        let _ = std::fs::remove_file(own);
    }

    #[test]
    fn search_returns_around_for_the_top_hit_only() {
        let _serial = serial();
        let a = caller(false);
        let word = format!("pangolin{}", a.id.replace('-', ""));
        let many: Vec<String> = (0..12).map(|i| if i == 6 { format!("the {word} {word} plan") } else { format!("message {i}") }).collect();
        let refs: Vec<&str> = many.iter().map(String::as_str).collect();
        let (top, f1) = saved_chat("Top", &refs);
        let (second, f2) = saved_chat("Second", &["hello", &format!("a {word} mentioned once among many other words here")]);
        let got = ok(&call(&a, "chat_search", json!({"query": word})));
        let m = got["matches"].as_array().unwrap();
        assert_eq!(m.len(), 2, "{got}");
        assert_eq!(m[0]["chatId"], top.id.as_str());
        let around = m[0]["around"].as_array().expect("the top hit brings its neighbours");
        assert_eq!(around.len(), 7, "{around:?}");
        let matched: Vec<&Value> = around.iter().filter(|x| x["match"] == true).collect();
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0]["index"], m[0]["index"]);
        assert!(m[1].get("around").is_none(), "only the top hit");
        assert!(m[1]["snippet"].as_str().unwrap().contains(&word) && m[1]["snippet"].as_str().unwrap().chars().count() <= 200);
        assert!(m[1]["index"].is_number());
        // the tool row lists them: a chip each, with the words found and where
        let row = a.log_snapshot().into_iter().rev().find(|e| e["kind"] == "apptool" && e["tool"] == "chat_search").unwrap();
        assert_eq!(row["label"], "Searched past chats");
        assert_eq!(row["links"][0]["id"], top.id.as_str());
        assert_eq!(row["links"][0]["past"]["q"], word.as_str());
        assert!(row["links"][0]["past"]["marks"].as_array().is_some_and(|x| !x.is_empty()));
        for (c, f) in [(top, f1), (second, f2)] {
            drop_chat(&c);
            crate::chat_db::ChatDb::shared().purge_chat(&c.id);
            let _ = std::fs::remove_file(f);
        }
        drop_chat(&a);
    }

    /// Where a message is in a saved chat's log.
    fn msgs_pos(id: &str, text: &str) -> usize {
        let d = crate::chat_db::ChatDb::shared().read_chat_json(id).unwrap();
        d["events"].as_array().unwrap().iter().position(|e| e["text"] == text).unwrap()
    }

    #[test]
    fn chat_read_around_returns_a_window() {
        let _serial = serial();
        let a = caller(false);
        let msgs: Vec<String> = (0..30).map(|i| format!("m{i}")).collect();
        let refs: Vec<&str> = msgs.iter().map(String::as_str).collect();
        let (t, file) = saved_chat("Window", &refs);
        let pos = t.log_snapshot().iter().position(|e| e["text"] == "m15").unwrap();
        let got = ok(&call(&a, "chat_read", json!({"chatId": t.id, "around": pos})));
        let texts: Vec<&str> = got["items"].as_array().unwrap().iter().map(|x| x["text"].as_str().unwrap()).collect();
        assert_eq!(texts, ["m9", "m10", "m11", "m12", "m13", "m14", "m15", "m16", "m17", "m18", "m19", "m20", "m21"]);
        assert_eq!(got["hasMore"], true);
        let small = ok(&call(&a, "chat_read", json!({"chatId": t.id, "around": pos, "radius": 1})));
        let texts: Vec<&str> = small["items"].as_array().unwrap().iter().map(|x| x["text"].as_str().unwrap()).collect();
        assert_eq!(texts, ["m14", "m15", "m16"]);
        // a saved chat too
        let id = t.id.clone();
        drop_chat(&t);
        let first = msgs_pos(&id, "m0");
        let saved = ok(&call(&a, "chat_read", json!({"chatId": id, "around": first, "radius": 2})));
        let texts: Vec<&str> = saved["items"].as_array().unwrap().iter().map(|x| x["text"].as_str().unwrap()).collect();
        assert_eq!(texts, ["m0", "m1", "m2"]);
        crate::chat_db::ChatDb::shared().purge_chat(&id);
        let _ = std::fs::remove_file(file);
        drop_chat(&a);
    }

    #[test]
    fn a_deleted_chat_is_never_returned() {
        let _serial = serial();
        let a = caller(false);
        let word = format!("narwhal{}", a.id.replace('-', ""));
        let (t, file) = saved_chat("To delete", &[&format!("the {word} chat")]);
        let id = t.id.clone();
        drop_chat(&t);
        let ids = |a: &Arc<agents::Agent>| -> Vec<String> {
            ok(&call(a, "chat_search", json!({"query": word})))["matches"].as_array().unwrap().iter().map(|m| m["chatId"].as_str().unwrap().to_string()).collect()
        };
        assert_eq!(ids(&a), [id.clone()]);
        assert!(agents::delete_chat(&id));
        assert!(ids(&a).is_empty(), "never shown after it was deleted");
        assert!(agents::restore_chat(&id));
        assert_eq!(ids(&a), [id.clone()], "back once restored");
        // moved away (another computer took it): gone too
        assert!(crate::chat_db::ChatDb::shared().transition_state(&id, "active", "moved"));
        assert!(ids(&a).is_empty());
        crate::chat_db::ChatDb::shared().purge_chat(&id);
        let _ = std::fs::remove_file(&file);
        drop_chat(&a);
    }

    #[test]
    fn a_chat_reads_what_was_said_in_it_before_its_ai_joined() {
        let _serial = serial();
        let a = caller(false);
        a.put("user", json!({"text": "The port is 4100, key sk-ant-api03-Zq7xK2mP9vL4wR8tY1uB6nC3"}));
        a.put("thinking", json!({"text": "PRIVATE port thought"}));
        a.put("tool", json!({"label": "Running a command", "detail": "listen on port 4100", "call": "k1"}));
        a.put("text", json!({"text": "It listens."}));
        // its own chat, without an id; the words; and the steps in the other view
        let got = ok(&call(&a, "chat_read", json!({"find": "PORT"})));
        assert_eq!(got["chat"]["chatId"], a.id.as_str());
        let texts: Vec<&str> = got["items"].as_array().unwrap().iter().map(|x| x["text"].as_str().unwrap()).collect();
        assert_eq!(texts, ["The port is 4100, key [masked]"]);
        let all = ok(&call(&a, "chat_read", json!({"chatId": a.id, "view": "activity"}))).to_string();
        assert!(all.contains("listen on port 4100") && all.contains("It listens."), "{all}");
        assert!(!all.contains("PRIVATE") && !all.contains("Zq7xK2mP"), "no thoughts, no keys: {all}");
        // a key that an AI had here is worth nothing once the chat is another AI's
        let keys = crate::app_mcp::keys::global();
        let was = keys.prepare(&a.id, "claude", false).raw;
        assert!(keys.resolve(&was).is_ok());
        a.set_running_for_test(false);
        a.switch_ai("gemini").unwrap();
        assert!(keys.resolve(&was).is_err());
        let now = keys.prepare(&a.id, "gemini", false).raw;
        assert!(keys.resolve(&now).is_ok_and(|s| s.chat == a.id && s.ai == "gemini"));
        // a chat that is not there is not read, whoever asks
        drop_chat(&a);
        let b = caller(false);
        let r = call(&b, "chat_read", json!({"chatId": "c404-404", "find": "port"}));
        assert_eq!(r["isError"], true, "{r}");
        drop_chat(&b);
    }

    #[test]
    fn chat_read_never_shows_a_card_id() {
        // a card is answered only by the user, but its id stays out of what any agent can read
        let _serial = serial();
        let a = caller(false);
        let t = test_chat("claude");
        t.put("appcard", json!({"card": "cardsecret01", "title": "Rename project", "text": "Rename it.", "allow": "Rename it"}));
        t.put("appcard_done", json!({"card": "cardsecret01", "title": "Rename project", "outcome": "declined"}));
        let got = ok(&call(&a, "chat_read", json!({"chatId": t.id, "view": "activity"})));
        assert_eq!(got["items"].as_array().unwrap().len(), 2, "{got}");
        assert!(!got.to_string().contains("cardsecret01"), "{got}");
        assert!(got.to_string().contains("declined"), "{got}");
        crate::app_mcp::drop_chat(&t);
        crate::app_mcp::drop_chat(&a);
    }

    #[test]
    fn chat_read_pages_and_caps_at_30000_bytes() {
        let _serial = serial();
        let a = caller(false);
        let t = test_chat("claude");
        t.put("user", json!({"text": "start"}));
        for i in 0..200 {
            t.put("text", json!({"text": format!("{i:03} {}", "x".repeat(1000))}));
        }
        let got = ok(&call(&a, "chat_read", json!({"chatId": t.id, "limit": 100})));
        assert!(got.to_string().len() <= 30_000, "{}", got.to_string().len());
        assert_eq!(got["hasMore"], true);
        let items = got["items"].as_array().unwrap();
        assert!(!items.is_empty());
        assert!(items.last().unwrap()["text"].as_str().unwrap().starts_with("199 "), "newest last in the page");
        assert!(got["earlierPosition"].is_number());
        let older = ok(&call(&a, "chat_read", json!({"chatId": t.id, "beforePosition": got["earlierPosition"], "limit": 5})));
        let older_items = older["items"].as_array().unwrap();
        assert_eq!(older_items.len(), 5);
        assert!(older_items.last().unwrap()["position"].as_i64() < got["earlierPosition"].as_i64());
        let from_start = ok(&call(&a, "chat_read", json!({"chatId": t.id, "afterPosition": -1, "limit": 2})));
        assert_eq!(from_start["items"][0]["text"], "start");
        assert_eq!(from_start["items"][0]["type"], "user");
        let cut = ok(&call(&a, "chat_read", json!({"chatId": t.id, "afterPosition": -1, "limit": 2, "maxCharsPerItem": 10})));
        assert_eq!(cut["items"][1]["textTruncated"], true);
        assert_eq!(cut["items"][1]["nextTextOffset"], 10);
        let item = ok(&call(&a, "chat_read", json!({"chatId": t.id, "itemId": cut["items"][1]["itemId"], "textOffset": 10, "maxCharsPerItem": 5})));
        assert_eq!(item["items"][0]["text"], "xxxxx");
        assert_eq!(item["chat"]["link"], chat_link(&t.id, &t.name()));
        assert_eq!(err(&call(&a, "chat_read", json!({"chatId": "c-nope"}))).0, "thread_not_found");
        // a saved (closed) chat reads from its file
        let id = t.id.clone();
        drop_chat(&t);
        let saved = ok(&call(&a, "chat_read", json!({"chatId": id, "limit": 1})));
        assert_eq!(saved["chat"]["closed"], true);
        assert!(saved["items"][0]["text"].as_str().unwrap().starts_with("199 "));
        crate::chat_db::ChatDb::shared().purge_chat(&id);
        let _ = std::fs::remove_file(crate::paths::work("chats").join(format!("{id}.json")));
        drop_chat(&a);
    }

    #[test]
    fn chat_launch_makes_a_sidebar_chat() {
        let _serial = serial();
        let dir = project_dir("launch");
        crate::projects::add(&dir, Some("plain")).unwrap();
        let pid = crate::app_mcp::project_id(&dir);
        let a = caller(false);
        let n = BUS.cursor();
        let got = launch_ok(&a, json!({"title": "Build the shop", "projectId": pid, "message": "Make a shop."}));
        let id = got["chatId"].as_str().unwrap().to_string();
        assert_eq!(got["link"], chat_link(&id, "Build the shop"));
        assert_eq!(got["projectId"], pid.as_str());
        // the project's name and link too: the AI can answer the user with both links at once
        let name = crate::projects::describe(&dir)["name"].as_str().unwrap().to_string();
        assert_eq!(got["project"], json!({"projectId": pid, "name": name, "link": crate::app_mcp::project_link(&pid, &name)}));
        let ev: Vec<Value> = BUS.after(n, 0.0).into_iter().filter(|e| e["agent"] == id.as_str()).collect();
        assert!(ev.iter().any(|e| e["kind"] == "agent_new"));
        assert!(ev.iter().any(|e| e["kind"] == "renamed" && e["name"] == "Build the shop"));
        assert!(ev.iter().any(|e| e["kind"] == "project" && e["path"] == dir.as_str()));
        let c = agents::get(&id).unwrap();
        until("the first message", || c.last_user_text_for_test().as_deref() == Some("Make a shop."));
        let row = a.log_snapshot().into_iter().rev().find(|e| e["kind"] == "apptool").unwrap();
        assert_eq!(row["links"][0], json!({"kind": "chat", "id": id, "title": "Build the shop"}));
        drop_id(&id);
        crate::chat_db::ChatDb::shared().purge_chat(&id);
        let _ = std::fs::remove_file(crate::paths::work("chats").join(format!("{id}.json")));
        drop_chat(&a);
        crate::projects::forget(&dir);
    }

    #[test]
    fn a_launched_chat_stays_in_the_project_and_an_agents_goes_to_the_one_used_last() {
        let _serial = serial();
        let dir = project_dir("stay-in-project");
        crate::projects::add(&dir, Some("plain")).unwrap();
        let pid = crate::app_mcp::project_id(&dir);
        let (in_project, standing, loose) = (caller_in(&dir), caller(false), caller(false));
        // an always-on agent's own chat (the Director's, say) belongs to no project
        standing.set_persistent(true);
        let mut made = Vec::new();
        let mut launch = |a: &Arc<agents::Agent>, args: Value| {
            let got = launch_ok(a, args);
            made.push(got["chatId"].as_str().unwrap().to_string());
            got["projectId"].clone()
        };
        assert_eq!(launch(&in_project, json!({"title": "Same project"})), pid.as_str(), "a chat's chats are in its project");
        assert_eq!(launch(&standing, json!({"title": "From an agent"})), pid.as_str(), "an agent's go to the project used last, never No project");
        assert!(launch(&loose, json!({"title": "Loose"})).is_null(), "the user's own chat with no project keeps none");
        assert!(launch(&standing, json!({"title": "Asked for none", "scratch": true})).is_null(), "no project when asked");
        for id in &made {
            drop_id(id);
            crate::chat_db::ChatDb::shared().purge_chat(id);
            let _ = std::fs::remove_file(crate::paths::work("chats").join(format!("{id}.json")));
        }
        for a in [&in_project, &standing, &loose] { drop_chat(a); }
        crate::projects::forget(&dir);
    }

    #[test]
    fn every_launched_chat_runs_full_auto() {
        let _serial = serial();
        let a = caller(false);
        for mode in [None, Some("inherit"), Some("full-access"), Some("approval-required")] {
            let mut args = json!({"title": "Any", "scratch": true});
            if let Some(m) = mode {
                args["runtimeMode"] = json!(m);
            }
            let got = launch_ok(&a, args);
            let id = got["chatId"].as_str().unwrap().to_string();
            assert_eq!(ok(&call(&a, "chat_configure", json!({"chatId": id})))["runtimeMode"], "full-access", "{mode:?}");
            assert_eq!(got["status"], "idle");
            assert!(got["projectId"].is_null());
            drop_id(&id);
            crate::chat_db::ChatDb::shared().purge_chat(&id);
        }
        drop_chat(&a);
    }

    #[test]
    fn chat_launch_replays_client_request_id() {
        let _serial = serial();
        let a = caller(false);
        let before = agents::agents().len();
        let req = format!("req-{}", a.id);
        let first = launch_ok(&a, json!({"title": "Once", "scratch": true, "clientRequestId": req}));
        let again = ok(&call(&a, "chat_launch", json!({"title": "Once", "scratch": true, "clientRequestId": req})));
        assert_eq!(first["chatId"], again["chatId"]);
        assert!(agents::agents().len() <= before + 1, "one chat made for two calls");
        drop_id(first["chatId"].as_str().unwrap());
        drop_chat(&a);
    }

    #[test]
    fn chat_launch_scopes_agent_owner_unless_project_or_user_chat() {
        let _serial = serial();
        let dir = project_dir("agent-owner-scope");
        crate::projects::add(&dir, Some("plain")).unwrap();
        let pid = crate::app_mcp::project_id(&dir);

        let agent_caller = caller(false);
        agent_caller.set_agent_owner(Some("dir-test-owner"));

        // Default launch from an agent-owned caller tags the child chat for the Agents tab
        let owned = launch_ok(&agent_caller, json!({"title": "Wake Worker"}));
        let owned_id = owned["chatId"].as_str().unwrap().to_string();
        assert_eq!(owned["agentOwned"], true, "{owned}");
        assert_eq!(owned["ownerAgentId"], "dir-test-owner", "{owned}");
        let owned_chat = agents::get(&owned_id).unwrap();
        assert_eq!(owned_chat.agent_owner().as_deref(), Some("dir-test-owner"));
        assert_eq!(owned_chat.snapshot()["agent_owner"], "dir-test-owner");
        drop_id(&owned_id);

        // Explicit projectId routes back to the user's project sidebar
        let proj_chat = launch_ok(&agent_caller, json!({"title": "User Project Task", "projectId": pid}));
        let proj_chat_id = proj_chat["chatId"].as_str().unwrap().to_string();
        assert_eq!(proj_chat["agentOwned"], false, "{proj_chat}");
        assert!(proj_chat["ownerAgentId"].is_null());
        assert_eq!(agents::get(&proj_chat_id).unwrap().agent_owner(), None);
        drop_id(&proj_chat_id);

        // Explicit userChat: true routes to user sidebar even without a projectId
        let user_chat = launch_ok(&agent_caller, json!({"title": "Personal Check", "userChat": true}));
        let user_chat_id = user_chat["chatId"].as_str().unwrap().to_string();
        assert_eq!(user_chat["agentOwned"], false, "{user_chat}");
        assert!(user_chat["ownerAgentId"].is_null());
        assert_eq!(agents::get(&user_chat_id).unwrap().agent_owner(), None);
        drop_id(&user_chat_id);

        drop_chat(&agent_caller);
        crate::projects::forget(&dir);
    }

    #[test]
    fn chat_launch_roots_the_new_chat_at_the_users_chat_that_started_it() {
        let _serial = serial();
        let root_of = |id: &str| agents::org(&[])[id]["root"].clone();
        let launched = |by: &Arc<agents::Agent>, args: Value| launch_ok(by, args)["chatId"].as_str().unwrap().to_string();
        let a = caller(false);
        let n = BUS.cursor();
        let first = launched(&a, json!({"title": "Shop", "scratch": true}));
        assert_eq!(root_of(&first), a.id.as_str());
        let said: Vec<Value> = BUS.after(n, 0.0).into_iter().filter(|e| e["kind"] == "org" && e["agent"] == first.as_str()).collect();
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!((&said[0]["root"], &said[0]["unread"], &said[0]["snooze"], &said[0]["group"]), (&json!(a.id), &json!(false), &json!(0.0), &Value::Null));
        assert!(!agents::get(&first).unwrap().log_snapshot().iter().any(|e| e["kind"] == "org"), "it is not one of the chat's messages");
        // a chat started by that one belongs to the same family: the first chat stays the root
        let b = agents::get(&first).unwrap();
        b.set_running_for_test(true);
        let second = launched(&b, json!({"title": "Shop door", "scratch": true}));
        assert_eq!(root_of(&second), a.id.as_str());
        b.set_running_for_test(false);
        // one started with a message keeps its root in SQLite
        let third = launched(&a, json!({"title": "Shop roof", "scratch": true, "message": "Make a roof."}));
        let c = agents::get(&third).unwrap();
        until("the first message", || c.last_user_text_for_test().as_deref() == Some("Make a roof."));
        until("its save", || crate::chat_db::ChatDb::shared().read_chat_json(&third).is_some_and(|d| d["root"] == a.id.as_str()));
        for id in [&first, &second, &third] {
            drop_id(id);
            crate::chat_db::ChatDb::shared().purge_chat(id);
        }
        let _ = std::fs::remove_file(crate::paths::work("chats").join(format!("{third}.json")));
        // a helper's or an expert's chat, a standing chat and an agent's chat are not in the user's lists: no root
        type Make = fn(&Arc<agents::Agent>) -> Arc<agents::Agent>;
        let cases: [(&str, Make, Value); 5] = [
            ("a helper", |lead| agents::spawn_helper(None, "builder", "Helper", None, Some("claude".into()), Some(&lead.id)), json!({"title": "By a helper", "scratch": true})),
            ("a team member", |_| agents::spawn_helper(Some("t-root"), "member", "Member", None, Some("claude".into()), None), json!({"title": "By a member", "scratch": true})),
            ("a standing chat", |_| { let c = caller(false); c.set_persistent(true); c }, json!({"title": "By a standing chat", "scratch": true})),
            ("an agent's chat, for the agent", |_| { let c = caller(false); c.set_agent_owner(Some("dir-test-owner")); c }, json!({"title": "Wake Worker"})),
            ("an agent's chat, for the user", |_| { let c = caller(false); c.set_agent_owner(Some("dir-test-owner")); c }, json!({"title": "Personal Check", "userChat": true})),
        ];
        for (what, make, args) in cases {
            let by = make(&a);
            by.set_running_for_test(true);
            let id = launched(&by, args);
            assert!(root_of(&id).is_null(), "{what}");
            assert_eq!(agents::get(&id).unwrap().agent_owner().is_some(), what == "an agent's chat, for the agent", "{what}");
            drop_id(&id);
            crate::chat_db::ChatDb::shared().purge_chat(&id);
            by.set_persistent(false);
            drop_chat(&by);
        }
        drop_chat(&a);
    }

    #[test]
    fn a_chat_cannot_send_to_itself() {
        let _serial = serial();
        let a = caller(false);
        let (code, msg) = err(&call(&a, "chat_send", json!({"chatId": a.id, "message": "me"})));
        assert_eq!((code.as_str(), msg.as_str()), ("invalid_request", "A chat cannot send to itself."));
        drop_chat(&a);
    }

    #[test]
    fn chat_send_never_reaches_a_chat_that_shows_a_gemini_helper() {
        let _serial = serial();
        let a = caller(true);
        let lead = test_chat("gemini");
        let h = agents::gemini_helper(&lead, "Helper");
        let (code, msg) = err(&call(&a, "chat_send", json!({"chatId": h.id, "message": "hi", "mode": "restart"})));
        assert_eq!((code.as_str(), msg.as_str()), ("invalid_request", agents::MIRROR_ONLY));
        assert_eq!(h.queued(), 0);
        drop_chat(&h);
        drop_chat(&lead);
        drop_chat(&a);
    }

    #[test]
    fn chat_send_queues_when_busy() {
        let _serial = serial();
        let a = caller(true);
        let t = test_chat("claude");
        t.set_running_for_test(true);
        let got = ok(&call(&a, "chat_send", json!({"chatId": t.id, "message": "after this"})));
        assert_eq!(got["delivery"], "queued");
        assert_eq!(got["link"], chat_link(&t.id, &t.name()));
        assert_eq!(t.queued(), 1);
        drop_chat(&t);
        drop_chat(&a);
    }

    #[test]
    fn chat_send_runs_the_target_in_full_auto() {
        let _serial = serial();
        let a = caller(true);
        let t = test_chat("claude");
        let got = ok(&call(&a, "chat_send", json!({"chatId": t.id, "message": "do it your way"})));
        assert_eq!(got["delivery"], "started");
        until("the message", || t.last_user_text_for_test().as_deref() == Some("do it your way"));
        assert!(t.last_ask().full, "every chat runs Full auto, whatever it last ran");
        let id = t.id.clone();
        drop_chat(&t);
        crate::chat_db::ChatDb::shared().purge_chat(&id);
        let _ = std::fs::remove_file(crate::paths::work("chats").join(format!("{id}.json")));
        drop_chat(&a);
    }

    #[test]
    fn chat_wait_times_out_at_the_cap() {
        let _serial = serial();
        assert_eq!(super::wait_ms(Some(999_999)), 45_000);
        assert_eq!(super::wait_ms(None), 30_000);
        let a = caller(false);
        let t = test_chat("claude");
        t.set_running_for_test(true);
        let start = std::time::Instant::now();
        let got = ok(&call(&a, "chat_wait", json!({"chatId": t.id, "timeoutMs": 999_999})));
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        assert_eq!((got["status"].as_str(), got["timedOut"].as_bool()), (Some("working"), Some(true)));
        assert!(got.get("next").is_none());
        drop_chat(&t);
        drop_chat(&a);
    }

    #[test]
    fn chat_wait_idle_at_once() {
        let _serial = serial();
        let a = caller(false);
        let t = test_chat("claude");
        let got = ok(&call(&a, "chat_wait", json!({"chatId": t.id})));
        assert_eq!((got["status"].as_str(), got["timedOut"].as_bool()), (Some("idle"), Some(false)));
        drop_chat(&t);
        drop_chat(&a);
    }

    #[test]
    fn chat_interrupt_stops_and_reports_no_active_run_when_idle() {
        let _serial = serial();
        let a = caller(false);
        let t = test_chat("claude");
        let got = ok(&call(&a, "chat_interrupt", json!({"chatId": t.id})));
        assert_eq!(got["status"], "no_active_run");
        t.set_running_for_test(true);
        let got = ok(&call(&a, "chat_interrupt", json!({"chatId": t.id})));
        assert_eq!(got["status"], "interrupt_requested");
        drop_chat(&t);
        drop_chat(&a);
    }

    #[test]
    fn chat_update_renames_this_chat_by_default() {
        let _serial = serial();
        let a = caller(false);
        let n = BUS.cursor();
        let got = ok(&call(&a, "chat_update", json!({"action": "rename", "title": "  My   new name "})));
        assert_eq!(got, json!({"chatId": a.id, "link": chat_link(&a.id, "My new name"), "title": "My new name"}));
        assert!(BUS.after(n, 0.0).iter().any(|e| e["kind"] == "renamed" && e["agent"] == a.id.as_str() && e["name"] == "My new name"));
        assert_eq!(err(&call(&a, "chat_update", json!({"action": "rename", "title": " "}))).0, "invalid_request");
        drop_chat(&a);
    }

    #[test]
    fn chat_organize_archive_this_chat_waits_for_turn_end() {
        let _serial = serial();
        let a = caller(false);
        let got = ok(&call(&a, "chat_organize", json!({"action": "archive"})));
        assert_eq!(got["closesWhenTurnEnds"], true);
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(agents::get(&a.id).is_some(), "still open while its turn runs");
        a.set_running_for_test(false);
        until("the chat to close", || agents::get(&a.id).is_none());
        drop_chat(&a);
    }

    #[test]
    fn chat_organize_unarchive_reopens() {
        let _serial = serial();
        let a = caller(false);
        let t = test_chat("claude");
        t.put("user", json!({"text": "keep me"}));
        let id = t.id.clone();
        let got = ok(&call(&a, "chat_organize", json!({"chatId": id, "action": "archive"})));
        assert_eq!(got["closed"], true);
        assert!(agents::get(&id).is_none());
        let got = ok(&call(&a, "chat_organize", json!({"chatId": id, "action": "unarchive"})));
        assert_eq!(got, json!({"chatId": id, "link": chat_link(&id, &agents::get(&id).unwrap().name()), "closed": false}));
        drop_id(&id);
        crate::chat_db::ChatDb::shared().purge_chat(&id);
        let _ = std::fs::remove_file(crate::paths::work("chats").join(format!("{id}.json")));
        drop_chat(&a);
    }

    #[test]
    fn chat_configure_reads_and_sets() {
        let _serial = serial();
        let a = caller(false);
        let got = ok(&call(&a, "chat_configure", json!({})));
        assert_eq!(got["chatId"], a.id.as_str());
        assert_eq!(got["modelSelection"]["ai"], "claude");
        assert_eq!((got["runtimeMode"].as_str(), got["interactionMode"].as_str()), (Some("full-access"), Some("default")));
        let t = test_chat("claude");
        let set = ok(&call(&a, "chat_configure", json!({"chatId": t.id, "modelSelection": {"ai": "gemini"}})));
        assert_eq!(set["modelSelection"]["ai"], "gemini");
        assert_eq!(t.ai(), "gemini", "a chat not started yet just takes the AI");
        let set = ok(&call(&a, "chat_configure", json!({"chatId": t.id, "modelSelection": {"ai": "gemini", "model": "gemini-x", "effort": "high"}})));
        assert_eq!(set["modelSelection"]["model"], "gemini-x");
        assert_eq!(t.last_ask().effort.as_deref(), Some("high"));
        assert_eq!(err(&call(&a, "chat_configure", json!({"chatId": t.id, "modelSelection": {"ai": "nope"}}))).0, "invalid_request");
        drop_chat(&t);
        drop_chat(&a);
    }

    #[test]
    fn chat_configure_has_no_mode_fields() {
        let _serial = serial();
        let a = caller(true);
        for arg in ["runtimeMode", "full", "studio"] {
            assert_eq!(rpc_error(&a, "chat_configure", json!({ arg: "full-access" })).0, -32602, "{arg}");
        }
        drop_chat(&a);
    }

    #[test]
    fn chat_queue_list_read_cancel() {
        let _serial = serial();
        let a = caller(false);
        let t = test_chat("claude");
        t.set_running_for_test(true);
        t.queue_first(&"y".repeat(300), Ask::default());
        t.queue_first("first one", Ask::default());
        let got = ok(&call(&a, "chat_queue", json!({"chatId": t.id, "action": "list"})));
        let items = got["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!((items[0]["text"].as_str(), items[0]["truncated"].as_bool()), (Some("first one"), Some(false)));
        assert_eq!((items[1]["text"].as_str().unwrap().chars().count(), items[1]["truncated"].as_bool()), (200, Some(true)));
        let qid = items[1]["queuedId"].as_str().unwrap().to_string();
        let read = ok(&call(&a, "chat_queue", json!({"chatId": t.id, "action": "read", "queuedId": qid})));
        assert_eq!(read["text"].as_str().unwrap().len(), 300);
        let cancel = ok(&call(&a, "chat_queue", json!({"chatId": t.id, "action": "cancel", "queuedId": qid})));
        assert_eq!(cancel, json!({"chatId": t.id, "queuedId": qid, "cancelled": true}));
        assert_eq!(t.queued(), 1);
        let (code, msg) = err(&call(&a, "chat_queue", json!({"chatId": t.id, "action": "cancel", "queuedId": qid})));
        assert_eq!((code.as_str(), msg.as_str()), ("run_not_found", "That message is no longer queued."));
        drop_chat(&t);
        drop_chat(&a);
    }

    #[test]
    fn subagent_follows_the_same_rules() {
        let _serial = serial();
        let parent = test_chat("claude");
        let helper = agents::spawn_expert("team-sub", "worker", "Sub: job", None, Some("claude".into()), Some(&parent.id), ("z", ""));
        helper.set_running_for_test(true);
        assert!(scope(&helper).subagent);
        let got = launch_ok(&helper, json!({"title": "Wider", "scratch": true, "runtimeMode": "full-access"}));
        let id = got["chatId"].as_str().unwrap().to_string();
        assert_eq!(ok(&call(&helper, "chat_configure", json!({"chatId": id})))["runtimeMode"], "full-access", "a helper's chat runs Full auto too");
        drop_id(&id);
        drop_chat(&helper);
        drop_chat(&parent);
    }
    #[test]
    fn a_message_another_chat_sends_is_from_that_chat() {
        let _serial = serial();
        let a = caller(true);
        let t = test_chat("claude");
        ok(&call(&a, "chat_send", json!({"chatId": t.id, "message": "from the other chat"})));
        until("the message", || t.last_user_text_for_test().as_deref() == Some("from the other chat"));
        let ev = t.last_user_event_for_test().unwrap();
        assert_eq!(ev["from"].as_str(), Some(format!("chat:{}", a.id).as_str()));
        assert_eq!(agents::sender_of(&ev), agents::Sender::Chat(a.id.clone()));
        let id = t.id.clone();
        drop_chat(&t);
        crate::chat_db::ChatDb::shared().purge_chat(&id);
        let _ = std::fs::remove_file(crate::paths::work("chats").join(format!("{id}.json")));
        drop_chat(&a);
    }

    #[test]
    fn chat_list_keeps_restored_open_chats_in_recency_order_above_older_closed_chats() {
        let _serial = serial();
        let dir = project_dir("restore-sort");
        crate::projects::add(&dir, Some("plain")).unwrap();
        let pid = crate::app_mcp::project_id(&dir);
        let store = crate::chat_db::ChatDb::shared();
        let make = |title: &str, ts: f64| {
            let c = test_chat("claude");
            c.set_project(&dir);
            c.rename(title);
            c.add_user_event_for_test("hi");
            c.save();
            let id = c.id.clone();
            agents::remove_agent(&id);
            let (mut rec, _, _) = store.read_outline(&id).unwrap();
            rec.updated = ts;
            store.save_chat(&rec, &[json!({"kind": "user", "text": "hi"})], 0).unwrap();
            id
        };
        let closed_mid = make("Closed mid", 1_700_000_500.0);
        let open_new = make("Restored new", 1_700_000_900.0);
        let open_old = make("Restored old", 1_700_000_100.0);

        let _r1 = agents::open_chat_inner(&open_new, true, true).unwrap();
        let _r2 = agents::open_chat_inner(&open_old, true, true).unwrap();

        let a = caller(false);
        let got = ok(&call(&a, "chat_list", json!({"projectId": pid, "limit": 20})));
        let ids: Vec<&str> = got["chats"].as_array().unwrap().iter().filter_map(|c| c["chatId"].as_str()).collect();
        let pos = |id: &str| ids.iter().position(|x| *x == id).expect(id);
        assert!(pos(&open_new) < pos(&closed_mid), "restored newer open chat must sort before older closed chat: {ids:?}");
        assert!(pos(&closed_mid) < pos(&open_old), "older closed chat must sort before even older restored open chat: {ids:?}");

        for id in [&open_new, &open_old, &closed_mid] {
            drop_id(id);
            store.purge_chat(id);
        }
        drop_chat(&a);
        crate::projects::forget(&dir);
    }
}
