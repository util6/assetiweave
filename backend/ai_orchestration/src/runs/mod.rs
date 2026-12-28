//! Durable micro-orchestration ledger, state machine, and zero-AI automations (ADR-0031 T07/T11).

mod automation;
mod state_machine;
mod store;
mod types;

pub use automation::{
    create_automation, evaluate_automation_precheck, get_automation, list_automations,
    record_automation_check, set_automation_enabled, trigger_automation, AutomationListParams,
    AutomationToggleParams, AutomationTriggerOutcome, AutomationTriggerParams,
    CapabilityAutomationRecord, CreateAutomationParams,
};
pub(crate) use store::finalize_proposal_gate;
pub use store::{
    cancel_run, create_run, create_run_gate, create_run_task, decide_gate, get_run_detail,
    list_gates, list_runs, record_run_attempt, transition_run, transition_run_task,
    NewRunAttemptInput, NewRunGateInput, NewRunInput, NewRunTaskInput,
};
pub use types::{
    CapabilityRunAttemptRecord, CapabilityRunDetail, CapabilityRunGateRecord, CapabilityRunRecord,
    CapabilityRunTaskRecord, GateDecideParams, GateDecision, GateDecisionOutcome, GateListParams,
    GateStatus, RunIdParams, RunListParams, RunStatus, RunTaskStatus, RunTriggerKind,
};

#[cfg(test)]
#[path = "runs_tests.rs"]
mod tests;
