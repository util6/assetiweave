use asset_core::contracts::{AppError, AppResult};
use std::collections::HashSet;

use super::state_loader::{
    load_all_project_states, load_all_project_states_readonly, load_project_state,
};
use crate::model::{
    LastSyncNodeAction, LastSyncNodeEntry, LastSyncReceipt, MemoryCommitResult, MemoryTreeNode,
    NodeStatus, ProjectMemoryState, TopicEvolutionCommitPayload,
};
use crate::storage::projection::sync_project_markdown;
use crate::storage::storage::MemoryStorage;
use std::collections::HashMap;

fn find_and_update_node_in_project(
    state: &mut ProjectMemoryState,
    node_id: &str,
    status: NodeStatus,
) -> Option<MemoryTreeNode> {
    for tree in state.topic_trees.values_mut() {
        if let Some(node) = tree.nodes.get_mut(node_id) {
            node.status = status;
            node.updated_at = chrono::Utc::now().to_rfc3339();
            state.updated_at = chrono::Utc::now().to_rfc3339();
            return Some(node.clone());
        }
    }
    None
}

pub(super) fn collect_sync_entries_for_payload(
    state: &ProjectMemoryState,
    payload: &TopicEvolutionCommitPayload,
) -> Vec<LastSyncNodeEntry> {
    let existing_tree = state.topic_trees.get(&payload.topic_id);
    let mut entries = Vec::new();

    if let Some(ref parent_id) = payload.parent_node_id {
        if payload.parent_new_status.is_some() {
            entries.push(LastSyncNodeEntry {
                project_slug: payload.project_slug.clone(),
                topic_id: payload.topic_id.clone(),
                node_id: parent_id.clone(),
                action: LastSyncNodeAction::Updated,
            });
        }
    }

    let new_action = if existing_tree
        .map(|t| t.nodes.contains_key(&payload.new_node.id))
        .unwrap_or(false)
    {
        LastSyncNodeAction::Updated
    } else {
        LastSyncNodeAction::Created
    };
    entries.push(LastSyncNodeEntry {
        project_slug: payload.project_slug.clone(),
        topic_id: payload.topic_id.clone(),
        node_id: payload.new_node.id.clone(),
        action: new_action,
    });

    for sibling in &payload.unexplored_siblings {
        let existing_node = existing_tree.and_then(|t| t.nodes.get(&sibling.id));
        if let Some(existing) = existing_node {
            if existing.status == NodeStatus::Continued
                || existing.status == NodeStatus::Completed
                || existing.status == NodeStatus::Dismissed
            {
                continue;
            }
        }
        let action = if existing_node.is_some() {
            LastSyncNodeAction::Updated
        } else {
            LastSyncNodeAction::Created
        };
        entries.push(LastSyncNodeEntry {
            project_slug: payload.project_slug.clone(),
            topic_id: payload.topic_id.clone(),
            node_id: sibling.id.clone(),
            action,
        });
    }

    entries
}

use crate::service::MemoryService;

pub(crate) fn load_referenced_session_ids_in(
    storage: &MemoryStorage,
) -> AppResult<HashSet<String>> {
    let states = load_all_project_states_readonly(storage)?;
    let mut referenced = HashSet::new();
    for state in states {
        for tree in state.topic_trees.values() {
            for node in tree.nodes.values() {
                let session_id = node.source_session_id.trim();
                if !session_id.is_empty() {
                    referenced.insert(session_id.to_string());
                }
            }
        }
    }
    Ok(referenced)
}

impl MemoryService {
    /// Query SQLite for started_at of a turn, falling back to session started_at or now.
    pub(super) async fn resolve_turn_started_at(
        &self,
        session_id: &str,
        turn_index: u32,
    ) -> String {
        use conversations::parse_session_id_prefix;
        use conversations::query_sessions_by_binary_lookup;
        use conversations::ConversationRecordKind;

        if let Some((lookup, _, _)) = parse_session_id_prefix(session_id) {
            if let Ok(matches) = query_sessions_by_binary_lookup(
                self.kernel.read_pool(),
                ConversationRecordKind::Session,
                &lookup,
                1,
            )
            .await
            {
                if let Some((head, _, _)) = matches.first() {
                    let turn_res: Result<Option<String>, _> = sqlx::query_scalar(
                        "SELECT started_at FROM conversation_turns \
                         WHERE session_id = ?1 AND turn_index = ?2 \
                         AND started_at IS NOT NULL AND started_at != '' LIMIT 1",
                    )
                    .bind(head.as_slice())
                    .bind(turn_index as i64)
                    .fetch_optional(self.kernel.read_pool())
                    .await;
                    if let Ok(Some(ts)) = turn_res {
                        if !ts.trim().is_empty() {
                            return ts;
                        }
                    }

                    let sess_res: Result<Option<String>, _> = sqlx::query_scalar(
                        "SELECT started_at FROM conversation_sessions \
                         WHERE session_id = ?1 AND started_at IS NOT NULL AND started_at != '' LIMIT 1",
                    )
                    .bind(head.as_slice())
                    .fetch_optional(self.kernel.read_pool())
                    .await;
                    if let Ok(Some(ts)) = sess_res {
                        if !ts.trim().is_empty() {
                            return ts;
                        }
                    }
                }
            }
        }

        chrono::Utc::now().to_rfc3339()
    }

