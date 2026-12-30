use super::import_prune::*;
use super::*;
use crate::maintenance::cleanup_repo::conversation_cleanup_tombstone_exists_sqlx_tx;
use crate::model::ConversationRecordKind;
use crate::model::ConversationStream;
use crate::model::ConversationSyncStatus;
use crate::model::NormalizedConversationSession;
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use asset_core::events::DomainEvent;
use chrono::Utc;
use sqlx::SqlitePool;
use std::collections::BTreeSet;

pub async fn import_conversation_sessions_sqlx(
    pool: &SqlitePool,
    source: &ConversationStream,
    sessions: &[NormalizedConversationSession],
    dry_run: bool,
) -> StoreResult<ConversationImportResult> {
    import_conversation_sessions_with_presence_sqlx(pool, source, sessions, None, dry_run).await
}

pub(super) async fn import_conversation_sessions_with_presence_sqlx(
    pool: &SqlitePool,
    source: &ConversationStream,
    sessions: &[NormalizedConversationSession],
    discovered_external_ids: Option<&BTreeSet<String>>,
    dry_run: bool,
) -> StoreResult<ConversationImportResult> {
    import_conversation_sessions_with_control_sqlx(
        pool,
        source,
        sessions,
        discovered_external_ids,
        dry_run,
        None,
        &mut |_, _| {},
    )
    .await
}

