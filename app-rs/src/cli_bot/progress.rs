//! Evidence for a quiet server CLI turn. No command lines, tool output or answers are retained.
use crate::prelude::*;

pub(crate) fn waiting(chat: &str) -> bool {
    !crate::app_mcp::card::waiting(chat).is_empty()
        || crate::agents::get(chat).is_some_and(|a| a.open_question().is_some())
}

#[derive(Default)]
pub(crate) struct Children {
    // A recycled PID is a new baseline, never evidence of work by the previous process.
    samples: HashMap<(u32, u64), (u64, u64)>,
}

impl Children {
    pub(crate) fn active(&mut self, pid: u32) -> bool {
        let current = sample(pid);
        let active = current.iter().any(|(id, &(cpu, written))| {
            self.samples.get(id).is_some_and(|&(prev, bytes)| {
                cpu.saturating_sub(prev) >= 5 || written.saturating_sub(bytes) >= 4096
            })
        });
        self.samples = current;
        active
    }
}

#[cfg(not(target_os = "linux"))]
fn sample(_: u32) -> HashMap<(u32, u64), (u64, u64)> {
    HashMap::new()
}

#[cfg(target_os = "linux")]
fn sample(root: u32) -> HashMap<(u32, u64), (u64, u64)> {
    let mut children = HashMap::<u32, Vec<u32>>::new();
    for p in crate::procs::all().filter(|p| p.running) {
        children.entry(p.parent).or_default().push(p.pid);
    }
    // Ignore the CLI itself: emitting heartbeats or parsing repeated events isn't tool progress.
    let mut result = HashMap::new();
    let mut todo = vec![root];
    while let Some(parent) = todo.pop() {
        for pid in children.remove(&parent).unwrap_or_default() {
            todo.push(pid);
            let Ok(line) = fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            let Some((_, rest)) = line.rsplit_once(')') else {
                continue;
            };
            // Linux stat fields 14..17 are user/system ticks, including reaped children. Field 22 is start time.
            let mut fields = rest.split_whitespace().skip(11);
            let cpu = fields
                .by_ref()
                .take(4)
                .filter_map(|v| v.parse::<u64>().ok())
                .sum();
            let Some(start) = fields.nth(4).and_then(|v| v.parse().ok()) else {
                continue;
            };
            let written = fs::read_to_string(format!("/proc/{pid}/io"))
                .ok()
                .and_then(|s| {
                    s.lines()
                        .find_map(|l| l.strip_prefix("wchar: ")?.parse().ok())
                })
                .unwrap_or(0);
            result.insert((pid, start), (cpu, written));
        }
    }
    result
}

#[derive(Default)]
pub(crate) struct Activity {
    seen: HashSet<u64>,
    order: VecDeque<u64>,
    check: Option<Instant>,
    children: Children,
}

impl Activity {
    /// Only semantic parts of an update count. Transient timestamps and usage reports do not.
    pub(crate) fn update(&mut self, u: &Value) -> bool {
        let kind = u.text("sessionUpdate");
        let key = match kind {
            "agent_message_chunk" | "agent_thought_chunk" => {
                let content = &u["content"];
                let text = if content["type"] == "text" {
                    content.text("text")
                } else if kind == "agent_thought_chunk" {
                    content.as_str().unwrap_or_default()
                } else {
                    ""
                };
                if text.trim().is_empty() {
                    return false;
                }
                json!([kind, text])
            }
            "tool_call" | "tool_call_update" => {
                let id = u.text("toolCallId");
                let status = u.text("status");
                if id.trim().is_empty()
                    || !matches!(
                        status,
                        "" | "pending" | "in_progress" | "completed" | "failed"
                    )
                {
                    return false;
                }
                let output: Vec<_> = u
                    .items("content")
                    .filter_map(|item| {
                        let c = &item["content"];
                        (c["type"] == "text")
                            .then(|| c.text("text"))
                            .filter(|s| !s.is_empty())
                    })
                    .collect();
                if status.is_empty()
                    && output.is_empty()
                    && u.text("title").is_empty()
                    && u.text("name").is_empty()
                {
                    return false;
                }
                json!([id, status, output])
            }
            _ => return false,
        };
        self.distinct(key)
    }