    pub(super) async fn resolve_seal_turn(
        &self,
        source_session_id: &str,
        turn_index: u32,
        scanned_to_turn: Option<u32>,
    ) -> u32 {
        if let Some(st) = scanned_to_turn {
            return st;
        }
        let resolved_id = conversations::resolve_conversation_session_id_prefix_sqlx(
            self.kernel.pool(),
            source_session_id,
        )
        .await
        .unwrap_or_else(|_| source_session_id.to_string());

        let db_turn_count: Option<i64> = if let Some((head, _)) =
            conversations::parse_canonical_session_id_parts(&resolved_id)
        {
            sqlx::query_scalar("SELECT turn_count FROM conversation_sessions WHERE session_id = ?1")
                .bind(head.as_slice())
                .fetch_optional(self.kernel.read_pool())
                .await
                .ok()
                .flatten()
        } else {
            None
        };

        let count = db_turn_count
            .filter(|&c| c > 0)
            .map(|c| c as u32)
            .unwrap_or(turn_index);
        count.max(turn_index)
    }

    /// Commit an evolution turn to a project's memory topic tree and atomically project to Markdown in specified storage.
    pub async fn commit_memory_topic_evolution_to(
        &self,
        payload: TopicEvolutionCommitPayload,
        storage: &MemoryStorage,
    ) -> AppResult<MemoryCommitResult> {
        self.commit_memory_topic_evolution_with_scanned_to_turn_to(payload, None, storage)
            .await
    }

    /// Commit an evolution turn and seal watermark to specified scanned turn (or defaults to session turn count).
    pub async fn commit_memory_topic_evolution_with_scanned_to_turn_to(
        &self,
        payload: TopicEvolutionCommitPayload,
        scanned_to_turn: Option<u32>,
        storage: &MemoryStorage,
    ) -> AppResult<MemoryCommitResult> {
        let mut payload = payload;

        // Auto-fill turn_started_at if None
        if payload.new_node.turn_started_at.is_none() {
            let ts = self
                .resolve_turn_started_at(
                    &payload.new_node.source_session_id,
                    payload.new_node.turn_index,
                )
                .await;
            payload.new_node.turn_started_at = Some(ts);
        }

        for sib in &mut payload.unexplored_siblings {
            if sib.turn_started_at.is_none() {
                let ts = self
                    .resolve_turn_started_at(&sib.source_session_id, sib.turn_index)
                    .await;
                sib.turn_started_at = Some(ts);
            }
        }

        let slug = payload.project_slug.clone();
        let source_session_id = payload.new_node.source_session_id.clone();
        let turn_index = payload.new_node.turn_index;

        // 1. Read existing project state (legacy slugs merged), or initialize new
        let mut project_state =
            load_project_state(storage, &slug)?.unwrap_or_else(|| ProjectMemoryState::new(&slug));

        // Snapshot node actions for `.state/last_sync.json` before applying evolution
        let sync_entries = collect_sync_entries_for_payload(&project_state, &payload);

        // 2. Apply evolution to domain model
        let result = project_state
            .apply_evolution(payload)
            .map_err(AppError::Validation)?;

        // 3. Atomically write project state JSON
        storage
            .write_project_state_atomic(&slug, &project_state)
            .map_err(AppError::from)?;

        // 4. One-way Markdown projection for project
        sync_project_markdown(storage, &project_state).map_err(AppError::from)?;

        // 5. Atomically write lightweight sync receipt `.state/last_sync.json`
        //    (no longer writes `.state/recent.json` or `recent/latest.md`)
        let receipt = LastSyncReceipt::new(result.updated_at.clone(), 1, 1, sync_entries);
        storage
            .write_last_sync_atomic(&receipt)
            .map_err(AppError::from)?;

        // 6. Atomically seal watermark in watermarks.json
        let seal_turn = self
            .resolve_seal_turn(&source_session_id, turn_index, scanned_to_turn)
            .await;

        let mut ledger = storage
            .load_or_migrate_watermarks()
            .map_err(AppError::from)?;
        ledger.set_watermark(&source_session_id, seal_turn, Some(slug.clone()), true);
        storage
            .write_watermarks_atomic(&ledger)
            .map_err(AppError::from)?;

        Ok(result)
    }

