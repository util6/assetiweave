use crate::model::{
    MemoryRecallContentReference, MemoryRecallSession, MemoryRecallSessionReference,
    MemoryRecallSessionStatus, MemoryRecallTurn, MemoryRecallTurnStatus, MemoryRecordKind,
    MemoryScope,
};
use crate::params::{
    MemoryRecallSessionCreateParams, MemoryRecallSessionGetParams, MemoryRecallTurnCancelParams,
    MemoryRecallTurnSendParams,
};
use asset_core::contracts::{AppError, AppResult};
use chrono::Utc;
use uuid::Uuid;

use crate::service::MemoryService;

pub const RECALL_SOURCE_ID: &str = "assetiweave-memory-recall";
pub const RECALL_ADAPTER_ID: &str = "assetiweave-memory-recall";
pub const MAX_RECALL_QUERY_CHARS: usize = 4_000;
pub const MAX_RECALL_ANSWER_CHARS: usize = 100_000;
pub const MAX_RECALL_REFERENCES: usize = 64;

pub use super::memory_recall_prompt::*;

impl MemoryService {
    pub async fn load_memory_recall_block(
        &self,
        scope: &MemoryScope,
        reference: &MemoryRecallContentReference,
    ) -> AppResult<conversations::ConversationBlockDetail> {
        if !self
            .recall_content_reference_exists_for_scope(scope, reference)
            .await?
        {
            return Err(AppError::Validation(
                "Recall locator is not readable in this session scope".to_string(),
            ));
        }
        let record_kind = match reference.record_kind {
            MemoryRecordKind::Session => conversations::ConversationRecordKind::Session,
            MemoryRecordKind::Web => conversations::ConversationRecordKind::Web,
        };
        let locator = self
            .find_matching_recall_locator(record_kind, reference)
            .await?
            .ok_or_else(|| AppError::NotFound("Recall locator is not readable".to_string()))?;
        Ok(conversations::load_conversation_block_detail_sqlx(
            self.kernel.pool(),
            record_kind,
            &locator.block_id,
        )
        .await?)
    }

    async fn find_matching_recall_locator(
        &self,
        record_kind: conversations::ConversationRecordKind,
        reference: &MemoryRecallContentReference,
    ) -> AppResult<Option<conversations::ConversationBlockLocator>> {
        let normalized_turn_id = crate::model::normalize_legacy_recall_turn_id(&reference.turn_id);
        let normalized_block_id =
            crate::model::normalize_legacy_recall_block_id(&reference.block_id);
        let locators = conversations::list_conversation_block_locators_sqlx(
            self.kernel.pool(),
            record_kind,
            &normalized_turn_id,
        )
        .await?;
        Ok(locators.into_iter().find(|locator| {
            locator.session_id == reference.session_id
                && locator.block_id == normalized_block_id
                && locator.turn_id == normalized_turn_id
                && reference
                    .part_id
                    .as_deref()
                    .is_none_or(|id| locator.part_id.as_deref() == Some(id))
        }))
    }

    pub async fn create_memory_recall_session(
        &self,
        params: MemoryRecallSessionCreateParams,
    ) -> AppResult<MemoryRecallSession> {
        let now = Utc::now().to_rfc3339();
        let (agent_id, model) = self.resolve_recall_assignment().await?;
        let id = Uuid::new_v4().to_string();
        let session = MemoryRecallSession {
            id: id.clone(),
            status: MemoryRecallSessionStatus::Active,
            scope: params.scope,
            execution_context_key: format!("memory-recall:{}", id),
            agent_id: agent_id.to_string(),
            model,
            turn_count: 0,
            active_turn_id: None,
            last_error: None,
            created_at: now.clone(),
            updated_at: now,
            turns: Vec::new(),
        };
        crate::recall::create_memory_recall_session_sqlx(self.kernel.pool(), &session).await?;
        Ok(session)
    }

    pub async fn get_memory_recall_session(
        &self,
        params: MemoryRecallSessionGetParams,
    ) -> AppResult<MemoryRecallSession> {
        let session_id = normalize_recall_id(&params.session_id, "session")?;
        let mut session =
            crate::recall::load_memory_recall_session_sqlx(self.kernel.pool(), &session_id)
                .await?
                .ok_or_else(|| {
                    AppError::NotFound(format!("Recall session not found: {session_id}"))
                })?;
        crate::service::hydrate_recall_session_prompts(self.kernel.pool(), &mut session).await;
        Ok(session)
    }

