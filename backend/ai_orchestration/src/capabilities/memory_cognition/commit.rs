//! Atomic per-batch commit and watermark advancement after deterministic verification passes.

use asset_core::contracts::{AppError, AppResult};
use memory::{MemoryTreeNode, NodeStatus, TopicEvolutionCommitPayload};

use super::prepare::PlannedBatch;
use super::verify::BatchOutputDraft;
use crate::engine::CapabilityExecContext;

pub(super) struct BatchCommitCounts {
    pub(super) commits_applied: usize,
    pub(super) watermarks_advanced: usize,
}

pub(super) async fn commit_verified_batch(
    ctx: &CapabilityExecContext,
    batch: &PlannedBatch,
    draft: BatchOutputDraft,
) -> AppResult<BatchCommitCounts> {
    let storage = ctx.memory().memory_storage();
    let now = chrono::Utc::now().to_rfc3339();
    let mut commits_applied = 0usize;
    let mut watermarks_advanced = 0usize;

    for commit in draft.commits {
        let sid = commit.session_id.trim();
        let session = batch
            .find_session(sid)
            .ok_or_else(|| AppError::Validation(format!("unknown batch session '{sid}'")))?;
        let turn_index = commit.turn_index.unwrap_or(1).max(1);
        let status = commit
            .status
            .parse::<NodeStatus>()
            .map_err(AppError::Validation)?;
        let parent_new_status = match commit.parent_new_status.as_deref() {
            Some(raw) => Some(raw.parse::<NodeStatus>().map_err(AppError::Validation)?),
            None => None,
        };

        let node_id = MemoryTreeNode::format_id(&session.short_id, turn_index, None);
        let new_node = MemoryTreeNode {
            id: node_id,
            parent_id: commit.parent_node_id.clone(),
            topic_id: commit.topic_id.trim().to_string(),
            summary: commit.summary.trim().to_string(),
            status,
            source_session_id: session.session_id.clone(),
            turn_index,
            turn_started_at: None,
            kind: None,
            context: None,
            detail: None,
            status_reason: None,
            resolved_by_session_id: None,
            todo: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        };

        let unexplored_siblings = commit
            .unexplored_branches
            .into_iter()
            .filter(|b| !b.summary.trim().is_empty())
            .enumerate()
            .map(|(idx, branch)| {
                let b_turn = branch.turn_index.unwrap_or(turn_index).max(1);
                MemoryTreeNode {
                    id: MemoryTreeNode::format_id(
                        &session.short_id,
                        b_turn,
                        Some((idx + 1) as u32),
                    ),
                    parent_id: Some(new_node.id.clone()),
                    topic_id: commit.topic_id.trim().to_string(),
                    summary: branch.summary.trim().to_string(),
                    status: NodeStatus::Unexplored,
                    source_session_id: session.session_id.clone(),
                    turn_index: b_turn,
                    turn_started_at: None,
                    kind: None,
                    context: None,
                    detail: None,
                    status_reason: None,
                    resolved_by_session_id: None,
                    todo: None,
                    created_at: now.clone(),
                    updated_at: now.clone(),
                }
            })
            .collect();

        let payload = TopicEvolutionCommitPayload {
            project_slug: batch.project_slug.clone(),
            topic_id: commit.topic_id.trim().to_string(),
            topic_name: commit.topic_name,
            topic_description: None,
            parent_node_id: commit.parent_node_id,
            parent_new_status,
            new_node,
            unexplored_siblings,
        };
        ctx.memory()
            .commit_memory_topic_evolution_with_scanned_to_turn_to(
                payload,
                Some(session.turn_count),
                &storage,
            )
            .await?;
        commits_applied += 1;
        watermarks_advanced += 1;
    }

    for skipped in draft.skipped_sessions {
        let sid = skipped.session_id.trim();
        let session = batch
            .find_session(sid)
            .ok_or_else(|| AppError::Validation(format!("unknown skipped session '{sid}'")))?;
        ctx.memory()
            .advance_memory_session_watermark_in(
                &batch.project_slug,
                &session.session_id,
                session.turn_count,
                &storage,
            )
            .await?;
        watermarks_advanced += 1;
    }

    Ok(BatchCommitCounts {
        commits_applied,
        watermarks_advanced,
    })
}
