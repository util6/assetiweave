use anyhow::{Context, Result};
use asset_service::memory::{
    LastSyncReceipt, MemoryCommitResult, MemoryRecentQueryParams, MemoryTreeNode, NodeStatus,
    RecentMemoryStatus, TopicEvolutionCommitPayload,
};
use asset_service::AppService;
use serde_json::Value;

pub struct MemoryOperations<'a> {
    app_service: &'a AppService,
}

impl<'a> MemoryOperations<'a> {
    pub fn new(app_service: &'a AppService) -> Self {
        Self { app_service }
    }

    pub async fn get_recent_snapshot(&self, params: MemoryRecentQueryParams) -> Result<Value> {
        let (view, md) = self
            .app_service
            .memory()
            .query_recent_memory_markdown_and_snapshot(params)
            .await
            .context("failed to query recent memory snapshot")?;
        let exists = view.status == RecentMemoryStatus::Ready && !md.trim().is_empty();
        let mut val = serde_json::to_value(&view)?;
        if let Some(obj) = val.as_object_mut() {
            obj.insert("exists".to_string(), Value::Bool(exists));
            obj.insert("content".to_string(), Value::String(md));
        }
        Ok(val)
    }

    pub async fn get_project(&self, project_path: String) -> Result<Value> {
        let view = self
            .app_service
            .memory()
            .get_project_memory_markdown_view(&project_path)
            .await
            .context("failed to get project memory markdown")?;
        Ok(serde_json::to_value(view)?)
    }

    pub async fn get_state(&self, project: Option<String>) -> Result<Value> {
        if let Some(raw_slug) = project {
            let slug = if raw_slug.contains('/') || raw_slug.contains('\\') {
                asset_service::memory::project_path_to_slug(&raw_slug)
            } else {
                raw_slug
            };
            let state = self
                .app_service
                .memory()
                .get_project_memory_state(&slug)
                .await
                .context("failed to get project memory state")?;
            Ok(serde_json::to_value(state)?)
        } else {
            let state = self
                .app_service
                .memory()
                .query_recent_memory_state(MemoryRecentQueryParams::default())
                .await
                .context("failed to get recent memory state")?;
            Ok(serde_json::to_value(state)?)
        }
    }

    pub async fn commit_evolution(
        &self,
        payload: TopicEvolutionCommitPayload,
        scanned_to_turn: Option<u32>,
    ) -> Result<MemoryCommitResult> {
        let result = self
            .app_service
            .memory()
            .commit_memory_topic_evolution_with_scanned_to_turn(payload, scanned_to_turn)
            .await
            .context("failed to commit memory topic evolution")?;
        Ok(result)
    }

    pub async fn update_node_status(
        &self,
        node_id: &str,
        status: NodeStatus,
        project_slug: Option<&str>,
    ) -> Result<MemoryTreeNode> {
        let node = self
            .app_service
            .memory()
            .update_memory_node_status(node_id, status, project_slug, None)
            .await
            .context("failed to update memory node status")?;
        Ok(node)
    }

    pub async fn record_last_sync(&self, receipt: &LastSyncReceipt) -> Result<()> {
        self.app_service
            .memory()
            .record_memory_last_sync(receipt)
            .await
            .context("failed to record memory last sync receipt")?;
        Ok(())
    }

    pub async fn resolve_session_id(&self, session_id: &str) -> String {
        let trimmed = session_id.trim();
        if trimmed.len() == 36 && trimmed.contains('-') {
            return trimmed.to_string();
        }
        let params =
            asset_service::conversations::ConversationOutlineParams::new(trimmed.to_string());
        if let Ok(outline) = self
            .app_service
            .conversations()
            .get_conversation_outline(params)
            .await
        {
            match outline {
                asset_service::conversations::ConversationOutline::Session(s) => {
                    return s.session_id
                }
                asset_service::conversations::ConversationOutline::Turn(t) => return t.session_id,
                _ => {}
            }
        }
        trimmed.to_string()
    }

    pub async fn check_watermark(&self, project: &str, session_id: &str) -> Result<Value> {
        let turn = self
            .app_service
            .memory()
            .check_memory_session_watermark(project, session_id)
            .await
            .context("failed to check memory session watermark")?;
        Ok(serde_json::json!({
            "project_slug": project,
            "session_id": session_id,
            "watermark": turn,
            "has_watermark": turn.is_some(),
        }))
    }

    pub async fn advance_watermark(
        &self,
        project: &str,
        session_id: &str,
        turn: u32,
    ) -> Result<Value> {
        self.app_service
            .memory()
            .advance_memory_session_watermark(project, session_id, turn)
            .await
            .context("failed to advance memory session watermark")?;
        Ok(serde_json::json!({
            "project_slug": project,
            "session_id": session_id,
            "advanced_to_turn": turn,
            "success": true,
        }))
    }

    pub async fn reset_watermarks(&self, project: Option<&str>) -> Result<Value> {
        self.app_service
            .memory()
            .reset_memory_watermarks(project)
            .await
            .context("failed to reset memory watermarks")?;
        Ok(serde_json::json!({
            "project_slug": project,
            "reset": true,
            "success": true,
        }))
    }

    pub async fn reset_session_watermark(&self, session_id: &str) -> Result<Value> {
        let resolved = self.resolve_session_id(session_id).await;
        let removed = self
            .app_service
            .memory()
            .reset_memory_session_watermark(&resolved)
            .await
            .context("failed to reset memory session watermark")?;
        Ok(serde_json::json!({
            "session_id": resolved,
            "removed": removed,
            "reset": true,
            "success": true,
        }))
    }
}