    pub async fn send_memory_recall_turn(
        &self,
        params: MemoryRecallTurnSendParams,
    ) -> AppResult<MemoryRecallSession> {
        let session_id = normalize_recall_id(&params.session_id, "session")?;
        let query = redact_recall_query(&params.query)?;
        let session = self
            .get_memory_recall_session(MemoryRecallSessionGetParams {
                session_id: session_id.clone(),
            })
            .await?;
        if session.active_turn_id.is_some() {
            return Err(AppError::Conflict(
                "Recall session already has an active turn".to_string(),
            ));
        }
        if session.status != MemoryRecallSessionStatus::Active {
            return Err(AppError::Conflict(format!(
                "Recall session is not active: {}",
                session.status.as_str()
            )));
        }

        let turn_id = Uuid::new_v4().to_string();
        let conversation_session_id = recall_conversation_session_id(&session.id);
        let conversation_turn_id =
            recall_conversation_turn_id(&conversation_session_id, session.turn_count);
        let now = Utc::now().to_rfc3339();
        let turn = MemoryRecallTurn {
            id: turn_id.clone(),
            session_id: session.id.clone(),
            sequence: session.turn_count,
            conversation_session_id,
            conversation_turn_id,
            status: MemoryRecallTurnStatus::Queued,
            user_text: query.clone(),
            structured_output: None,
            last_error: None,
            created_at: now.clone(),
            updated_at: now,
        };
        crate::recall::create_memory_recall_turn_sqlx(self.kernel.pool(), &turn).await?;

        let mut history = session.turns.clone();
        history.push(turn.clone());
        if let Err(error) = self.persist_recall_conversation(&session, &history).await {
            let _ = crate::recall::fail_memory_recall_turn_sqlx(
                self.kernel.pool(),
                &turn.id,
                MemoryRecallTurnStatus::Failed,
                &error.to_string(),
            )
            .await;
            return Err(error);
        }

        self.schedule_memory_recall_turn(&turn.id).await?;
        self.get_memory_recall_session(MemoryRecallSessionGetParams { session_id })
            .await
    }

    pub async fn cancel_memory_recall_turn(
        &self,
        params: MemoryRecallTurnCancelParams,
    ) -> AppResult<MemoryRecallSession> {
        let turn_id = normalize_recall_id(&params.turn_id, "turn")?;
        let mut turn = crate::recall::load_memory_recall_turn_sqlx(self.kernel.pool(), &turn_id)
            .await?
            .ok_or_else(|| AppError::NotFound(format!("Recall turn not found: {turn_id}")))?;
        crate::service::hydrate_recall_turn_prompt(self.kernel.pool(), &mut turn).await;
        let task_id = format!("memory-recall:{turn_id}");
        crate::recall::fail_memory_recall_turn_sqlx(
            self.kernel.pool(),
            &turn.id,
            MemoryRecallTurnStatus::Cancelled,
            "Recall turn cancelled by user",
        )
        .await?;
        let _ = self.kernel.task_runtime().cancel(&task_id);
        self.get_memory_recall_session(MemoryRecallSessionGetParams {
            session_id: turn.session_id,
        })
        .await
    }

    pub async fn recover_memory_recall_turns(&self) -> AppResult<usize> {
        let turns =
            crate::recall::list_memory_recall_turns_for_recovery_sqlx(self.kernel.pool()).await?;
        let mut scheduled = 0;
        for (turn_id, status) in turns {
            if status == MemoryRecallTurnStatus::Running {
                crate::recall::fail_memory_recall_turn_sqlx(
                    self.kernel.pool(),
                    &turn_id,
                    MemoryRecallTurnStatus::ResumeUnavailable,
                    "Recall provider execution was interrupted before restart",
                )
                .await?;
                continue;
            }
            self.schedule_memory_recall_turn(&turn_id).await?;
            scheduled += 1;
        }
        Ok(scheduled)
    }
}

