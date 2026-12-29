//! Atomic per-batch commit via `MemoryService::commit_memory_batch_atomic_in` (no `last_sync.json` overwrite).

use std::collections::HashSet;

use asset_core::contracts::{AppError, AppResult};
use memory::{
    BatchMemoryCommitItem, BatchMemoryCommitPlan, LastSyncNodeEntry, MemoryNodeKind,
    MemoryNodeStatusPatch, MemoryNodeTodo, MemoryTreeNode, NodeStatus, SkippedSessionWatermark,
    TodoVerdict, TopicEvolutionCommitPayload,
};

use super::prepare::PlannedBatch;
use super::verify::{allocate_node_id, parse_node_kind, BatchOutputDraft};
use crate::engine::CapabilityExecContext;

pub(super) struct BatchSkippedRecord {
    pub(super) session_id: String,
    pub(super) short_id: String,
    pub(super) title: String,
    pub(super) reason: String,
}

pub(super) struct BatchCommitSummary {
    pub(super) commits_applied: usize,
    pub(super) node_updates_applied: usize,
    pub(super) watermarks_advanced: usize,
    pub(super) sync_entries: Vec<LastSyncNodeEntry>,
    pub(super) skipped_records: Vec<BatchSkippedRecord>,
}

fn non_empty(value: Option<String>) -> Option<String> {
    value
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub(super) async fn commit_verified_batch(
    ctx: &CapabilityExecContext,
    batch: &PlannedBatch,
    draft: BatchOutputDraft,
) -> AppResult<BatchCommitSummary> {
    let storage = ctx.memory().memory_storage();
    let now = chrono::Utc::now().to_rfc3339();
    let mut batch_used_ids = HashSet::new();
    let mut commits = Vec::with_capacity(draft.commits.len());

    for commit in draft.commits {
        let sid = commit.session_id.trim();
        let session = batch
            .find_session(sid)
            .ok_or_else(|| AppError::Validation(format!("unknown batch session '{sid}'")))?;
        let turn_index = commit
            .turn_index
            .unwrap_or(session.window_start_turn)
            .max(1);
        let status = commit
            .status
            .parse::<NodeStatus>()
            .map_err(AppError::Validation)?;
        let parent_new_status = match commit.parent_new_status.as_deref() {
            Some(raw) => Some(raw.parse::<NodeStatus>().map_err(AppError::Validation)?),
            None => None,
        };
        let kind = commit
            .kind
            .as_deref()
            .and_then(parse_node_kind)
            .ok_or_else(|| AppError::Validation("missing valid commit kind".to_string()))?;
        let context = non_empty(commit.context.clone());
        let detail = non_empty(commit.detail.clone());
        let parent_node_id = non_empty(commit.parent_node_id.clone());

        let todo = if status == NodeStatus::Unexplored {
            let why_pending = commit
                .resolved_why_pending()
                .ok_or_else(|| {
                    AppError::Validation("missing todo.why_pending for unexplored node".to_string())
                })?
                .to_string();
            let next_step = commit
                .resolved_next_step()
                .ok_or_else(|| {
                    AppError::Validation("missing todo.next_step for unexplored node".to_string())
                })?
                .to_string();
            Some(MemoryNodeTodo {
                why_pending,
                next_step,
                verdict: TodoVerdict::Unverified,
                reality_note: None,
                checked_at: None,
                checked_git_head: None,
            })
        } else {
            None
        };

        let node_id = allocate_node_id(&session.short_id, turn_index, None, &mut batch_used_ids);
        let new_node = MemoryTreeNode {
            id: node_id.clone(),
            parent_id: parent_node_id.clone(),
            topic_id: commit.topic_id.trim().to_string(),
            summary: commit.summary.trim().to_string(),
            status,
            source_session_id: session.session_id.clone(),
            turn_index,
            turn_started_at: None,
            kind: Some(kind),
            context: context.clone(),
            detail,
            status_reason: None,
            resolved_by_session_id: None,
            todo,
            created_at: now.clone(),
            updated_at: now.clone(),
        };

        // Self-ablation fix:
        // - Completed milestone attaches follow-up branches as children (`Some(new_node.id)`).
        // - Unexplored/Dismissed main node attaches branches as siblings (`parent_node_id`)
        //   so the main unexplored node is NOT hidden by its own child.
        let branch_parent_id = if status == NodeStatus::Completed {
            Some(node_id)
        } else {
            parent_node_id.clone()
        };

        let mut unexplored_siblings = Vec::with_capacity(commit.unexplored_branches.len());
        for (idx, branch) in commit.unexplored_branches.into_iter().enumerate() {
            let b_turn = branch.turn_index.unwrap_or(turn_index).max(1);
            let b_kind = branch
                .kind
                .as_deref()
                .and_then(parse_node_kind)
                .unwrap_or(MemoryNodeKind::Task);
            let b_why = branch
                .resolved_why_pending()
                .ok_or_else(|| {
                    AppError::Validation("missing why_pending for unexplored branch".to_string())
                })?
                .to_string();
            let b_next = branch
                .resolved_next_step()
                .ok_or_else(|| {
                    AppError::Validation("missing next_step for unexplored branch".to_string())
                })?
                .to_string();
            let b_context = non_empty(branch.context).or_else(|| context.clone());
            let b_id = allocate_node_id(
                &session.short_id,
                b_turn,
                Some((idx + 1) as u32),
                &mut batch_used_ids,
            );
            unexplored_siblings.push(MemoryTreeNode {
                id: b_id,
                parent_id: branch_parent_id.clone(),
                topic_id: commit.topic_id.trim().to_string(),
                summary: branch.summary.trim().to_string(),
                status: NodeStatus::Unexplored,
                source_session_id: session.session_id.clone(),
                turn_index: b_turn,
                turn_started_at: None,
                kind: Some(b_kind),
                context: b_context,
                detail: None,
                status_reason: None,
                resolved_by_session_id: None,
                todo: Some(MemoryNodeTodo {
                    why_pending: b_why,
                    next_step: b_next,
                    verdict: TodoVerdict::Unverified,
                    reality_note: None,
                    checked_at: None,
                    checked_git_head: None,
                }),
                created_at: now.clone(),
                updated_at: now.clone(),
            });
        }

        commits.push(BatchMemoryCommitItem {
            payload: TopicEvolutionCommitPayload {
                project_slug: batch.project_slug.clone(),
                topic_id: commit.topic_id.trim().to_string(),
                topic_name: non_empty(commit.topic_name),
                topic_description: non_empty(commit.topic_description),
                parent_node_id,
                parent_new_status,
                new_node,
                unexplored_siblings,
            },
            scanned_to_turn: Some(session.window_end_turn),
        });
    }

    let mut node_updates = Vec::with_capacity(draft.node_updates.len());
    for upd in draft.node_updates {
        let new_status = upd
            .new_status
            .parse::<NodeStatus>()
            .map_err(AppError::Validation)?;
        node_updates.push(MemoryNodeStatusPatch {
            project_slug: batch.project_slug.clone(),
            node_id: upd.node_id.trim().to_string(),
            new_status,
            status_reason: non_empty(Some(upd.status_reason)),
            resolved_by_session_id: non_empty(upd.resolved_by_session_id),
        });
    }

    let mut skipped_watermarks = Vec::with_capacity(draft.skipped_sessions.len());
    let mut skipped_records = Vec::with_capacity(draft.skipped_sessions.len());
    for skipped in draft.skipped_sessions {
        let sid = skipped.session_id.trim();
        let session = batch
            .find_session(sid)
            .ok_or_else(|| AppError::Validation(format!("unknown skipped session '{sid}'")))?;
        skipped_watermarks.push(SkippedSessionWatermark {
            project_slug: batch.project_slug.clone(),
            session_id: session.session_id.clone(),
            turn: session.window_end_turn,
        });
        skipped_records.push(BatchSkippedRecord {
            session_id: session.session_id.clone(),
            short_id: session.short_id.clone(),
            title: session.title.clone(),
            reason: skipped.reason.trim().to_string(),
        });
    }

    let outcome = ctx
        .memory()
        .commit_memory_batch_atomic_in(
            BatchMemoryCommitPlan {
                commits,
                node_updates,
                skipped_watermarks,
            },
            &storage,
        )
        .await?;

    Ok(BatchCommitSummary {
        commits_applied: outcome.commits_applied,
        node_updates_applied: outcome.node_updates_applied,
        watermarks_advanced: outcome.watermarks_advanced,
        sync_entries: outcome.sync_entries,
        skipped_records,
    })
}
