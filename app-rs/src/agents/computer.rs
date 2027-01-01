//! Which turn may use its Bot's computer. The computer stays; the right to it is the turn's, and goes with it.
use super::*;
use crate::{app_mcp::keys, bots};

pub(crate) struct Lease { scope: keys::Scope, pub owner: String, writer: Writer, turn: f64 }

/// Whose computer a turn of `ai` in this chat may use.
fn owner(chat: &str, ai: &str) -> Option<String> {
    if ai == bots::AI { return None; }
    // (an installed Bot's own program, and only the one that was started for this turn)
    if bots::runs_chat(chat).is_some() { bots::cli::service_at_work(chat)?; }
    crate::computer::owner(chat)
}

impl Agent {
    pub(crate) fn bind_computer(&self, scope: &keys::Scope) {
        if scope.chat != self.id || self.stop_requested() { return; }
        let Some(owner) = owner(&self.id, &scope.ai) else { return };
        let mut st = self.lock();
        if working(&st) && !st.stopped && !st.closed && ai_of(&st) == scope.ai && st.computer.is_none() {
            st.computer = Some(Arc::new(Lease { scope: scope.clone(), owner, writer: Writer::of(&st), turn: st.turn_started }));
        }
    }

    /// The right of this call's turn, checked anew: a turn that is over, stopped or another AI's has none.
    pub(crate) fn computer(&self) -> Option<Arc<Lease>> {
        let lease = {
            let st = self.lock();
            let lease = st.computer.as_ref()?;
            if !working(&st) || st.stopped || st.closed || st.halted || shutting() || st.turn_started != lease.turn || is_helper(&st) != lease.scope.subagent { return None; }
            let writer = Writer::of(&st);
            if !writer.same_place(&lease.writer) || writer.account_name != lease.writer.account_name || writer.folder != lease.writer.folder || writer.model != lease.writer.model { return None; }
            lease.clone()
        };
        (keys::global().current(&lease.scope) && owner(&self.id, &lease.scope.ai)? == lease.owner).then_some(lease)
    }
    /// Whether the chat's turns have one, also while none runs.
    pub(crate) fn has_computer(&self) -> bool { owner(&self.id, &self.ai()).is_some() }
    pub(crate) fn computer_for(&self, scope: &keys::Scope) -> Option<Arc<Lease>> { self.computer().filter(|l| l.scope == *scope) }
}