impl MemoryService {
    pub async fn recall_session_reference_exists_for_scope(
        &self,
        scope: &MemoryScope,
        reference: &MemoryRecallSessionReference,
    ) -> AppResult<bool> {
        use conversations::parse_canonical_session_id_parts;
        use conversations::resolve_turn_id_by_key_sqlx;
        use conversations::ConversationRecordKind;

        let Some((ref_sid, _)) = parse_canonical_session_id_parts(&reference.session_id) else {
            return Ok(false);
        };
        let scope_sid: Option<Vec<u8>> = match scope.session_id.as_deref() {
            Some(raw) => match parse_canonical_session_id_parts(raw) {
                Some((head, _)) => Some(head.to_vec()),
                None => return Ok(false),
            },
            None => None,
        };
        let record_kind = match reference.record_kind {
            MemoryRecordKind::Session => ConversationRecordKind::Session,
            MemoryRecordKind::Web => ConversationRecordKind::Web,
        };
        let session_exists = match record_kind {
            ConversationRecordKind::Session => {
                sqlx::query_scalar::<_, i64>(
                    "SELECT EXISTS(SELECT 1 FROM conversation_sessions s WHERE s.session_id=?1 AND s.missing=0 AND s.adapter_id <> 'assetiweave-memory-recall' AND (?2 IS NULL OR s.adapter_id=?2) AND (?3 IS NULL OR s.source_id=?3) AND (?4 IS NULL OR s.project_path=?4) AND (?5 IS NULL OR s.session_id=?5))",
                )
                .bind(ref_sid.as_slice())
                .bind(&scope.app_id)
                .bind(&scope.source_id)
                .bind(&scope.project_path)
                .bind(scope_sid.as_deref())
                .fetch_one(self.kernel.read_pool())
                .await
                .map_err(AppError::external)?
            }
            ConversationRecordKind::Web => {
                sqlx::query_scalar::<_, i64>(
                    "SELECT EXISTS(SELECT 1 FROM web_record_sessions s WHERE s.session_id=?1 AND s.missing=0 AND s.adapter_id <> 'assetiweave-memory-recall' AND (?2 IS NULL OR s.adapter_id=?2) AND (?3 IS NULL OR s.source_id=?3) AND (?4 IS NULL OR s.session_id=?4))",
                )
                .bind(ref_sid.as_slice())
                .bind(&scope.app_id)
                .bind(&scope.source_id)
                .bind(scope_sid.as_deref())
                .fetch_one(self.kernel.read_pool())
                .await
                .map_err(AppError::external)?
            }
        };
        if session_exists == 0 {
            return Ok(false);
        }
        let Some(ref turn_id) = reference.turn_id else {
            return Ok(true);
        };
        let normalized_turn_id = crate::model::normalize_legacy_recall_turn_id(turn_id);
        let found =
            resolve_turn_id_by_key_sqlx(self.kernel.read_pool(), record_kind, &normalized_turn_id)
                .await
                .map_err(AppError::from)?;
        Ok(found.is_some_and(|(sid, _, _)| sid == ref_sid))
    }

    pub async fn recall_content_reference_exists_for_scope(
        &self,
        scope: &MemoryScope,
        reference: &MemoryRecallContentReference,
    ) -> AppResult<bool> {
        use conversations::parse_canonical_session_id_parts;
        use conversations::resolve_turn_id_by_key_sqlx;
        use conversations::ConversationRecordKind;

        let Some((ref_sid, _)) = parse_canonical_session_id_parts(&reference.session_id) else {
            return Ok(false);
        };
        let scope_sid: Option<Vec<u8>> = match scope.session_id.as_deref() {
            Some(raw) => match parse_canonical_session_id_parts(raw) {
                Some((head, _)) => Some(head.to_vec()),
                None => return Ok(false),
            },
            None => None,
        };
        let record_kind = match reference.record_kind {
            MemoryRecordKind::Session => ConversationRecordKind::Session,
            MemoryRecordKind::Web => ConversationRecordKind::Web,
        };
        let normalized_turn_id = crate::model::normalize_legacy_recall_turn_id(&reference.turn_id);
        let Some((turn_sid, _, _)) =
            resolve_turn_id_by_key_sqlx(self.kernel.read_pool(), record_kind, &normalized_turn_id)
                .await
                .map_err(AppError::from)?
        else {
            return Ok(false);
        };
        if turn_sid != ref_sid {
            return Ok(false);
        }
        let session_exists = match record_kind {
            ConversationRecordKind::Session => {
                sqlx::query_scalar::<_, i64>(
                    "SELECT EXISTS(SELECT 1 FROM conversation_sessions s WHERE s.session_id=?1 AND s.missing=0 AND s.adapter_id <> 'assetiweave-memory-recall' AND (?2 IS NULL OR s.adapter_id=?2) AND (?3 IS NULL OR s.source_id=?3) AND (?4 IS NULL OR s.project_path=?4) AND (?5 IS NULL OR s.session_id=?5))",
                )
                .bind(ref_sid.as_slice())
                .bind(&scope.app_id)
                .bind(&scope.source_id)
                .bind(&scope.project_path)
                .bind(scope_sid.as_deref())
                .fetch_one(self.kernel.read_pool())
                .await
                .map_err(AppError::external)?
            }
            ConversationRecordKind::Web => {
                sqlx::query_scalar::<_, i64>(
                    "SELECT EXISTS(SELECT 1 FROM web_record_sessions s WHERE s.session_id=?1 AND s.missing=0 AND s.adapter_id <> 'assetiweave-memory-recall' AND (?2 IS NULL OR s.adapter_id=?2) AND (?3 IS NULL OR s.source_id=?3) AND (?4 IS NULL OR s.session_id=?4))",
                )
                .bind(ref_sid.as_slice())
                .bind(&scope.app_id)
                .bind(&scope.source_id)
                .bind(scope_sid.as_deref())
                .fetch_one(self.kernel.read_pool())
                .await
                .map_err(AppError::external)?
            }
        };
        if session_exists == 0 {
            return Ok(false);
        }
        Ok(self
            .find_matching_recall_locator(record_kind, reference)
            .await?
            .is_some())
    }
}

#[cfg(test)]
#[path = "memory_recall_workflow_tests.rs"]
mod tests;
