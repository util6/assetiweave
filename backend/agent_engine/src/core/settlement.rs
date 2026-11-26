//! Terminal settlement state machine.
//!
//! Any terminal outcome — normal completion, user interruption, protocol failure, or an
//! unexpected child-process exit — must close every tool call, approval request, questionnaire,
//! and subagent that the provider left open. Otherwise the UI keeps rendering "running" cards
//! forever. [`TurnSettlement`] observes the event stream for one turn and synthesizes the
//! missing terminal events exactly once.

use std::collections::{BTreeMap, BTreeSet};

use agent_contracts::{
    ApprovalDecision, ItemId, ProviderError, ProviderEvent, RuntimeRequestId, SubagentId,
    SubagentStatus, ThreadId, ToolCallStatus, TurnId, TurnTerminalStatus,
};

/// Tracks the open interactive state of a single turn.
pub struct TurnSettlement {
    thread_id: ThreadId,
    turn_id: TurnId,
    open_tools: BTreeSet<ItemId>,
    pending_approvals: BTreeSet<RuntimeRequestId>,
    pending_user_inputs: BTreeSet<RuntimeRequestId>,
    running_subagents: BTreeSet<SubagentId>,
    pending_background_work: usize,
    settled: bool,
}

impl TurnSettlement {
    /// Creates an empty settlement tracker for `thread_id`/`turn_id`.
    pub fn new(thread_id: ThreadId, turn_id: TurnId) -> Self {
        Self {
            thread_id,
            turn_id,
            open_tools: BTreeSet::new(),
            pending_approvals: BTreeSet::new(),
            pending_user_inputs: BTreeSet::new(),
            running_subagents: BTreeSet::new(),
            pending_background_work: 0,
            settled: false,
        }
    }

    /// Returns true when settlement has already been emitted for this turn.
    pub const fn is_settled(&self) -> bool {
        self.settled
    }

    /// Records an event without emitting anything.
    pub fn observe(&mut self, event: &ProviderEvent) {
        if !self.matches_turn(event) {
            return;
        }
        match event {
            ProviderEvent::ToolCallStarted { item_id, .. } => {
                self.open_tools.insert(item_id.clone());
            }
            ProviderEvent::ToolCallCompleted { item_id, .. } => {
                self.open_tools.remove(item_id);
            }
            ProviderEvent::ApprovalRequested { request_id, .. } => {
                self.pending_approvals.insert(request_id.clone());
            }
            ProviderEvent::ApprovalResolved { request_id, .. } => {
                self.pending_approvals.remove(request_id);
            }
            ProviderEvent::UserInputRequested { request_id, .. } => {
                self.pending_user_inputs.insert(request_id.clone());
            }
            ProviderEvent::UserInputResolved { request_id, .. } => {
                self.pending_user_inputs.remove(request_id);
            }
            ProviderEvent::SubagentUpdated {
                subagent_id,
                status,
                ..
            } => match status {
                SubagentStatus::Running => {
                    self.running_subagents.insert(subagent_id.clone());
                }
                SubagentStatus::Completed | SubagentStatus::Failed | SubagentStatus::Cancelled => {
                    self.running_subagents.remove(subagent_id);
                }
            },
            ProviderEvent::BackgroundWorkUpdated { pending_count, .. } => {
                self.pending_background_work = *pending_count;
            }
            ProviderEvent::TurnTerminal { .. } => {
                self.settled = true;
            }
            _ => {}
        }
    }

