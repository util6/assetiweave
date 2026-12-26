use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::model::id::{
    derive_turn_id, split_session_id_for_storage, SessionIdBytes, SessionIdTail,
};
use crate::model::triad::{split_normalized_turn, TurnProcess};
use crate::model::turn_doc::{compute_turn_metrics, StoredTurnPart, TurnDocV1};
use crate::model::{
    ConversationPart, ConversationRecordKind, ConversationSession, ConversationStream,
    NormalizedConversationPart, NormalizedConversationSession, NormalizedSkillMention,
};
use crate::pricing::usage::TurnUsage;
use crate::storage::conversation_repo::common::{
    conversation_session_from_normalized, derive_session_last_cwd, stable_id,
};
use crate::storage::conversation_repo::*;
use crate::storage::snapshot::{
    fold_part_attrs_paths, fold_turn_process_paths, load_existing_session_snapshot_sqlx_tx,
    prepare_session_snapshot, replace_session_snapshot_sqlx_tx, restore_turn_parts,
    ExistingTurnSnapshot, PreparedTurn,
};
use crate::storage::three_tier::{
    build_session_canonical_id, extract_part_index_entries, turn_write::compute_turn_content_hash,
    update_reprojected_turn_doc_tx, ThreeTierTables,
};
use asset_core::db::{StoreError, StoreResult};
use asset_core::events::DomainEvent;
use chrono::Utc;
use sqlx::{Row, SqlitePool};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReprojectStoredTurnPayload {
    pub id: String,
    pub turn_index: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_kind: Option<String>,
    pub prompt: String,
    pub response: Option<String>,
    pub parts: Vec<ConversationPart>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skill_mentions: Vec<NormalizedSkillMention>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReprojectStoredSessionPayload {
    pub id: String,
    pub adapter_id: String,
    pub workspace_path: Option<String>,
    pub turns: Vec<ReprojectStoredTurnPayload>,
}

#[derive(Debug, Clone)]
pub struct StoredSessionReprojectionOrigin {
    pub session: ConversationSession,
    pub(crate) existing_turns: Vec<ExistingTurnSnapshot>,
    pub payload: ReprojectStoredSessionPayload,
}

#[derive(Debug, Clone, Default)]
pub struct LegacyReprojectionReport {
    pub scanned_sessions: usize,
    pub updated_sessions: usize,
    pub skipped_unchanged_sessions: usize,
    pub failed_sessions: usize,
}

pub async fn load_sessions_for_reprojection_sqlx(
    pool: &SqlitePool,
    source_id: Option<&str>,
    adapter_id: Option<&str>,
    exclude_session_ids: &BTreeSet<String>,
) -> StoreResult<Vec<StoredSessionReprojectionOrigin>> {
    let rows = sqlx::query(
        r#"
        SELECT session_id, id_hash_tail, source_id, adapter_id, external_id, title, project_path,
               started_at, updated_at, source_locator, source_fingerprint,
               missing, created_at, imported_at, execution_origin,
               execution_purpose, user_visible, last_cwd
        FROM conversation_sessions
        WHERE (?1 IS NULL OR source_id = ?1)
          AND (?2 IS NULL OR adapter_id = ?2)
        ORDER BY updated_at DESC, created_at DESC
        "#,
    )
    .bind(source_id)
    .bind(adapter_id)
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;
    let mut sessions = Vec::with_capacity(rows.len());
    for row in &rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let (Ok(head), Ok(tail)) = (
            SessionIdBytes::try_from(sid_vec.as_slice()),
            SessionIdTail::try_from(tail_vec.as_slice()),
        ) else {
            continue;
        };
        sessions.push(ConversationSession {
            id: build_session_canonical_id(ConversationRecordKind::Session, &head, &tail),
            source_id: row.try_get("source_id").map_err(StoreError::external)?,
            adapter_id: row.try_get("adapter_id").map_err(StoreError::external)?,
            external_id: row.try_get("external_id").map_err(StoreError::external)?,
            title: row.try_get("title").map_err(StoreError::external)?,
            project_path: row.try_get("project_path").map_err(StoreError::external)?,
            started_at: row.try_get("started_at").map_err(StoreError::external)?,
            updated_at: row.try_get("updated_at").map_err(StoreError::external)?,
            source_locator: row
                .try_get("source_locator")
                .map_err(StoreError::external)?,
            source_fingerprint: row
                .try_get("source_fingerprint")
                .map_err(StoreError::external)?,
            missing: row
                .try_get::<i64, _>("missing")
                .map_err(StoreError::external)?
                != 0,
            created_at: row.try_get("created_at").map_err(StoreError::external)?,
            imported_at: row.try_get("imported_at").map_err(StoreError::external)?,
            execution_origin: row
                .try_get::<Option<String>, _>("execution_origin")
                .map_err(StoreError::external)?
                .unwrap_or_else(|| "user".to_string()),
            execution_purpose: row
                .try_get("execution_purpose")
                .map_err(StoreError::external)?,
            user_visible: row
                .try_get::<Option<i64>, _>("user_visible")
                .map_err(StoreError::external)?
                .map(|v| v != 0)
                .unwrap_or(true),
            last_cwd: row.try_get("last_cwd").map_err(StoreError::external)?,
        });
    }

    let tables = ThreeTierTables::for_kind(ConversationRecordKind::Session);
    let mut loaded = Vec::new();
    for session in sessions {
        if exclude_session_ids.contains(&session.id) {
            continue;
        }
        let (session_id_bytes, _) =
            split_session_id_for_storage(&session.id, &session.source_id, &session.external_id);
        let mut tx = asset_core::db::begin_read_snapshot(pool).await?;
        let (_, existing_turns) = load_existing_session_snapshot_sqlx_tx(
            &mut tx,
            ConversationRecordKind::Session,
            &session.id,
        )
        .await?;
        let existing_invocations =
            crate::storage::skill_invocations::list_session_skill_invocations_tx(
                &mut tx,
                session_id_bytes,
                &session.id,
            )
            .await?;
        tx.commit().await.map_err(StoreError::external)?;
        if existing_turns.is_empty() {
            continue;
        }
        let mut mentions_by_turn: BTreeMap<i64, Vec<NormalizedSkillMention>> = BTreeMap::new();
        for inv in existing_invocations {
            mentions_by_turn
                .entry(inv.turn_index)
                .or_default()
                .push(NormalizedSkillMention {
                    slug: inv.skill_slug,
                    syntax_kind: inv.syntax_kind,
                    raw_token: Some(inv.raw_token),
                    char_start: inv.char_start,
                    char_end: inv.char_end,
                    explicit_path: inv.raw_skill_path,
                });
        }
        let payload_turns = existing_turns
            .iter()
            .map(|existing| {
                let parts = restore_turn_parts(
                    &session.adapter_id,
                    tables.part_id_prefix,
                    &existing.turn.id,
                    &existing.turn.prompt,
                    existing.turn.process.as_deref(),
                    existing.turn.response.as_deref(),
                    &existing.parts,
                );
                ReprojectStoredTurnPayload {
                    id: existing.turn.id.clone(),
                    turn_index: existing.turn.turn_index,
                    prompt_kind: existing.turn.prompt_kind.clone(),
                    turn_kind: existing.turn.turn_kind.clone(),
                    prompt: existing.turn.prompt.clone(),
                    response: existing.turn.response.clone(),
                    parts,
                    skill_mentions: mentions_by_turn
                        .remove(&existing.turn.turn_index)
                        .unwrap_or_default(),
                }
            })
            .collect();
        let payload = ReprojectStoredSessionPayload {
            id: session.id.clone(),
            adapter_id: session.adapter_id.clone(),
            workspace_path: session
                .last_cwd
                .clone()
                .or_else(|| session.project_path.clone()),
            turns: payload_turns,
        };
        loaded.push(StoredSessionReprojectionOrigin {
            session,
            existing_turns,
            payload,
        });
    }
    Ok(loaded)
}

