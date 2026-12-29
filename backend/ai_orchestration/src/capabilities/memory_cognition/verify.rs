//! Deterministic verifier enforcing `$bro` quality, status invariants, intra-batch chaining, and coverage.

use std::collections::{HashMap, HashSet};

use memory::{MemoryNodeKind, MemoryTreeNode, NodeStatus};
use serde::Deserialize;

use super::prepare::SessionWindowSpec;
use crate::engine::{parse_json_payload, VerificationOutcome};

const FORBIDDEN_TOPICS: &[&str] = &["general", "misc", "other", "temp", "untitled"];
const MIN_SUMMARY_CHARS: usize = 6;
const MAX_SUMMARY_CHARS: usize = 120;

#[derive(Clone, Debug, Default, Deserialize)]
pub(super) struct BatchTodoDraft {
    #[serde(default)]
    pub(super) why_pending: Option<String>,
    #[serde(default)]
    pub(super) next_step: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub(super) struct BatchBranchDraft {
    #[serde(default)]
    pub(super) turn_index: Option<u32>,
    #[serde(default)]
    pub(super) kind: Option<String>,
    pub(super) summary: String,
    #[serde(default)]
    pub(super) context: Option<String>,
    #[serde(default)]
    pub(super) why_pending: Option<String>,
    #[serde(default)]
    pub(super) next_step: Option<String>,
    #[serde(default)]
    pub(super) todo: Option<BatchTodoDraft>,
}

impl BatchBranchDraft {
    pub(super) fn resolved_why_pending(&self) -> Option<&str> {
        self.todo
            .as_ref()
            .and_then(|t| t.why_pending.as_deref())
            .or(self.why_pending.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub(super) fn resolved_next_step(&self) -> Option<&str> {
        self.todo
            .as_ref()
            .and_then(|t| t.next_step.as_deref())
            .or(self.next_step.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

#[derive(Clone, Debug, Deserialize)]
pub(super) struct BatchCommitDraft {
    #[serde(alias = "source_session_id")]
    pub(super) session_id: String,
    pub(super) topic_id: String,
    #[serde(default)]
    pub(super) topic_name: Option<String>,
    #[serde(default)]
    pub(super) topic_description: Option<String>,
    #[serde(default)]
    pub(super) parent_node_id: Option<String>,
    #[serde(default)]
    pub(super) parent_new_status: Option<String>,
    pub(super) status: String,
    #[serde(default)]
    pub(super) kind: Option<String>,
    #[serde(default)]
    pub(super) turn_index: Option<u32>,
    pub(super) summary: String,
    #[serde(default)]
    pub(super) context: Option<String>,
    #[serde(default)]
    pub(super) detail: Option<String>,
    #[serde(default)]
    pub(super) todo: Option<BatchTodoDraft>,
    #[serde(default)]
    pub(super) why_pending: Option<String>,
    #[serde(default)]
    pub(super) next_step: Option<String>,
    #[serde(default)]
    pub(super) unexplored_branches: Vec<BatchBranchDraft>,
}

impl BatchCommitDraft {
    pub(super) fn resolved_why_pending(&self) -> Option<&str> {
        self.todo
            .as_ref()
            .and_then(|t| t.why_pending.as_deref())
            .or(self.why_pending.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub(super) fn resolved_next_step(&self) -> Option<&str> {
        self.todo
            .as_ref()
            .and_then(|t| t.next_step.as_deref())
            .or(self.next_step.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

#[derive(Clone, Debug, Deserialize)]
pub(super) struct NodeUpdateDraft {
    pub(super) node_id: String,
    pub(super) new_status: String,
    pub(super) status_reason: String,
    #[serde(default)]
    pub(super) resolved_by_session_id: Option<String>,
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
    pub(super) node_updates: Vec<NodeUpdateDraft>,
    #[serde(default)]
    pub(super) skipped_sessions: Vec<SkippedSessionDraft>,
}

pub(super) fn parse_node_kind(raw: &str) -> Option<MemoryNodeKind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "task" => Some(MemoryNodeKind::Task),
        "decision" => Some(MemoryNodeKind::Decision),
        "pitfall" => Some(MemoryNodeKind::Pitfall),
        _ => None,
    }
}

/// Shared deterministic intra-batch node ID allocator used by both verifier and committer.
pub(super) fn allocate_node_id(
    short_id: &str,
    turn_index: u32,
    sub_index: Option<u32>,
    used_ids: &mut HashSet<String>,
) -> String {
    let primary = MemoryTreeNode::format_id(short_id, turn_index, sub_index);
    if used_ids.insert(primary.clone()) {
        return primary;
    }
    let mut next_sub = sub_index.unwrap_or(0).saturating_add(1);
    loop {
        let candidate = MemoryTreeNode::format_id(short_id, turn_index, Some(next_sub));
        if used_ids.insert(candidate.clone()) {
            return candidate;
        }
        next_sub = next_sub.saturating_add(1);
    }
}

fn starts_with_node_anchor(text: &str) -> bool {
    let trimmed = text.trim_start();
    let Some(rest) = trimmed.strip_prefix('[') else {
        return false;
    };
    let Some((inside, _)) = rest.split_once(']') else {
        return false;
    };
    let Some((short, after)) = inside.split_once("#T") else {
        return false;
    };
    !short.is_empty() && after.chars().next().is_some_and(|c| c.is_ascii_digit())
}

fn validate_summary(field_name: &str, raw: &str, diagnostics: &mut Vec<String>) {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        diagnostics.push(format!("{field_name} must not be empty"));
        return;
    }
    if trimmed.contains('\n') || trimmed.contains('\r') {
        diagnostics.push(format!("{field_name} must be a single line"));
    }
    if starts_with_node_anchor(trimmed) {
        diagnostics.push(format!(
            "{field_name} must not start with a [short#Tn] anchor prefix"
        ));
    }
    let len = trimmed.chars().count();
    if !(MIN_SUMMARY_CHARS..=MAX_SUMMARY_CHARS).contains(&len) {
        diagnostics.push(format!(
            "{field_name} length ({len}) must be between {MIN_SUMMARY_CHARS} and {MAX_SUMMARY_CHARS} characters"
        ));
    }
}

pub(super) fn verify_batch_output(
    raw_text: &str,
    session_windows: &HashMap<String, SessionWindowSpec>,
    existing_node_topics: &HashMap<String, String>,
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
    let mut known_node_topics = existing_node_topics.clone();
    let mut batch_used_ids = HashSet::new();
    let mut committed_sessions = HashSet::new();
    let mut skipped_sessions = HashSet::new();

    for (idx, commit) in draft.commits.iter().enumerate() {
        let sid = commit.session_id.trim();
        let window = session_windows.get(sid);
        if let Some(win) = window {
            committed_sessions.insert(sid.to_string());
            match commit.turn_index {
                Some(turn_idx)
                    if turn_idx >= win.window_start_turn && turn_idx <= win.window_end_turn => {}
                Some(turn_idx) => diagnostics.push(format!(
                    "commits[{idx}].turn_index {turn_idx} is out of bounds for session '{sid}' ({}..={})",
                    win.window_start_turn, win.window_end_turn
                )),
                None => diagnostics.push(format!(
                    "commits[{idx}].turn_index is required ({}..={})",
                    win.window_start_turn, win.window_end_turn
                )),
            }
        } else {
            diagnostics.push(format!(
                "commits[{idx}].session_id '{sid}' is outside the current batch"
            ));
        }

        let topic = commit.topic_id.trim();
        if let Some(parent_id) = commit
            .parent_node_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            match known_node_topics.get(parent_id) {
                None => diagnostics.push(format!(
                    "commits[{idx}].parent_node_id '{parent_id}' does not exist in project memory state or earlier batch commits"
                )),
                Some(owner_topic) if !topic.is_empty() && owner_topic != topic => {
                    diagnostics.push(format!(
                        "commits[{idx}].parent_node_id '{parent_id}' belongs to topic '{owner_topic}', not '{topic}'"
                    ));
                }
                Some(_) => {}
            }
        }

        if topic.is_empty() {
            diagnostics.push(format!("commits[{idx}].topic_id must not be empty"));
        } else if FORBIDDEN_TOPICS
            .iter()
            .any(|bad| topic.eq_ignore_ascii_case(bad))
        {
            diagnostics.push(format!(
                "commits[{idx}].topic_id must not be '{topic}'; choose a specific kebab-case topic"
            ));
        }

        match commit.kind.as_deref().and_then(parse_node_kind) {
            Some(_) => {}
            None => diagnostics.push(format!(
                "commits[{idx}].kind must be one of task, decision, or pitfall (never todo)"
            )),
        }

        validate_summary(
            &format!("commits[{idx}].summary"),
            &commit.summary,
            &mut diagnostics,
        );

        let parsed_status = commit.status.parse::<NodeStatus>().ok();
        match parsed_status {
            Some(status) if status.is_assignable() => {}
            _ => diagnostics.push(format!(
                "commits[{idx}].status '{}' is invalid (use completed, unexplored, or dismissed)",
                commit.status
            )),
        }

        if parsed_status == Some(NodeStatus::Unexplored) {
            if commit
                .context
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none()
            {
                diagnostics.push(format!(
                    "commits[{idx}].context is required when status is unexplored"
                ));
            }
            if commit.resolved_why_pending().is_none() {
                diagnostics.push(format!(
                    "commits[{idx}].todo.why_pending is required when status is unexplored"
                ));
            }
            if commit.resolved_next_step().is_none() {
                diagnostics.push(format!(
                    "commits[{idx}].todo.next_step is required when status is unexplored"
                ));
            }
        }

        if let Some(ref parent_status) = commit.parent_new_status {
            match parent_status.parse::<NodeStatus>() {
                Ok(status) if status.is_assignable() => {}
                _ => diagnostics.push(format!(
                    "commits[{idx}].parent_new_status '{parent_status}' is invalid"
                )),
            }
        }

        let main_turn = commit
            .turn_index
            .unwrap_or_else(|| window.map_or(1, |w| w.window_start_turn))
            .max(1);
        if let Some(win) = window {
            let main_id = allocate_node_id(&win.short_id, main_turn, None, &mut batch_used_ids);
            known_node_topics.insert(main_id, topic.to_string());
        }

        for (b_idx, branch) in commit.unexplored_branches.iter().enumerate() {
            validate_summary(
                &format!("commits[{idx}].unexplored_branches[{b_idx}].summary"),
                &branch.summary,
                &mut diagnostics,
            );
            if let Some(ref b_kind) = branch.kind {
                if parse_node_kind(b_kind).is_none() {
                    diagnostics.push(format!(
                        "commits[{idx}].unexplored_branches[{b_idx}].kind must be task, decision, or pitfall"
                    ));
                }
            }
            let b_turn = branch.turn_index.unwrap_or(main_turn);
            if let Some(win) = window {
                if b_turn < win.window_start_turn || b_turn > win.window_end_turn {
                    diagnostics.push(format!(
                        "commits[{idx}].unexplored_branches[{b_idx}].turn_index {b_turn} is out of bounds ({}..={})",
                        win.window_start_turn, win.window_end_turn
                    ));
                }
                let branch_id = allocate_node_id(
                    &win.short_id,
                    b_turn.max(1),
                    Some((b_idx + 1) as u32),
                    &mut batch_used_ids,
                );
                known_node_topics.insert(branch_id, topic.to_string());
            }
            if branch.resolved_why_pending().is_none() {
                diagnostics.push(format!(
                    "commits[{idx}].unexplored_branches[{b_idx}].why_pending is required"
                ));
            }
            if branch.resolved_next_step().is_none() {
                diagnostics.push(format!(
                    "commits[{idx}].unexplored_branches[{b_idx}].next_step is required"
                ));
            }
        }
    }

    for (idx, upd) in draft.node_updates.iter().enumerate() {
        let target_id = upd.node_id.trim();
        if target_id.is_empty() || !known_node_topics.contains_key(target_id) {
            diagnostics.push(format!(
                "node_updates[{idx}].node_id '{target_id}' does not exist in project memory state or earlier batch commits"
            ));
        }
        match upd.new_status.parse::<NodeStatus>() {
            Ok(NodeStatus::Completed | NodeStatus::Dismissed) => {}
            _ => diagnostics.push(format!(
                "node_updates[{idx}].new_status '{}' is invalid (only completed or dismissed allowed)",
                upd.new_status
            )),
        }
        if upd.status_reason.trim().is_empty() {
            diagnostics.push(format!(
                "node_updates[{idx}].status_reason must not be empty"
            ));
        }
        if let Some(resolved_by) = upd
            .resolved_by_session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !session_windows.contains_key(resolved_by) {
                diagnostics.push(format!(
                    "node_updates[{idx}].resolved_by_session_id '{resolved_by}' is outside the current batch"
                ));
            }
        }
    }

    for (idx, skipped) in draft.skipped_sessions.iter().enumerate() {
        let sid = skipped.session_id.trim();
        if !session_windows.contains_key(sid) {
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

    for missing in session_windows.keys() {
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