    /// Commit an evolution turn to a project's memory topic tree and atomically project to Markdown.
    pub async fn commit_memory_topic_evolution(
        &self,
        payload: TopicEvolutionCommitPayload,
    ) -> AppResult<MemoryCommitResult> {
        let storage = self.memory_storage();
        self.commit_memory_topic_evolution_to(payload, &storage)
            .await
    }

    /// Commit an evolution turn with explicit scanned_to_turn watermark sealing.
    pub async fn commit_memory_topic_evolution_with_scanned_to_turn(
        &self,
        payload: TopicEvolutionCommitPayload,
        scanned_to_turn: Option<u32>,
    ) -> AppResult<MemoryCommitResult> {
        let storage = self.memory_storage();
        self.commit_memory_topic_evolution_with_scanned_to_turn_to(
            payload,
            scanned_to_turn,
            &storage,
        )
        .await
    }

    /// Update status of a memory node and trigger projections in specified storage.
    pub async fn update_memory_node_status_in(
        &self,
        node_id: &str,
        status: NodeStatus,
        project_slug: Option<&str>,
        _window: Option<&str>,
        storage: &MemoryStorage,
    ) -> AppResult<MemoryTreeNode> {
        if status == NodeStatus::Continued {
            return Err(AppError::Validation(
                "node status 'continued' is deprecated and cannot be set; only unexplored, completed, and dismissed are allowed".to_string(),
            ));
        }

        let (mut project_state, slug) = if let Some(raw_slug) = project_slug {
            let slug = if raw_slug.contains('/') || raw_slug.contains('\\') {
                crate::model::slug::project_path_to_slug(raw_slug)
            } else {
                raw_slug.to_string()
            };
            let state = load_project_state(storage, &slug)?
                .ok_or_else(|| AppError::NotFound(format!("Project not found: {}", slug)))?;
            (state, slug)
        } else {
            let projects = load_all_project_states(storage)?;
            let mut found_match = None;
            for state in projects {
                if state
                    .topic_trees
                    .values()
                    .any(|t| t.nodes.contains_key(node_id))
                {
                    found_match = Some((state.clone(), state.project_slug.clone()));
                    break;
                }
            }
            found_match.ok_or_else(|| {
                AppError::NotFound(format!(
                    "Memory node not found across projects: {}",
                    node_id
                ))
            })?
        };

        let updated_node = find_and_update_node_in_project(&mut project_state, node_id, status)
            .ok_or_else(|| {
                AppError::NotFound(format!("Node {} not found in project {}", node_id, slug))
            })?;

        storage
            .write_project_state_atomic(&slug, &project_state)
            .map_err(AppError::from)?;
        sync_project_markdown(storage, &project_state).map_err(AppError::from)?;

        Ok(updated_node)
    }

    /// Update status of a memory node and trigger projections.
    pub async fn update_memory_node_status(
        &self,
        node_id: &str,
        status: NodeStatus,
        project_slug: Option<&str>,
        window: Option<&str>,
    ) -> AppResult<MemoryTreeNode> {
        let storage = self.memory_storage();
        self.update_memory_node_status_in(node_id, status, project_slug, window, &storage)
            .await
    }

    /// Advance a session's watermark without modifying the topic tree in specified storage.
    pub async fn advance_memory_session_watermark_in(
        &self,
        project_slug: &str,
        session_id: &str,
        turn: u32,
        storage: &MemoryStorage,
    ) -> AppResult<()> {
        let mut ledger = storage
            .load_or_migrate_watermarks()
            .map_err(AppError::from)?;
        ledger.set_watermark(session_id, turn, Some(project_slug.to_string()), false);
        storage
            .write_watermarks_atomic(&ledger)
            .map_err(AppError::from)?;
        Ok(())
    }

    /// Advance a session's watermark without modifying the topic tree.
    pub async fn advance_memory_session_watermark(
        &self,
        project_slug: &str,
        session_id: &str,
        turn: u32,
    ) -> AppResult<()> {
        let storage = self.memory_storage();
        self.advance_memory_session_watermark_in(project_slug, session_id, turn, &storage)
            .await
    }

    /// Check if a session has an existing watermark recorded for a project in specified storage.
    pub async fn check_memory_session_watermark_in(
        &self,
        _project_slug: &str,
        session_id: &str,
        storage: &MemoryStorage,
    ) -> AppResult<Option<u32>> {
        let ledger = storage
            .load_or_migrate_watermarks()
            .map_err(AppError::from)?;
        Ok(ledger.get_watermark(session_id))
    }

    /// Check if a session has an existing watermark recorded for a project.
    pub async fn check_memory_session_watermark(
        &self,
        project_slug: &str,
        session_id: &str,
    ) -> AppResult<Option<u32>> {
        let storage = self.memory_storage();
        self.check_memory_session_watermark_in(project_slug, session_id, &storage)
            .await
    }