fn normalized_part_from_stored(part: &ConversationPart) -> NormalizedConversationPart {
    NormalizedConversationPart {
        role: part.role,
        kind: part.kind,
        text: part.text.clone(),
        language: part.language.clone(),
        command: part.command.clone(),
        cwd: part.cwd.clone(),
        status: part.status.clone(),
        exit_code: part.exit_code,
        command_label: part.command_label.clone(),
        source_execution_id: part.source_execution_id.clone(),
        content_card: part.content_card.clone(),
        metadata_json: part.metadata_json.clone(),
    }
}

struct ReprojectedSessionChanges {
    docs_changed: bool,
    invocations_changed: bool,
    prepared_turns: Vec<PreparedTurn>,
    prepared_invocations: Vec<crate::storage::skill_invocations::PreparedSkillInvocation>,
}

fn existing_invocations_match(
    existing: &[crate::storage::skill_invocations::ConversationSkillInvocation],
    next: &[crate::storage::skill_invocations::PreparedSkillInvocation],
) -> bool {
    if existing.len() != next.len() {
        return false;
    }
    existing.iter().zip(next.iter()).all(|(left, right)| {
        left.turn_index == right.turn_index
            && left.occurrence_index == right.occurrence_index
            && left.char_start == right.char_start
            && left.char_end == right.char_end
            && left.skill_slug == right.skill_slug
            && left.syntax_kind == right.syntax_kind
            && left.raw_token == right.raw_token
            && left.raw_skill_path == right.raw_skill_path
    })
}

