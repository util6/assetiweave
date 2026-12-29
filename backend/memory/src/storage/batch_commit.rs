use std::collections::{BTreeMap, BTreeSet};

use asset_core::contracts::{AppError, AppResult};

use super::projection::sync_project_markdown;
use super::state_service::collect_sync_entries_for_payload;
use super::storage::MemoryStorage;
use crate::model::{
    project_path_to_slug, remove_session_watermark_keys, BatchMemoryCommitOutcome,
    BatchMemoryCommitPlan, LastSyncNodeAction, LastSyncNodeEntry, ProjectMemoryState,
    WatermarksLedger,
};
use crate::service::MemoryService;

fn normalize_project_slug(raw: &str) -> String {
    if raw.contains('/') || raw.contains('\\') {
        project_path_to_slug(raw)
    } else {
        raw.to_string()
    }
}

/// Load the watermarks ledger strictly read-only (builds migrated snapshot in memory if file is absent).
fn load_watermarks_readonly(storage: &MemoryStorage) -> AppResult<WatermarksLedger> {
    if let Some(ledger) = storage.read_watermarks_raw().map_err(AppError::from)? {
        return Ok(ledger);
    }
    let mut ledger = WatermarksLedger::new();
    for slug in storage.list_project_slugs().map_err(AppError::from)? {
        if let Ok(Some(project_state)) = storage.read_project_state(&slug) {
            for (session_id, watermark) in project_state.session_watermarks {
                ledger.set_watermark(
                    &session_id,
                    watermark,
                    Some(project_state.project_slug.clone()),
                    true,
                );
            }
        }
    }
    Ok(ledger)
}

fn load_project_readonly_cached(
    storage: &MemoryStorage,
    slug: &str,
    states: &mut BTreeMap<String, ProjectMemoryState>,
    absorbed_legacy: &mut BTreeMap<String, Vec<String>>,
    create_if_missing: bool,
) -> AppResult<bool> {
    if states.contains_key(slug) {
        return Ok(true);
    }
    let (loaded, absorbed) = storage
        .read_project_state_merged_readonly(slug)
        .map_err(AppError::from)?;
    let Some(state) = loaded else {
        if create_if_missing {
            states.insert(slug.to_string(), ProjectMemoryState::new(slug));
            return Ok(true);
        }
        return Ok(false);
    };
    if !absorbed.is_empty() {
        absorbed_legacy.insert(slug.to_string(), absorbed);
    }
    states.insert(slug.to_string(), state);
    Ok(true)
}

