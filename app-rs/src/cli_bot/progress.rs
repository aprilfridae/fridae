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