    fn distinct(&mut self, key: Value) -> bool {
        let hash = crate::agents::hash_text(&key.to_string());
        if !self.seen.insert(hash) {
            return false;
        }
        self.order.push_back(hash);
        if self.order.len() > 2048
            && let Some(old) = self.order.pop_front()
        {
            self.seen.remove(&old);
        }
        true
    }

    pub(crate) fn keep_alive(
        &mut self,
        chat: &str,
        pid: u32,
        open: bool,
        quiet: Duration,
        limit: Duration,
    ) -> bool {
        let step = if cfg!(test) { millis(200) } else { secs(15) };
        if quiet < step || (quiet < limit && self.check.is_some_and(|at| at.elapsed() < step)) {
            return false;
        }
        self.check = Some(Instant::now());
        if waiting(chat) {
            return true;
        }
        if !open {
            self.children.samples.clear();
            return false;
        }
        // Avoid walking /proc on ordinary short turns.
        quiet >= limit / 2 && self.children.active(pid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_requires_new_text_or_tool_evidence() {
        let mut clock = Activity::default();
        let text =
            json!({"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"A"}});
        assert!(clock.update(&text));
        let mut tool =
            json!({"sessionUpdate":"tool_call_update","toolCallId":"build","status":"in_progress"});
        assert!(clock.update(&tool));
        tool["timestamp"] = json!(3);
        assert!(!clock.update(&tool));
        assert!(!clock.update(&text));
        tool["content"] =
            json!([{"type":"content","content":{"type":"text","text":"Built target"}}]);
        assert!(clock.update(&tool));
        tool["status"] = json!("completed");
        assert!(clock.update(&tool));
        assert!(!clock.update(&json!({"sessionUpdate":"tool_call","status":"in_progress"})));
        assert!(!clock.update(&json!({"sessionUpdate":"usage_update","used":123})));
    }
}

impl Activity {
    /// Compare provider content and tool transitions, excluding timestamps and transport metadata.
    pub(crate) fn native(&mut self, kind: &str, e: &Value) -> bool {
        if e["isReplay"] == true {
            return false;
        }
        let key = match kind {
            "claude" => match e.text("type") {
                "assistant" | "user" => {
                    let items: Vec<_> = e["message"]
                        .items("content")
                        .filter_map(|v| {
                            let kind = v.text("type");
                            let value = match kind {
                                "tool_use" => v.text("id"),
                                "tool_result" => v.text("tool_use_id"),
                                "thinking" | "text" => v.text(kind),
                                _ => return None,
                            };
                            (!value.trim().is_empty()).then_some((kind, value))
                        })
                        .collect();
                    if items.is_empty() {
                        return false;
                    }
                    json!(items)
                }
                "stream_event" => {
                    let event = &e["event"];
                    match event.text("type") {
                        "content_block_delta" => {
                            let delta = &event["delta"];
                            let (field, text) = ["text", "thinking", "partial_json"]
                                .into_iter()
                                .map(|key| (key, delta.text(key)))
                                .find(|(_, text)| !text.trim().is_empty())
                                .unwrap_or_default();
                            if text.is_empty() {
                                return false;
                            }
                            json!([event["index"], field, text])
                        }
                        "content_block_start" => {
                            let block = &event["content_block"];
                            if !matches!(block.text("type"), "tool_use" | "thinking" | "text") {
                                return false;
                            }
                            json!([event["index"], block["type"], block["id"]])
                        }
                        _ => return false,
                    }
                }
                _ => return false,
            },
            "chatgpt" if e["method"].is_string() => {
                let p = &e["params"];
                let method = e.text("method");
                match method {
                    "item/started" | "item/completed" if !p["item"].text("id").is_empty() => {
                        json!([method, p["item"]["id"]])
                    }
                    "item/commandExecution/outputDelta"
                    | "item/fileChange/outputDelta"
                    | "item/agentMessage/delta"
                    | "item/reasoning/summaryTextDelta"
                    | "item/reasoning/textDelta"
                        if !p.text("delta").trim().is_empty() =>
                    {
                        json!([method, p["itemId"], p["delta"]])
                    }
                    "item/mcpToolCall/progress" if !p.text("message").trim().is_empty() => {
                        json!([method, p["itemId"], p["message"]])
                    }
                    _ => return false,
                }
            }
            "chatgpt"
                if matches!(e.text("type"), "item.started" | "item.completed")
                    && !e["item"].text("id").is_empty() =>
            {
                json!([e["type"], e["item"]["id"]])
            }
            "gemini" if e["event"] == "step_update" => {
                let step = &e["step_update"];
                if !step["step_index"].is_number() || step.text("step_type").is_empty() {
                    return false;
                }
                json!([
                    step["step_index"],
                    step["state"],
                    step["text_delta"],
                    step["tool_info"]["output"]
                ])
            }
            "gemini" => return self.update(e),
            "opencode" => {
                let data = &e["data"];
                let event = e.text("type");
                match event {
                    "session.text.delta" | "session.reasoning.delta"
                        if !data.text("delta").trim().is_empty() =>
                    {
                        json!([event, data["id"], data["delta"]])
                    }
                    "session.text.ended"
                    | "session.reasoning.ended"
                    | "session.reasoning.completed"
                        if !data.text("text").trim().is_empty() =>
                    {
                        json!([event, data["id"], data["text"]])
                    }
                    "session.tool.input.started"
                    | "session.tool.called"
                    | "session.tool.success"
                    | "session.tool.failed"
                    | "permission.asked"
                        if !data.text("id").is_empty() =>
                    {
                        json!([event, data["id"]])
                    }
                    _ => return false,
                }
            }
            _ => return false,
        };
        self.distinct(key)
    }
}

#[test]
fn native_quiet_uses_distinct_provider_progress_not_replays() {
    for (provider, event, noise) in [
        (
            "claude",
            json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"text":"building"}}}),
            json!({"type":"system","subtype":"api_retry"}),
        ),
        (
            "chatgpt",
            json!({"method":"item/commandExecution/outputDelta","params":{"itemId":"a","delta":"built"}}),
            json!({"method":"item/commandExecution/outputDelta","params":{}}),
        ),
        (
            "gemini",
            json!({"sessionUpdate":"tool_call","toolCallId":"x","status":"in_progress"}),
            json!({"sessionUpdate":"usage_update","used":400}),
        ),
        (
            "opencode",
            json!({"type":"session.text.delta","data":{"delta":"working"}}),
            json!({"type":"heartbeat","data":{"sessionID":"s"}}),
        ),
    ] {
        let mut clock = Activity::default();
        assert!(clock.native(provider, &event), "{provider}");
        let mut again = event.clone();
        again["timestamp"] = json!(12345);
        assert!(!clock.native(provider, &again), "replay from {provider}");
        assert!(!clock.native(provider, &noise), "noise from {provider}");
        assert!(!clock.native(provider, &Value::Null));
    }
}

#[test]
fn native_quiet_malformed_claude_chunks_are_not_progress() {
    let mut clock = Activity::default();
    for event in [
        json!({"type":"stream_event","event":{"type":"content_block_delta","delta":{"timestamp":5}}}),
        json!({"type":"stream_event","event":{"type":"content_block_start","content_block":{}}}),
        json!({"type":"assistant","message":{"content":[{"type":"text","text":""}]}}),
    ] {
        assert!(!clock.native("claude", &event), "{event}");
    }
}