fn build_reprojected_prepared_turns(
    origin: &StoredSessionReprojectionOrigin,
    reprojected: &ReprojectStoredSessionPayload,
    session_id_bytes: SessionIdBytes,
    existing_invocations: &[crate::storage::skill_invocations::ConversationSkillInvocation],
) -> StoreResult<Option<ReprojectedSessionChanges>> {
    if reprojected.turns.len() != origin.existing_turns.len() {
        return Err(StoreError::Validation(format!(
            "reprojection invariant violated for session {}: expected {} turns, got {}",
            origin.session.id,
            origin.existing_turns.len(),
            reprojected.turns.len()
        )));
    }

    let mut prepared = Vec::with_capacity(origin.existing_turns.len());
    let mut prepared_invocations = Vec::new();
    let mut docs_changed = false;

    for (orig_turn, next_turn) in origin.existing_turns.iter().zip(reprojected.turns.iter()) {
        if next_turn.id != orig_turn.turn.id
            || next_turn.prompt != orig_turn.turn.prompt
            || next_turn.response != orig_turn.turn.response
        {
            return Err(StoreError::Validation(format!(
                "reprojection QA invariant violated for session {} turn {}",
                origin.session.id, orig_turn.turn.id
            )));
        }

        let norm_parts: Vec<NormalizedConversationPart> = next_turn
            .parts
            .iter()
            .map(normalized_part_from_stored)
            .collect();
        let triad = split_normalized_turn(
            &origin.session.adapter_id,
            &orig_turn.turn.prompt,
            &norm_parts,
        );

        let mut merged_process = orig_turn
            .turn
            .process
            .as_deref()
            .and_then(|json| serde_json::from_str::<TurnProcess>(json).ok())
            .unwrap_or_default();
        merged_process.items = triad
            .process
            .map(|proc_val| proc_val.items)
            .unwrap_or_default();
        fold_turn_process_paths(&mut merged_process);
        let next_process_json = (!merged_process.is_empty())
            .then(|| serde_json::to_string(&merged_process).unwrap_or_default());

        let next_parts = fold_part_attrs_paths(triad.parts);

        if next_process_json != orig_turn.turn.process || next_parts != orig_turn.parts {
            docs_changed = true;
        }

        // Structurally preserve every Turn column from DB except `process` items.
        let mut preserved_turn = orig_turn.turn.clone();
        preserved_turn.process = next_process_json;

        let eligible = crate::storage::skill_invocations::is_turn_eligible_for_skill_invocations(
            origin.session.user_visible,
            orig_turn.turn.prompt_kind.as_deref(),
            orig_turn.turn.turn_kind.as_deref(),
        );
        let skill_mentions = if eligible {
            prepared_invocations.extend(
                crate::storage::skill_invocations::prepare_turn_skill_invocations(
                    session_id_bytes,
                    orig_turn.turn.turn_index,
                    &orig_turn.turn.prompt,
                    &next_turn.skill_mentions,
                ),
            );
            next_turn.skill_mentions.clone()
        } else {
            Vec::new()
        };

        prepared.push(PreparedTurn {
            turn: preserved_turn,
            parts: next_parts,
            skill_mentions,
        });
    }

    let invocations_changed =
        !existing_invocations_match(existing_invocations, &prepared_invocations);
    Ok(
        (docs_changed || invocations_changed).then_some(ReprojectedSessionChanges {
            docs_changed,
            invocations_changed,
            prepared_turns: prepared,
            prepared_invocations,
        }),
    )
}