pub(super) fn ensure_sync_import_active(
    cancellation: Option<&tokio_util::sync::CancellationToken>,
) -> StoreResult<()> {
    if cancellation.is_some_and(tokio_util::sync::CancellationToken::is_cancelled) {
        return Err(StoreError::Cancelled(
            "conversation sync cancelled".to_string(),
        ));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn import_conversation_sessions_with_control_sqlx(
    pool: &SqlitePool,
    source: &ConversationStream,
    sessions: &[NormalizedConversationSession],
    discovered_external_ids: Option<&BTreeSet<String>>,
    dry_run: bool,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
    on_progress: &mut impl FnMut(usize, usize),
) -> StoreResult<ConversationImportResult> {
    ensure_sync_import_active(cancellation)?;
    on_progress(0, sessions.len());
    ensure_sync_import_active(cancellation)?;
    let turn_count = sessions.iter().map(|session| session.turns.len()).sum();
    if dry_run {
        on_progress(sessions.len(), sessions.len());
        ensure_sync_import_active(cancellation)?;
        return Ok(ConversationImportResult {
            source_id: source.id.clone(),
            adapter_id: source.adapter_id.clone(),
            dry_run: true,
            sync_run_id: None,
            session_count: sessions.len(),
            skipped_session_count: 0,
            changed_session_count: 0,
            failed_session_count: 0,
            turn_count,
            warning_count: 0,
            warnings: Vec::new(),
            session_failures: Vec::new(),
            session_warnings: Vec::new(),
            status: ConversationSyncStatus::Completed,
            succeeded_external_ids: Vec::new(),
        });
    }

    let now = Utc::now().to_rfc3339();
    let sync_run_id = stable_id("conversation-sync", &[&source.id, &now]);
    let mut warning_count = 0usize;
    let mut skipped_session_count = 0usize;
    let mut changed_session_count = 0usize;
    let warnings = Vec::new();
    let incoming_session_ids = discovered_external_ids
        .map(|external_ids| {
            external_ids
                .iter()
                .map(|external_id| stable_id("conversation-session", &[&source.id, external_id]))
                .collect::<BTreeSet<_>>()
        })
        .unwrap_or_else(|| {
            sessions
                .iter()
                .map(|session| {
                    stable_id("conversation-session", &[&source.id, &session.external_id])
                })
                .collect::<BTreeSet<_>>()
        });

    let mut completed_session_count = 0;
    for batch in sessions.chunks(CONVERSATION_IMPORT_BATCH_SIZE) {
        let mut tx = asset_core::db::begin_immediate(pool).await?;
        let mut batch_changed_session_ids = Vec::new();
        for normalized in batch {
            ensure_sync_import_active(cancellation)?;
            let mut session = conversation_session_from_normalized(source, normalized, &now);
            if let Some(cert) = crate::sync::birth_certificates::get_birth_certificate_tx(
                &mut tx,
                &source.adapter_id,
                &normalized.external_id,
            )
            .await?
            {
                if cert.disposition == crate::sync::birth_certificates::BIRTH_DISPOSITION_DROP {
                    skipped_session_count += 1;
                    completed_session_count += 1;
                    on_progress(completed_session_count, sessions.len());
                    continue;
                }
                crate::sync::birth_certificates::apply_birth_certificate_to_session(
                    &mut session,
                    &cert,
                );
            }
            if is_droppable_internal_session(normalized, &session) {
                skipped_session_count += 1;
                completed_session_count += 1;
                on_progress(completed_session_count, sessions.len());
                continue;
            }
            // 人工清理过的会话不再复活：墓碑与删除同事务落库，这里只读判定。
            if conversation_cleanup_tombstone_exists_sqlx_tx(
                &mut tx,
                &source.id,
                &normalized.external_id,
            )
            .await?
            {
                skipped_session_count += 1;
                completed_session_count += 1;
                on_progress(completed_session_count, sessions.len());
                continue;
            }
            if conversation_session_is_unchanged_sqlx_tx(&mut tx, &session).await? {
                skipped_session_count += 1;
                completed_session_count += 1;
                on_progress(completed_session_count, sessions.len());
                continue;
            }
            warning_count += normalized
                .turns
                .iter()
                .filter(|turn| turn.prompt.trim().is_empty())
                .count();
            let (_, existing_turns) = load_existing_session_snapshot_sqlx_tx(
                &mut tx,
                ConversationRecordKind::Session,
                &session.id,
            )
            .await?;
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
            let (sid_bytes, _) = crate::model::id::split_session_id_for_storage(
                &session.id,
                &source.id,
                &session.external_id,
            );
            let existing_user_visible =
                crate::storage::skill_invocations::load_session_user_visible_tx(&mut tx, sid_bytes)
                    .await?;
            let flipped_visible = session.user_visible && existing_user_visible == Some(false);
            let rebuilt_invocations = flipped_visible.then(|| {
                let mut rows = Vec::new();
                for entry in &prepared {
                    rows.extend(
                        crate::storage::skill_invocations::prepare_turn_skill_invocations(
                            sid_bytes,
                            entry.turn.turn_index,
                            &entry.turn.prompt,
                            &entry.skill_mentions,
                        ),
                    );
                }
                rows
            });
            let diff = compute_incremental_turn_diff(
                ConversationRecordKind::Session,
                &existing_turns,
                prepared,
            );
            upsert_conversation_session_sqlx_tx(&mut tx, &session).await?;
            apply_incremental_session_snapshot_sqlx_tx(
                &mut tx,
                ConversationRecordKind::Session,
                &diff,
            )
            .await?;
            if let Some(rows) = rebuilt_invocations {
                crate::storage::skill_invocations::replace_session_skill_invocations_tx(
                    &mut tx, sid_bytes, &rows,
                )
                .await?;
            } else {
                crate::storage::skill_invocations::delete_if_hidden_tx(
                    &mut tx,
                    sid_bytes,
                    session.user_visible,
                )
                .await?;
            }
            let last_cwd = derive_session_last_cwd(&normalized.turns);
            update_conversation_session_last_cwd_sqlx_tx(&mut tx, &session.id, last_cwd.as_deref())
                .await?;

            changed_session_count += 1;
            batch_changed_session_ids.push(session.id);
            completed_session_count += 1;
            on_progress(completed_session_count, sessions.len());
        }
        ensure_sync_import_active(cancellation)?;
        if !batch_changed_session_ids.is_empty() {
            asset_core::db::bump_state_revision_sqlx(
                &mut tx,
                asset_core::contracts::StateDomain::Conversations,
            )
            .await?;
        }
        let revision =
            crate::search::state_repo::bump_conversation_search_source_revision_sqlx_tx(&mut tx)
                .await?;
        let event = DomainEvent::conversation_source_committed(
            &sync_run_id,
            &source.id,
            revision,
            batch_changed_session_ids,
        );
        let envelope = event.to_outbox_envelope().map_err(StoreError::external)?;
        asset_core::events::append_outbox_event_sqlx_tx(&mut tx, &envelope).await?;
        ensure_sync_import_active(cancellation)?;
        tx.commit().await.map_err(StoreError::external)?;
    }

    ensure_sync_import_active(cancellation)?;
    let mut tx = asset_core::db::begin_immediate(pool).await?;
    let missing_or_restored_session_ids = mark_missing_conversation_sessions_sqlx_tx(
        &mut tx,
        &source.id,
        &incoming_session_ids,
        &sync_run_id,
        &now,
    )
    .await?;
    record_conversation_sync_watermark_sqlx_tx(
        &mut tx,
        &source.id,
        &source.adapter_id,
        &now,
        "completed",
    )
    .await?;
    if !missing_or_restored_session_ids.is_empty() {
        asset_core::db::bump_state_revision_sqlx(
            &mut tx,
            asset_core::contracts::StateDomain::Conversations,
        )
        .await?;
    }
    let revision =
        crate::search::state_repo::bump_conversation_search_source_revision_sqlx_tx(&mut tx)
            .await?;
    let event = DomainEvent::conversation_source_committed(
        &sync_run_id,
        &source.id,
        revision,
        missing_or_restored_session_ids,
    );
    let envelope = event.to_outbox_envelope().map_err(StoreError::external)?;
    asset_core::events::append_outbox_event_sqlx_tx(&mut tx, &envelope).await?;
    ensure_sync_import_active(cancellation)?;
    tx.commit().await.map_err(StoreError::external)?;

    Ok(ConversationImportResult {
        source_id: source.id.clone(),
        adapter_id: source.adapter_id.clone(),
        dry_run: false,
        sync_run_id: Some(sync_run_id),
        session_count: sessions.len(),
        skipped_session_count,
        changed_session_count,
        failed_session_count: 0,
        turn_count,
        warning_count,
        warnings,
        session_failures: Vec::new(),
        session_warnings: Vec::new(),
        status: ConversationSyncStatus::Completed,
        succeeded_external_ids: sessions.iter().map(|s| s.external_id.clone()).collect(),
    })
}

pub use super::import_advanced::*;

use crate::storage::snapshot::{load_existing_session_snapshot_sqlx_tx, prepare_session_snapshot};
use crate::storage::snapshot_incremental::{
    apply_incremental_session_snapshot_sqlx_tx, compute_incremental_turn_diff,
};
