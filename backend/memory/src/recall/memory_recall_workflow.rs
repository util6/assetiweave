use crate::model::{
    MemoryRecallContentReference, MemoryRecallSession, MemoryRecallSessionReference,
    MemoryRecallSessionStatus, MemoryRecallStructuredOutput, MemoryRecallTurn,
    MemoryRecallTurnStatus, MemoryRecordKind, MemoryScope,
};
use crate::params::{
    MemoryRecallSessionCreateParams, MemoryRecallSessionGetParams, MemoryRecallTurnCancelParams,
    MemoryRecallTurnSendParams,
};
use asset_core::contracts::{AppError, AppResult};
use chrono::Utc;
use conversations::{ConversationPartKind, ConversationPartRole, ConversationSourceKind};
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

    /// Pure persistence step: creates a queued recall turn and mirrors it to conversations.
    /// Execution lives in `ai_orchestration` (`memory.recall` capability).
    pub async fn prepare_memory_recall_turn(
        &self,
        params: MemoryRecallTurnSendParams,
    ) -> AppResult<(MemoryRecallSession, MemoryRecallTurn)> {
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
            user_text: query,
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

        let updated = self
            .get_memory_recall_session(MemoryRecallSessionGetParams { session_id })
            .await?;
        Ok((updated, turn))
    }

    pub async fn load_memory_recall_turn(
        &self,
        turn_id: &str,
    ) -> AppResult<Option<MemoryRecallTurn>> {
        let mut turn = crate::recall::load_memory_recall_turn_sqlx(self.kernel.pool(), turn_id)
            .await?;
        if let Some(ref mut t) = turn {
            crate::service::hydrate_recall_turn_prompt(self.kernel.pool(), t).await;
        }
        Ok(turn)
    }

    pub async fn mark_memory_recall_turn_running(&self, turn_id: &str) -> AppResult<()> {
        crate::recall::mark_memory_recall_turn_running_sqlx(self.kernel.pool(), turn_id)
            .await
            .map_err(Into::into)
    }

    pub async fn complete_memory_recall_turn(
        &self,
        session_id: &str,
        turn_id: &str,
        output: &MemoryRecallStructuredOutput,
    ) -> AppResult<()> {
        let mut session_after =
            crate::recall::load_memory_recall_session_sqlx(self.kernel.pool(), session_id)
                .await?
                .ok_or_else(|| {
                    AppError::NotFound(format!("Recall session not found: {session_id}"))
                })?;
        crate::service::hydrate_recall_session_prompts(self.kernel.pool(), &mut session_after)
            .await;
        let mut history = session_after.turns.clone();
        let current = history
            .iter_mut()
            .find(|item| item.id == turn_id)
            .ok_or_else(|| AppError::NotFound(format!("Recall turn not found: {turn_id}")))?;
        current.structured_output = Some(output.clone());
        current.status = MemoryRecallTurnStatus::Completed;
        self.persist_recall_conversation(&session_after, &history)
            .await?;
        self.record_recall_usage(turn_id, output).await?;
        crate::recall::complete_memory_recall_turn_sqlx(self.kernel.pool(), turn_id, output)
            .await
            .map_err(Into::into)
    }

    pub async fn fail_memory_recall_turn(
        &self,
        turn_id: &str,
        status: MemoryRecallTurnStatus,
        error: &str,
    ) -> AppResult<()> {
        crate::recall::fail_memory_recall_turn_sqlx(self.kernel.pool(), turn_id, status, error)
            .await
            .map_err(Into::into)
    }

    pub async fn list_memory_recall_turns_for_recovery(
        &self,
    ) -> AppResult<Vec<(String, MemoryRecallTurnStatus)>> {
        crate::recall::list_memory_recall_turns_for_recovery_sqlx(self.kernel.pool())
            .await
            .map_err(Into::into)
    }

    pub async fn retry_memory_recall_turn_durable(&self, turn_id: &str) -> AppResult<bool> {
        crate::recall::retry_memory_recall_turn_sqlx(self.kernel.pool(), turn_id)
            .await
            .map_err(Into::into)
    }

    pub async fn validate_memory_recall_output(
        &self,
        scope: &MemoryScope,
        raw: &str,
    ) -> AppResult<MemoryRecallStructuredOutput> {
        parse_and_validate_recall_output(self, scope, raw).await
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

    pub async fn resolve_recall_assignment(
        &self,
    ) -> AppResult<(agent_contracts::ProviderInstanceId, Option<String>)> {
        let binding = self
            .resolve_ai_binding(agent_contracts::AiBusinessSlot::MemoryRecall)
            .await?;
        Ok((binding.instance_id, binding.model))
    }

    async fn record_recall_usage(
        &self,
        turn_id: &str,
        output: &MemoryRecallStructuredOutput,
    ) -> AppResult<()> {
        if !self.backend_settings()?.is_memory_usage_enabled() {
            return Ok(());
        }
        let used_at = Utc::now().to_rfc3339();
        for reference in &output.session_references {
            crate::storage::memory_usage_repo::record_memory_usage_event_sqlx(
                self.kernel.pool(),
                "recall_session",
                &reference.session_id,
                "recall_turn",
                turn_id,
                &used_at,
            )
            .await?;
        }
        for reference in &output.content_references {
            crate::storage::memory_usage_repo::record_memory_usage_event_sqlx(
                self.kernel.pool(),
                "recall_content",
                &reference.block_id,
                "recall_turn",
                turn_id,
                &used_at,
            )
            .await?;
        }
        Ok(())
    }

    pub async fn persist_recall_conversation(
        &self,
        session: &MemoryRecallSession,
        turns: &[MemoryRecallTurn],
    ) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        let source = conversations::ConversationStream {
            id: RECALL_SOURCE_ID.to_string(),
            adapter_id: RECALL_ADAPTER_ID.to_string(),
            name: "AssetIWeave Recall sessions".to_string(),
            kind: ConversationSourceKind::Custom,
            location: "app://memory-recall".to_string(),
            config_json: Some(r#"{"readOnly":true,"owner":"assetiweave"}"#.to_string()),
            created_at: now.clone(),
            updated_at: now.clone(),
        };
        let normalized_turns = turns
            .iter()
            .map(|turn| {
                let mut parts = vec![conversations::NormalizedConversationPart {
                    role: ConversationPartRole::User,
                    kind: ConversationPartKind::Text,
                    text: Some(turn.user_text.clone()),
                    language: None,
                    command: None,
                    cwd: session.scope.project_path.clone(),
                    status: None,
                    exit_code: None,
                    command_label: None,
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: None,
                }];
                if let Some(output) = turn.structured_output.as_ref() {
                    parts.push(conversations::NormalizedConversationPart {
                        role: ConversationPartRole::Assistant,
                        kind: ConversationPartKind::Text,
                        text: Some(output.answer.clone()),
                        language: None,
                        command: None,
                        cwd: None,
                        status: None,
                        exit_code: None,
                        command_label: None,
                        source_execution_id: None,
                        content_card: Some(conversations::ConversationContentCardDescriptor {
                            schema_version: 1,
                            kind: "answer".to_string(),
                            semantic_role: Some("answer".to_string()),
                            renderer: Some("markdown".to_string()),
                        }),
                        metadata_json: None,
                    });
                }
                conversations::NormalizedConversationTurn {
                    external_id: Some(turn.id.clone()),
                    turn_index: turn.sequence,
                    prompt: turn.user_text.clone(),
                    title: None,
                    started_at: Some(turn.created_at.clone()),
                    ended_at: Some(turn.updated_at.clone()),
                    model: None,
                    parts,
                    ..Default::default()
                }
            })
            .collect::<Vec<_>>();
        let fingerprint = fingerprint_turns(&normalized_turns);
        let normalized = conversations::NormalizedConversationSession {
            external_id: session.id.clone(),
            title: Some("Recall".to_string()),
            project_path: session.scope.project_path.clone(),
            started_at: Some(session.created_at.clone()),
            updated_at: Some(now),
            source_locator: Some(format!("memory-recall://{}", session.id)),
            source_fingerprint: Some(fingerprint),
            execution_origin: Some("internal_memory".to_string()),
            execution_purpose: Some("recall".to_string()),
            user_visible: Some(false),
            turns: normalized_turns,
        };
        conversations::upsert_conversation_stream_sqlx(self.kernel.pool(), &source).await?;
        conversations::import_conversation_sessions_sqlx(
            self.kernel.pool(),
            &source,
            &[normalized],
            false,
        )
        .await
        .map(|_| ())
        .map_err(Into::into)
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