pub async fn apply_reprojected_sessions_sqlx(
    pool: &SqlitePool,
    origins: &[StoredSessionReprojectionOrigin],
    reprojected: &[ReprojectStoredSessionPayload],
) -> StoreResult<LegacyReprojectionReport> {
    let by_id: BTreeMap<&str, &ReprojectStoredSessionPayload> =
        reprojected.iter().map(|s| (s.id.as_str(), s)).collect();
    let mut report = LegacyReprojectionReport {
        scanned_sessions: origins.len(),
        ..Default::default()
    };
    let mut docs_changed_by_source: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for origin in origins {
        let Some(next) = by_id.get(origin.session.id.as_str()) else {
            report.failed_sessions += 1;
            continue;
        };
        let (session_id, _) = split_session_id_for_storage(
            &origin.session.id,
            &origin.session.source_id,
            &origin.session.external_id,
        );
        // Fast read-only pre-check so unchanged sessions never acquire a write lock.
        let mut read_tx = asset_core::db::begin_read_snapshot(pool).await?;
        let precheck_invocations =
            crate::storage::skill_invocations::list_session_skill_invocations_tx(
                &mut read_tx,
                session_id,
                &origin.session.id,
            )
            .await?;
        read_tx.commit().await.map_err(StoreError::external)?;
        match build_reprojected_prepared_turns(origin, next, session_id, &precheck_invocations) {
            Ok(None) => {
                report.skipped_unchanged_sessions += 1;
                continue;
            }
            Ok(Some(_)) => {}
            Err(err) => {
                tracing::warn!(
                    session_id = %origin.session.id,
                    error = %err,
                    "skipping legacy session reprojection due to QA invariant check"
                );
                report.failed_sessions += 1;
                continue;
            }
        }
        // Reprojection NEVER writes `conversation_turn_qa` or translations.
        // Re-read existing invocations inside the write transaction to avoid TOCTOU,
        // and bump `StateDomain::Conversations` atomically in the same transaction (ADR-0025).
        let tables = ThreeTierTables::for_kind(ConversationRecordKind::Session);
        let mut tx = begin_immediate_with_retry(pool, 8).await?;
        let existing_invocations =
            crate::storage::skill_invocations::list_session_skill_invocations_tx(
                &mut tx,
                session_id,
                &origin.session.id,
            )
            .await?;
        let changes =
            match build_reprojected_prepared_turns(origin, next, session_id, &existing_invocations)
            {
                Ok(Some(changes)) => changes,
                Ok(None) => {
                    tx.commit().await.map_err(StoreError::external)?;
                    report.skipped_unchanged_sessions += 1;
                    continue;
                }
                Err(err) => {
                    let _ = tx.rollback().await;
                    tracing::warn!(
                        session_id = %origin.session.id,
                        error = %err,
                        "skipping legacy session reprojection due to QA invariant check"
                    );
                    report.failed_sessions += 1;
                    continue;
                }
            };
        if changes.docs_changed {
            for entry in &changes.prepared_turns {
                let process_opt = entry
                    .turn
                    .process
                    .as_deref()
                    .and_then(|json| serde_json::from_str::<TurnProcess>(json).ok())
                    .filter(|p| !p.is_empty());
                let stored_parts: Vec<StoredTurnPart> = entry
                    .parts
                    .iter()
                    .map(StoredTurnPart::from_triad_part)
                    .collect();
                let metrics = compute_turn_metrics(
                    &entry.turn.prompt,
                    entry.turn.response.as_deref(),
                    process_opt.as_ref(),
                    &stored_parts,
                );
                let doc = TurnDocV1 {
                    process: process_opt,
                    parts: stored_parts,
                };
                let canonical_turn_id = derive_turn_id(
                    tables.turn_id_prefix,
                    &origin.session.id,
                    entry.turn.turn_index,
                );
                let usage_json = entry.turn.usage.as_ref().and_then(TurnUsage::encode_json);
                let content_hash = compute_turn_content_hash(
                    &canonical_turn_id,
                    entry.turn.turn_index,
                    &entry.turn.prompt,
                    entry.turn.response.as_deref(),
                    &entry.turn.started_at,
                    entry.turn.ended_at.as_deref(),
                    entry.turn.model.as_deref(),
                    usage_json.as_deref(),
                    &doc,
                );
                let part_index_entries = extract_part_index_entries(
                    ConversationRecordKind::Session,
                    &canonical_turn_id,
                    doc.process.as_ref(),
                    &doc.parts,
                    metrics.answer_part_idx,
                );
                update_reprojected_turn_doc_tx(
                    &mut tx,
                    ConversationRecordKind::Session,
                    &session_id,
                    entry.turn.turn_index,
                    &doc,
                    metrics,
                    &content_hash,
                    &part_index_entries,
                )
                .await?;
            }
            sqlx::query(
                "UPDATE conversation_sessions \
                 SET detail_chars = (SELECT COALESCE(SUM(detail_chars), 0) FROM conversation_turns WHERE session_id = ?1) \
                 WHERE session_id = ?1",
            )
            .bind(session_id.as_slice())
            .execute(&mut *tx)
            .await
            .map_err(StoreError::external)?;
        }
        if changes.invocations_changed {
            crate::storage::skill_invocations::replace_session_skill_invocations_tx(
                &mut tx,
                session_id,
                &changes.prepared_invocations,
            )
            .await?;
        }
        asset_core::db::bump_state_revision_sqlx(
            &mut tx,
            asset_core::contracts::StateDomain::Conversations,
        )
        .await?;
        tx.commit().await.map_err(StoreError::external)?;
        report.updated_sessions += 1;
        if changes.docs_changed {
            docs_changed_by_source
                .entry(origin.session.source_id.clone())
                .or_default()
                .push(origin.session.id.clone());
        }
    }

    if !docs_changed_by_source.is_empty() {
        let now = Utc::now().to_rfc3339();
        let mut final_tx = begin_immediate_with_retry(pool, 8).await?;
        let revision = crate::search::state_repo::bump_conversation_search_source_revision_sqlx_tx(
            &mut final_tx,
        )
        .await?;
        for (source_id, session_ids) in docs_changed_by_source {
            let sync_run_id = stable_id("conversation-reproject", &[&source_id, &now]);
            let event = DomainEvent::conversation_source_committed(
                &sync_run_id,
                &source_id,
                revision,
                session_ids,
            );
            let envelope = event.to_outbox_envelope().map_err(StoreError::external)?;
            asset_core::events::append_outbox_event_sqlx_tx(&mut final_tx, &envelope).await?;
        }
        final_tx.commit().await.map_err(StoreError::external)?;
    }

    Ok(report)
}