impl MemoryService {
    /// Validate and apply a batch of topic evolutions, node status patches, and skipped watermarks
    /// completely in memory before atomically persisting touched files.
    ///
    /// - If any commit or node update fails validation, zero files are written and zero watermarks advance.
    /// - Does NOT overwrite `.state/last_sync.json`; callers aggregate run-level sync entries via `record_memory_last_sync_in`.
    pub async fn commit_memory_batch_atomic_in(
        &self,
        mut plan: BatchMemoryCommitPlan,
        storage: &MemoryStorage,
    ) -> AppResult<BatchMemoryCommitOutcome> {
        // 1. Pre-fill turn_started_at on all commit items (read-only DB lookups).
        for item in &mut plan.commits {
            item.payload.project_slug = normalize_project_slug(&item.payload.project_slug);
            if item.payload.new_node.turn_started_at.is_none() {
                let ts = self
                    .resolve_turn_started_at(
                        &item.payload.new_node.source_session_id,
                        item.payload.new_node.turn_index,
                    )
                    .await;
                item.payload.new_node.turn_started_at = Some(ts);
            }
            for sib in &mut item.payload.unexplored_siblings {
                if sib.turn_started_at.is_none() {
                    let ts = self
                        .resolve_turn_started_at(&sib.source_session_id, sib.turn_index)
                        .await;
                    sib.turn_started_at = Some(ts);
                }
            }
        }

        let mut project_states: BTreeMap<String, ProjectMemoryState> = BTreeMap::new();
        let mut absorbed_legacy: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut touched_projects: BTreeSet<String> = BTreeSet::new();
        let mut ledger = load_watermarks_readonly(storage)?;
        let mut sync_entries: Vec<LastSyncNodeEntry> = Vec::new();
        let mut commits_applied = 0usize;
        let mut node_updates_applied = 0usize;
        let mut watermarks_advanced = 0usize;

        // 2. Apply all topic evolution commits purely in memory.
        for item in plan.commits {
            let slug = item.payload.project_slug.clone();
            let source_session_id = item.payload.new_node.source_session_id.clone();
            let turn_index = item.payload.new_node.turn_index;
            let seal_turn = self
                .resolve_seal_turn(&source_session_id, turn_index, item.scanned_to_turn)
                .await;

            load_project_readonly_cached(
                storage,
                &slug,
                &mut project_states,
                &mut absorbed_legacy,
                true,
            )?;
            let state = project_states
                .get_mut(&slug)
                .expect("project state inserted above");

            let item_entries = collect_sync_entries_for_payload(state, &item.payload);
            state
                .apply_evolution(item.payload)
                .map_err(AppError::Validation)?;

            ledger.set_watermark(&source_session_id, seal_turn, Some(slug.clone()), true);
            sync_entries.extend(item_entries);
            touched_projects.insert(slug);
            commits_applied += 1;
            watermarks_advanced += 1;
        }

        // 3. Apply all independent node status patches purely in memory.
        let now = chrono::Utc::now().to_rfc3339();
        for patch in plan.node_updates {
            if !patch.new_status.is_assignable() {
                return Err(AppError::Validation(
                    "node status 'continued' is deprecated and cannot be set; only unexplored, completed, and dismissed are allowed".to_string(),
                ));
            }
            let slug = normalize_project_slug(&patch.project_slug);
            let exists = load_project_readonly_cached(
                storage,
                &slug,
                &mut project_states,
                &mut absorbed_legacy,
                false,
            )?;
            if !exists {
                return Err(AppError::NotFound(format!("Project not found: {slug}")));
            }
            let state = project_states
                .get_mut(&slug)
                .expect("project state exists when exists == true");

            let mut updated_topic_id: Option<String> = None;
            for (topic_id, tree) in &mut state.topic_trees {
                if let Some(node) = tree.nodes.get_mut(&patch.node_id) {
                    node.status = patch.new_status;
                    if let Some(reason) = patch.status_reason.as_deref() {
                        let trimmed = reason.trim();
                        node.status_reason = (!trimmed.is_empty()).then(|| trimmed.to_string());
                    }
                    if let Some(resolved_by) = patch.resolved_by_session_id.as_deref() {
                        let trimmed = resolved_by.trim();
                        node.resolved_by_session_id =
                            (!trimmed.is_empty()).then(|| trimmed.to_string());
                    }
                    node.updated_at = now.clone();
                    state.updated_at = now.clone();
                    updated_topic_id = Some(topic_id.clone());
                    break;
                }
            }

            let topic_id = updated_topic_id.ok_or_else(|| {
                AppError::NotFound(format!(
                    "Node {} not found in project {}",
                    patch.node_id, slug
                ))
            })?;
            sync_entries.push(LastSyncNodeEntry {
                project_slug: slug.clone(),
                topic_id,
                node_id: patch.node_id,
                action: LastSyncNodeAction::Updated,
            });
            touched_projects.insert(slug);
            node_updates_applied += 1;
        }

        // 4. Advance skipped-session watermarks purely in memory (`has_signal = false`).
        for skipped in plan.skipped_watermarks {
            let slug = normalize_project_slug(&skipped.project_slug);
            ledger.set_watermark(&skipped.session_id, skipped.turn, Some(slug), false);
            watermarks_advanced += 1;
        }

        // 5. Commit phase: all validations succeeded; persist touched project files, Markdown, and watermarks.
        for slug in &touched_projects {
            let state = project_states
                .get(slug)
                .expect("touched project must exist in map");
            storage
                .write_project_state_atomic(slug, state)
                .map_err(AppError::from)?;
            sync_project_markdown(storage, state).map_err(AppError::from)?;
        }

        if watermarks_advanced > 0 {
            storage
                .write_watermarks_atomic(&ledger)
                .map_err(AppError::from)?;
        }

        // Only remove absorbed legacy files after project states, Markdown, and watermarks are durable.
        for slug in &touched_projects {
            if let Some(legacy_slugs) = absorbed_legacy.get(slug) {
                for legacy_slug in legacy_slugs {
                    std::fs::remove_file(storage.state_project_file(legacy_slug)).ok();
                    std::fs::remove_file(storage.projects_dir().join(format!("{legacy_slug}.md")))
                        .ok();
                }
            }
        }

        Ok(BatchMemoryCommitOutcome {
            commits_applied,
            node_updates_applied,
            watermarks_advanced,
            sync_entries,
            touched_projects: touched_projects.into_iter().collect(),
        })
    }

    pub async fn commit_memory_batch_atomic(
        &self,
        plan: BatchMemoryCommitPlan,
    ) -> AppResult<BatchMemoryCommitOutcome> {
        let storage = self.memory_storage();
        self.commit_memory_batch_atomic_in(plan, &storage).await
    }

    /// Reset a single session's watermark in both `.state/watermarks.json` and any project's
    /// `session_watermarks` map so stale per-project watermarks cannot flow back on migration/reload.
    pub async fn reset_memory_session_watermark_in(
        &self,
        session_id: &str,
        storage: &MemoryStorage,
    ) -> AppResult<bool> {
        let trimmed = session_id.trim();
        if trimmed.is_empty() {
            return Ok(false);
        }

        let mut ledger = storage
            .load_or_migrate_watermarks()
            .map_err(AppError::from)?;
        let mut removed = ledger.reset_session(trimmed);
        if removed {
            storage
                .write_watermarks_atomic(&ledger)
                .map_err(AppError::from)?;
        }

        let now = chrono::Utc::now().to_rfc3339();
        for slug in storage.list_project_slugs().map_err(AppError::from)? {
            let Some(mut state) = storage.read_project_state(&slug).map_err(AppError::from)? else {
                continue;
            };
            if remove_session_watermark_keys(&mut state.session_watermarks, trimmed) {
                state.updated_at = now.clone();
                storage
                    .write_project_state_atomic(&slug, &state)
                    .map_err(AppError::from)?;
                removed = true;
            }
        }

        Ok(removed)
    }

    pub async fn reset_memory_session_watermark(&self, session_id: &str) -> AppResult<bool> {
        let storage = self.memory_storage();
        self.reset_memory_session_watermark_in(session_id, &storage)
            .await
    }
}

#[cfg(test)]
#[path = "batch_commit_tests.rs"]
mod tests;