    /// Emits all missing terminal events followed by [`ProviderEvent::TurnTerminal`].
    ///
    /// The method is idempotent: once a turn is settled it returns an empty vector.
    pub fn settle(
        &mut self,
        status: TurnTerminalStatus,
        error: Option<ProviderError>,
        prompt_dropped: bool,
        thread_reusable: bool,
    ) -> Vec<ProviderEvent> {
        if self.settled {
            return Vec::new();
        }
        self.settled = true;
        let tool_status = match status {
            TurnTerminalStatus::Interrupted | TurnTerminalStatus::Cancelled => {
                ToolCallStatus::Cancelled
            }
            TurnTerminalStatus::Failed | TurnTerminalStatus::Completed => ToolCallStatus::Failed,
        };
        let mut events = Vec::new();
        for item_id in std::mem::take(&mut self.open_tools) {
            events.push(ProviderEvent::ToolCallCompleted {
                thread_id: self.thread_id.clone(),
                turn_id: self.turn_id.clone(),
                item_id,
                status: tool_status,
                output: None,
                exit_code: None,
                error: Some("turn settled before the tool call completed".to_string()),
            });
        }
        for request_id in std::mem::take(&mut self.pending_approvals) {
            events.push(ProviderEvent::ApprovalResolved {
                thread_id: self.thread_id.clone(),
                request_id,
                decision: ApprovalDecision::Cancel,
                feedback: Some("turn settled".to_string()),
            });
        }
        for request_id in std::mem::take(&mut self.pending_user_inputs) {
            events.push(ProviderEvent::UserInputResolved {
                thread_id: self.thread_id.clone(),
                request_id,
                answers: BTreeMap::new(),
            });
        }
        for subagent_id in std::mem::take(&mut self.running_subagents) {
            events.push(ProviderEvent::SubagentUpdated {
                thread_id: self.thread_id.clone(),
                subagent_id,
                parent_turn_id: Some(self.turn_id.clone()),
                role: String::new(),
                status: SubagentStatus::Cancelled,
                prompt_summary: None,
                progress: None,
                result_summary: Some("turn settled".to_string()),
                child_thread_id: None,
                native_session_id: None,
            });
        }
        if self.pending_background_work > 0 {
            self.pending_background_work = 0;
            events.push(ProviderEvent::BackgroundWorkUpdated {
                thread_id: self.thread_id.clone(),
                provider_turn_id: None,
                pending_count: 0,
            });
        }
        events.push(ProviderEvent::TurnTerminal {
            thread_id: self.thread_id.clone(),
            turn_id: self.turn_id.clone(),
            provider_turn_id: None,
            status,
            error,
            prompt_dropped,
            thread_reusable,
        });
        events
    }

    fn matches_turn(&self, event: &ProviderEvent) -> bool {
        match event {
            ProviderEvent::ToolCallStarted {
                thread_id, turn_id, ..
            }
            | ProviderEvent::ToolCallOutputDelta {
                thread_id, turn_id, ..
            }
            | ProviderEvent::ToolCallCompleted {
                thread_id, turn_id, ..
            }
            | ProviderEvent::FileChanged {
                thread_id, turn_id, ..
            }
            | ProviderEvent::PlanUpdated {
                thread_id, turn_id, ..
            }
            | ProviderEvent::TextDelta {
                thread_id, turn_id, ..
            }
            | ProviderEvent::TextCompleted {
                thread_id, turn_id, ..
            }
            | ProviderEvent::ReasoningDelta {
                thread_id, turn_id, ..
            }
            | ProviderEvent::TurnUsageReported {
                thread_id, turn_id, ..
            } => thread_id == &self.thread_id && turn_id == &self.turn_id,
            ProviderEvent::TurnStarted {
                thread_id, turn_id, ..
            } => thread_id == &self.thread_id && turn_id == &self.turn_id,
            ProviderEvent::ApprovalRequested {
                thread_id, turn_id, ..
            } => {
                thread_id == &self.thread_id
                    && turn_id.as_ref().is_none_or(|id| id == &self.turn_id)
            }
            ProviderEvent::ApprovalResolved { thread_id, .. }
            | ProviderEvent::UserInputRequested { thread_id, .. }
            | ProviderEvent::UserInputResolved { thread_id, .. }
            | ProviderEvent::SubagentUpdated { thread_id, .. }
            | ProviderEvent::BackgroundWorkUpdated { thread_id, .. }
            | ProviderEvent::StartupPhase {
                thread_id: Some(thread_id),
                ..
            }
            | ProviderEvent::ThreadBound { thread_id, .. } => thread_id == &self.thread_id,
            ProviderEvent::TurnTerminal {
                thread_id, turn_id, ..
            } => thread_id == &self.thread_id && turn_id == &self.turn_id,
            _ => true,
        }
    }
}

#[cfg(test)]
#[path = "settlement_tests.rs"]
mod tests;
