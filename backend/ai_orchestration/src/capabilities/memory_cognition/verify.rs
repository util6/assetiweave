//! Deterministic verifier enforcing topic hygiene, batch scope, and full session coverage.

use std::collections::{HashMap, HashSet};

use memory::NodeStatus;
use serde::Deserialize;

use crate::engine::{parse_json_payload, VerificationOutcome};

#[derive(Clone, Debug, Deserialize)]
pub(super) struct BatchBranchDraft {
    #[serde(default)]
    pub(super) turn_index: Option<u32>,
    pub(super) summary: String,
}

#[derive(Clone, Debug, Deserialize)]
pub(super) struct BatchCommitDraft {
    #[serde(alias = "source_session_id")]
    pub(super) session_id: String,
    pub(super) topic_id: String,
    #[serde(default)]
    pub(super) topic_name: Option<String>,
    #[serde(default)]
    pub(super) parent_node_id: Option<String>,
    #[serde(default)]
    pub(super) parent_new_status: Option<String>,
    pub(super) status: String,
    #[serde(default)]
    pub(super) turn_index: Option<u32>,
    pub(super) summary: String,
    #[serde(default)]
    pub(super) unexplored_branches: Vec<BatchBranchDraft>,
}

#[derive(Clone, Debug, Deserialize)]
pub(super) struct SkippedSessionDraft {
    #[serde(alias = "source_session_id")]
    pub(super) session_id: String,
    pub(super) reason: String,
}

#[derive(Clone, Debug, Deserialize)]
pub(super) struct BatchOutputDraft {
    #[serde(default)]
    pub(super) commits: Vec<BatchCommitDraft>,
    #[serde(default)]
    pub(super) skipped_sessions: Vec<SkippedSessionDraft>,
}

pub(super) fn verify_batch_output(
    raw_text: &str,
    allowed_sessions: &HashSet<String>,
    batch_turn_counts: &HashMap<String, u32>,
    existing_node_ids: &HashSet<String>,
) -> VerificationOutcome<BatchOutputDraft> {
    let draft = match parse_json_payload::<BatchOutputDraft>(raw_text) {
        Ok(parsed) => parsed,
        Err(err) => {
            return VerificationOutcome::NeedsRepair {
                diagnostics: vec![format!("invalid JSON output: {err}")],
            };
        }
    };

    let mut diagnostics = Vec::new();
    let mut committed_sessions = HashSet::new();
    let mut skipped_sessions = HashSet::new();

    for (idx, commit) in draft.commits.iter().enumerate() {
        let sid = commit.session_id.trim();
        if !allowed_sessions.contains(sid) {
            diagnostics.push(format!(
                "commits[{idx}].session_id '{sid}' is outside the current batch"
            ));
        } else {
            committed_sessions.insert(sid.to_string());
            if let Some(turn_idx) = commit.turn_index {
                let max_turns = batch_turn_counts.get(sid).copied().unwrap_or(0);
                if turn_idx == 0 || (max_turns > 0 && turn_idx > max_turns) {
                    diagnostics.push(format!(
                        "commits[{idx}].turn_index {turn_idx} is out of bounds for session '{sid}' (1..={max_turns})"
                    ));
                }
            }
        }

        if let Some(parent_id) = commit
            .parent_node_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !existing_node_ids.contains(parent_id) {
                diagnostics.push(format!(
                    "commits[{idx}].parent_node_id '{parent_id}' does not exist in project memory state"
                ));
            }
        }

        let topic = commit.topic_id.trim();
        if topic.is_empty() {
            diagnostics.push(format!("commits[{idx}].topic_id must not be empty"));
        } else if topic.eq_ignore_ascii_case("general") {
            diagnostics.push(format!(
                "commits[{idx}].topic_id must not be 'general'; choose a specific kebab-case topic"
            ));
        }

        if commit.summary.trim().is_empty() {
            diagnostics.push(format!("commits[{idx}].summary must not be empty"));
        }

        match commit.status.parse::<NodeStatus>() {
            Ok(status) if status.is_assignable() => {}
            _ => diagnostics.push(format!(
                "commits[{idx}].status '{}' is invalid (use completed, unexplored, or dismissed)",
                commit.status
            )),
        }

        if let Some(ref parent_status) = commit.parent_new_status {
            match parent_status.parse::<NodeStatus>() {
                Ok(status) if status.is_assignable() => {}
                _ => diagnostics.push(format!(
                    "commits[{idx}].parent_new_status '{parent_status}' is invalid"
                )),
            }
        }
    }

    for (idx, skipped) in draft.skipped_sessions.iter().enumerate() {
        let sid = skipped.session_id.trim();
        if !allowed_sessions.contains(sid) {
            diagnostics.push(format!(
                "skipped_sessions[{idx}].session_id '{sid}' is outside the current batch"
            ));
        } else {
            if committed_sessions.contains(sid) {
                diagnostics.push(format!(
                    "session '{sid}' appears in both commits and skipped_sessions"
                ));
            }
            skipped_sessions.insert(sid.to_string());
        }
        if skipped.reason.trim().is_empty() {
            diagnostics.push(format!("skipped_sessions[{idx}].reason must not be empty"));
        }
    }

    for missing in allowed_sessions {
        if !committed_sessions.contains(missing) && !skipped_sessions.contains(missing) {
            diagnostics.push(format!(
                "session '{missing}' is missing from both commits and skipped_sessions"
            ));
        }
    }

    if diagnostics.is_empty() {
        VerificationOutcome::Valid(draft)
    } else {
        VerificationOutcome::NeedsRepair { diagnostics }
    }
}
