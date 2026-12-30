//! Notes are resolved from the live caller. No arbitrary paths, projects or job ids.
use crate::prelude::*;
use crate::app_mcp::{Call, Hints, Outcome, ToolDef, access, invalid, obj_schema, prop_enum, prop_int, prop_str, prop_str_max, tool_def};
use super::{reads, words, writes_environment};

pub(super) fn definition() -> ToolDef {
    tool_def("memory_file", "Read or save notes",
        "Read or save the current checkout's PROJECT.md, your own job progress, or private USER.md (personal chats only). Save preferences only on explicit request. Read first, then save the complete text with that revision. Follow next using offset for longer files. An offline draft is pending only. Review it against a fresh online read before saving. Never store secrets.",
        schema, Hints::WRITE,
        |a| if a.str("action") == Some("read") { reads(a) } else { writes_environment(a) },
        |a| if a.str("action") == Some("read") { words("Read", "Reading", "Read", "notes", "Read", "file", "files") }
        else { words("Save", "Saving", "Saved", "notes", "Saved", "file", "files") }, run)
}

fn schema() -> Value {
    obj_schema(&[
        ("scope", prop_enum(&["project", "job", "user"], "Only files for this chat.")),
        ("action", prop_enum(&["read", "save"], "Read before saving.")),
        ("revision", prop_str("For save, the revision from read.")),
        ("draftRevision", prop_str_max(64, "For a reviewed USER.md draft only, include this and revision from the online read.")),
        ("offset", prop_int(0, Some(4194304), "For read, next from the prior page.")),
        ("text", prop_str_max(8192, "Complete Markdown for save, within maxBytes and maxLines.")),
    ], &["scope", "action"])
}

fn run(call: &Call, args: &Object) -> Outcome {
    if call.scope.ai == crate::bots::AI { return Err(invalid("Only available in a local chat.")); }
    let caller = access::writing_caller(call.scope)?;
    crate::memory_files::for_chat(&caller.agent, call.scope.subagent, &Value::Object(args.clone())).map_err(invalid)
}

#[cfg(test)]
mod tests {
    use crate::app_mcp::{self, exposure::Mode, keys};
    use crate::prelude::*;

    #[test]
    fn memory_files_require_live_ownership_and_reject_path_arguments() {
        let _turn = app_mcp::tools::testing::serial();
        let a = app_mcp::test_chat("claude");
        let dir = paths::test_dir(&paths::random_hex(12));
        fs::create_dir_all(&dir).unwrap();
        assert!(a.set_project(&dir.shown()));
        let scope = keys::Scope { chat: a.id.clone(), ai: a.ai(), subagent: false, namespace: "notes".into() };
        let run = |args| app_mcp::call_tool(&scope, "memory_file", args, &AtomicBool::new(false), Mode::Full);
        let read = json!({"scope":"project","action":"read"});
        assert_eq!(run(read.clone()).unwrap()["isError"], true);
        a.set_running_for_test(true);
        assert!(run(json!({"scope":"project","action":"read","path":"somewhere"})).is_err());
        let page = run(read.clone()).unwrap();
        assert_eq!(page["isError"], false, "{page}");
        let save = json!({"scope":"project","action":"save","revision":page["structuredContent"]["revision"],"text":"# App\n"});
        let mut wrong = save.clone();
        wrong["draftRevision"] = json!("elsewhere");
        assert_eq!(run(wrong).unwrap()["isError"], true);
        assert_eq!(run(save.clone()).unwrap()["isError"], false);
        assert_eq!(run(save).unwrap()["isError"], true);
        assert_eq!(run(read).unwrap()["structuredContent"]["text"], "# App\n");
        assert_eq!(fs::read_to_string(dir.join("PROJECT.md")).unwrap(), "# App\n");
        app_mcp::drop_chat(&a);
    }
}
