//! The toolbox credential lives across turns. A desktop never does.
use super::*;
use crate::{app_mcp::keys, bots, cli_bot::desktop::Desktop, manager};

pub(crate) struct Lease {
    pub scope: keys::Scope,
    pub screen: Mutex<Option<Desktop>>,
    owner: String,
    writer: Writer,
    turn: f64,
}

impl Drop for Lease {
    fn drop(&mut self) {
        // Removing a container can take seconds. Never hold the chat lock for Docker.
        if let Some(screen) = self
            .screen
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            thread::spawn(move || drop(screen));
        }
    }
}

fn owner(chat: &str, ai: &str) -> Option<String> {
    if ai == bots::AI || manager::of_chat(chat).is_some_and(|m| !m.works) {
        return None;
    }
    if bots::runs_chat(chat).is_some() {
        // The AI stored on an installed Bot's chat is not its executable.
        return bots::cli::desktop_service(chat).map(|id| format!("installed/{id}"));
    }
    if !matches!(ai, "claude" | "chatgpt" | "gemini" | "opencode") {
        return None;
    }
    if let Some(job) = manager::job_id_for_notes(chat) {
        return Some(format!("job/{job}"));
    }
    if manager::works_itself(chat) {
        return Some(format!("manager/{chat}"));
    }
    if let Some(id) = crate::routines::job_id_for_notes(chat) {
        return crate::routines::run_by(chat)
            .filter(|r| {
                r.agent_id.is_some()
                    || crate::routines::heard_by(chat)
                        .is_some_and(|lead| manager::is_manager(&lead))
            })
            .map(|_| format!("routine/{id}"));
    }
    crate::server_agents::list()
        .into_iter()
        .find(|a| {
            a.standing_chat_id.as_deref() == Some(chat) || a.chat_ids.iter().any(|c| c == chat)
        })
        .map(|a| format!("agent/{}", a.id))
}

impl Agent {
    pub(crate) fn bind_desktop(&self, scope: &keys::Scope) {
        if scope.chat != self.id || self.stop_requested() {
            return;
        }
        let Some(owner) = owner(&self.id, &scope.ai) else {
            return;
        };
        let mut st = self.lock();
        if working(&st)
            && !st.stopped
            && !st.closed
            && ai_of(&st) == scope.ai
            && st.desktop.is_none()
        {
            st.desktop = Some(Arc::new(Lease {
                scope: scope.clone(),
                screen: Mutex::new(None),
                owner,
                writer: Writer::of(&st),
                turn: st.turn_started,
            }));
        }
    }

    pub(crate) fn desktop(&self) -> Option<Arc<Lease>> {
        let lease = {
            let st = self.lock();
            let lease = st.desktop.as_ref()?;
            if !working(&st)
                || st.stopped
                || st.closed
                || st.halted
                || shutting()
                || st.turn_started != lease.turn
                || is_helper(&st) != lease.scope.subagent
            {
                return None;
            }
            let writer = Writer::of(&st);
            if !writer.same_place(&lease.writer)
                || writer.account_name != lease.writer.account_name
                || writer.folder != lease.writer.folder
                || writer.model != lease.writer.model
            {
                return None;
            }
            lease.clone()
        };
        if !keys::global().current(&lease.scope) || owner(&self.id, &lease.scope.ai)? != lease.owner
        {
            return None;
        }
        Some(lease)
    }
}