#[allow(clippy::too_many_arguments)]
pub async fn reproject_conversation_session_sqlx(
    pool: &SqlitePool,
    source: &ConversationStream,
    normalized: &NormalizedConversationSession,
    adapter_content_hash: Option<&str>,
    card_contract_version: Option<u32>,
    payload_policy_version: u32,
    projection_version: Option<u32>,
) -> StoreResult<()> {
    let now = Utc::now().to_rfc3339();
    let mut tx = asset_core::db::begin_immediate(pool).await?;

    let session = conversation_session_from_normalized(source, normalized, &now);
    let prepared = prepare_session_snapshot(
        ConversationRecordKind::Session,
        &source.id,
        &session.id,
        &session.adapter_id,
        normalized.execution_origin.as_deref(),
        session.user_visible,
        session.started_at.as_deref(),
        session.updated_at.as_deref(),
        &normalized.turns,
        &now,
    );

    upsert_conversation_session_sqlx_tx(&mut tx, &session).await?;
    replace_session_snapshot_sqlx_tx(
        &mut tx,
        ConversationRecordKind::Session,
        &session,
        &prepared,
    )
    .await?;

    let last_cwd = derive_session_last_cwd(&normalized.turns);
    update_conversation_session_last_cwd_sqlx_tx(&mut tx, &session.id, last_cwd.as_deref()).await?;

    stamp_conversation_sync_contract_sqlx_tx(
        &mut tx,
        ConversationStreamRef::new(&source.id, &source.adapter_id),
        ConversationSyncContract {
            adapter_content_hash,
            card_contract_version,
            payload_policy_version,
            projection_version,
        },
    )
    .await?;

    tx.commit().await.map_err(StoreError::external)?;
    Ok(())
}

#[cfg(test)]
#[path = "reproject_tests.rs"]
mod tests;