    /// 重置全局或指定项目的会话水位账本游标（不修改任何主题树）。
    pub async fn reset_memory_watermarks_in(
        &self,
        project_slug: Option<&str>,
        storage: &MemoryStorage,
    ) -> AppResult<()> {
        let mut ledger = storage
            .load_or_migrate_watermarks()
            .map_err(AppError::from)?;
        if let Some(slug) = project_slug {
            ledger.reset_project(slug);
        } else {
            ledger.reset_all();
        }
        storage
            .write_watermarks_atomic(&ledger)
            .map_err(AppError::from)?;
        Ok(())
    }

    /// 重置全局或指定项目的会话水位账本游标。
    pub async fn reset_memory_watermarks(&self, project_slug: Option<&str>) -> AppResult<()> {
        let storage = self.memory_storage();
        self.reset_memory_watermarks_in(project_slug, &storage)
            .await
    }

    /// Get strong-typed project memory state from specified storage.
    pub async fn get_project_memory_state_in(
        &self,
        project_slug: &str,
        storage: &MemoryStorage,
    ) -> AppResult<Option<ProjectMemoryState>> {
        load_project_state(storage, project_slug)
    }

    /// Get strong-typed project memory state.
    pub async fn get_project_memory_state(
        &self,
        project_slug: &str,
    ) -> AppResult<Option<ProjectMemoryState>> {
        let storage = self.memory_storage();
        self.get_project_memory_state_in(project_slug, &storage)
            .await
    }

    /// 全局水位账本的会话水位索引（完整 `session_id` → 已处理轮次，兼容历史 8 位短 ID 键）。
    ///
    /// 供会话列表、CLI 视图与「未处理会话发现」批量判定使用：
    /// O(1) 仅读取单文件 `.state/watermarks.json`，不再全量扫描与反序列化各项目状态文件。
    pub async fn memory_session_watermark_index(&self) -> AppResult<HashMap<String, u32>> {
        let storage = self.memory_storage();
        self.memory_session_watermark_index_in(&storage).await
    }

    pub async fn memory_session_watermark_index_in(
        &self,
        storage: &MemoryStorage,
    ) -> AppResult<HashMap<String, u32>> {
        let ledger = storage
            .load_or_migrate_watermarks()
            .map_err(AppError::from)?;
        Ok(ledger.to_turn_index())
    }

    /// 项目记忆主题树锚点引用到的会话标识集合（一次装载全部项目状态）。
    ///
    /// 判据是 `MemoryTreeNode.source_session_id`：只要任一项目主题树节点把它
    /// 作为来源，该会话就被记忆引用。清理候选盘点用这份集合做保护标记，
    /// 绝不让业务模块直接扫文件系统或逐条会话回查。
    ///
    /// 本函数**只读**：使用纯读装载在内存中合并历史 slug，不写记忆 `.json`、
    /// 不写 Markdown 投影、不删除任何文件。合并视图仍能看到被吸收历史文件里的锚点。
    pub async fn memory_session_reference_index(&self) -> AppResult<HashSet<String>> {
        let storage = self.memory_storage();
        self.memory_session_reference_index_in(&storage).await
    }

    pub async fn memory_session_reference_index_in(
        &self,
        storage: &MemoryStorage,
    ) -> AppResult<HashSet<String>> {
        load_referenced_session_ids_in(storage)
    }

    /// 原子写入 `.state/last_sync.json` 轻量同步回执（用于批量提交收口）。
    pub async fn record_memory_last_sync_in(
        &self,
        receipt: &LastSyncReceipt,
        storage: &MemoryStorage,
    ) -> AppResult<()> {
        storage
            .write_last_sync_atomic(receipt)
            .map_err(AppError::from)?;
        Ok(())
    }

    /// 原子写入 `.state/last_sync.json` 轻量同步回执。
    pub async fn record_memory_last_sync(&self, receipt: &LastSyncReceipt) -> AppResult<()> {
        let storage = self.memory_storage();
        self.record_memory_last_sync_in(receipt, &storage).await
    }

    /// 读取 `.state/last_sync.json` 轻量同步回执。
    pub async fn get_memory_last_sync(&self) -> AppResult<Option<LastSyncReceipt>> {
        let storage = self.memory_storage();
        storage.read_last_sync().map_err(AppError::from)
    }
}

#[async_trait::async_trait]
impl asset_core::contracts::ports::MemoryReferencePort for MemoryService {
    async fn referenced_session_ids(
        &self,
    ) -> Result<HashSet<String>, asset_core::contracts::AppErrorView> {
        self.memory_session_reference_index()
            .await
            .map_err(|error| error.view())
    }
}

#[cfg(test)]
#[path = "state_service_tests.rs"]
mod tests;
