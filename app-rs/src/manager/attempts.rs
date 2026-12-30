//! The job owns its chat across attempts. A missing report never transfers ownership.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attempts {
    serial: u64,
    pub start: StartPoint,
    pub history: Vec<Value>,
    pub late: Option<Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StartPoint {
    pub branch: String,
    pub head: String,
}

pub fn checkout(chat: &str) -> StartPoint {
    let Some(a) = agents::get(chat) else {
        return StartPoint::default();
    };
    let tree = a.tree();
    let Some(path) = tree
        .as_ref()
        .map(|t| t.folder())
        .or_else(|| a.project().map(PathBuf::from))
    else {
        return StartPoint::default();
    };
    let (ok, output) = projects::git_in(&path, &["rev-parse", "--verify", "HEAD"]);
    StartPoint {
        branch: tree.map(|t| t.branch).unwrap_or_default(),
        head: if ok {
            output.trim().into()
        } else {
            String::new()
        },
    }
}

impl Job {
    pub(super) fn uncertain(&self) -> bool {
        self.state == WORKING && self.far.as_ref().is_some_and(|f| f.asleep || f.unknown)
    }

    pub(super) fn attempt(&self) -> Value {
        if self.chat.is_empty() {
            return Value::Null;
        }
        let state = if self.uncertain() {
            "unknown"
        } else {
            self.state.as_str()
        };
        json!({
            "id": format!("{}-{}", self.id, self.attempts.serial + 1),
            "chat": self.chat, "machine": self.machine(),
            "branch": self.attempts.start.branch, "head": self.attempts.start.head,
            "state": state, "report": self.note, "at": self.at,
        })
    }

    pub(super) fn restart(&mut self) {
        if self.chat.is_empty() || self.state == WAITING {
            return;
        }
        let before = self.attempt();
        self.attempts.history.push(before);
        if self.attempts.history.len() > 20 {
            self.attempts.history.remove(0);
        }
        self.attempts.serial += 1;
        self.attempts.start = StartPoint::default();
    }
}

/// Keep local and borrowed checkouts until the job is settled or explicitly released.
/// Cleanup checks both open and saved chats, including before startup reconciliation.
pub(crate) fn keeps_tree(chat: &str) -> bool {
    if chat.is_empty() {
        return false;
    }
    read(|all| {
        all.iter().any(|m| {
            !m.off
                && m.jobs
                    .iter()
                    .any(|j| (j.chat == chat || j.into == chat) && j.state != DONE)
        })
    }) || lent::keeps_tree(chat)
}
