use super::import_prune::*;
use super::import_single::*;
use super::*;
use crate::backend::store::conversations::snapshot::{
    prepare_session_snapshot, preserve_qa_and_translations,
};
use crate::backend::store::conversations::snapshot_incremental::{
    apply_incremental_session_snapshot_sqlx_tx, compute_incremental_turn_diff,
    load_cleanup_tombstones_batch_sqlx, load_existing_session_fingerprints_batch_sqlx,
    load_existing_session_snapshots_batch_sqlx, IncrementalTurnDiff,
};

const PHASE_A_PREP_CHUNK_SIZE: usize = 25;
const MICRO_BATCH_MAX_SESSIONS: usize = 10;
const MICRO_BATCH_MAX_MUTATED_TURNS: usize = 80;

struct PreparedSessionWrite {
    normalized_index: usize,
    session: ConversationSession,
    expected_existing_fp: Option<Option<String>>,
    diff: IncrementalTurnDiff,
    last_cwd: Option<String>,
}

#[allow(clippy::too_many_arguments)]
pub async fn import_conversation_sessions_advanced_sqlx(
    pool: &SqlitePool,
    source: &ConversationStream,
    sessions: &[NormalizedConversationSession],
    discovered_external_ids: Option<&BTreeSet<String>>,
    session_failures: Vec<crate::backend::domain::SessionSyncFailure>,
    session_warnings: Vec<crate::backend::domain::SessionSyncWarning>,
    adapter_content_hash: Option<&str>,
    card_contract_version: Option<u32>,
    payload_policy_version: u32,
    projection_version: Option<u32>,
    sync_mode: crate::backend::domain::ConversationSyncMode,
    dry_run: bool,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
    on_progress: &mut impl FnMut(usize, usize),
) -> StoreResult<ConversationImportResult> {
    import_conversation_sessions_advanced_with_pools_sqlx(
        pool,
        pool,
        source,
        sessions,
        discovered_external_ids,
        session_failures,
        session_warnings,
        adapter_content_hash,
        card_contract_version,
        payload_policy_version,
        projection_version,
        sync_mode,
        dry_run,
        cancellation,
        on_progress,
    )
    .await
}

/// Two-phase import (#489):
/// - Phase A reads tombstones, fingerprints, and existing snapshots in batch via `read_pool`
///   and runs all normalization, path folding, hashing, and per-turn diffing inside `spawn_blocking`.
/// - Phase B commits only mutated/appended turns in short `BEGIN IMMEDIATE` micro-batches on
///   `write_pool`, bumping `state_revisions` and `domain_event_outbox` atomically per batch.
#[allow(clippy::too_many_arguments)]
pub async fn import_conversation_sessions_advanced_with_pools_sqlx(
    read_pool: &SqlitePool,
    write_pool: &SqlitePool,
    source: &ConversationStream,
    sessions: &[NormalizedConversationSession],
    discovered_external_ids: Option<&BTreeSet<String>>,
    mut session_failures: Vec<crate::backend::domain::SessionSyncFailure>,
    session_warnings: Vec<crate::backend::domain::SessionSyncWarning>,
    adapter_content_hash: Option<&str>,
    card_contract_version: Option<u32>,
    payload_policy_version: u32,
    projection_version: Option<u32>,
    sync_mode: crate::backend::domain::ConversationSyncMode,
    dry_run: bool,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
    on_progress: &mut impl FnMut(usize, usize),
) -> StoreResult<ConversationImportResult> {
    ensure_sync_import_active(cancellation)?;
    on_progress(0, sessions.len());
    ensure_sync_import_active(cancellation)?;
    let turn_count = sessions.iter().map(|session| session.turns.len()).sum();
    let initial_failed_count = session_failures.len();
    if dry_run {
        on_progress(sessions.len(), sessions.len());
        ensure_sync_import_active(cancellation)?;
        let status = if !session_failures.is_empty() {
            if !sessions.is_empty() {
                ConversationSyncStatus::PartialSuccess
            } else {
                ConversationSyncStatus::Failed
            }
        } else {
            ConversationSyncStatus::Completed
        };
        return Ok(ConversationImportResult {
            source_id: source.id.clone(),
            adapter_id: source.adapter_id.clone(),
            dry_run: true,
            sync_run_id: None,
            session_count: sessions.len() + initial_failed_count,
            skipped_session_count: 0,
            changed_session_count: 0,
            failed_session_count: initial_failed_count,
            turn_count,
            warning_count: session_warnings.len(),
            warnings: session_warnings.iter().map(|w| w.message.clone()).collect(),
            session_failures,
            session_warnings,
            status,
            succeeded_external_ids: Vec::new(),
        });
    }

    let now = Utc::now().to_rfc3339();
    let stored_contract = load_conversation_sync_cursor_sqlx(read_pool, &source.id).await?;
    let (stored_card_contract_version, stored_payload_policy_version, stored_projection_version) =
        match stored_contract {
            Some(cursor) => (
                cursor.synced_card_contract_version,
                cursor.synced_payload_policy_version,
                cursor.synced_projection_version,
            ),
            None => (None, None, None),
        };
    let contract_drifted = stored_payload_policy_version != Some(i64::from(payload_policy_version))
        || stored_card_contract_version != card_contract_version.map(i64::from)
        || stored_projection_version != projection_version.map(i64::from);
    let force_reparse = matches!(
        sync_mode,
        crate::backend::domain::ConversationSyncMode::Full
    ) || contract_drifted;
    let sync_run_id = stable_id("conversation-sync", &[&source.id, &now]);
    let mut skipped_session_count = 0usize;
    let mut changed_session_count = 0usize;

    for failure in &session_failures {
        let _ = record_conversation_session_failure_sqlx(
            write_pool,
            &source.id,
            "session",
            &failure.session_external_id,
        )
        .await;
    }

    let mut incoming_session_ids = discovered_external_ids
        .map(|external_ids| {
            external_ids
                .iter()
                .map(|external_id| stable_id("conversation-session", &[&source.id, external_id]))
                .collect::<BTreeSet<_>>()
        })
        .unwrap_or_default();
    for session in sessions {
        incoming_session_ids.insert(stable_id(
            "conversation-session",
            &[&source.id, &session.external_id],
        ));
    }
    for failure in &session_failures {
        incoming_session_ids.insert(stable_id(
            "conversation-session",
            &[&source.id, &failure.session_external_id],
        ));
    }

    let mut completed_session_count = 0;
    let mut succeeded_external_ids = Vec::new();

    for chunk in sessions.chunks(PHASE_A_PREP_CHUNK_SIZE) {
        ensure_sync_import_active(cancellation)?;

        // Phase A: zero write-lock batch reads on `read_pool`.
        let mut built_sessions = Vec::with_capacity(chunk.len());
        let mut external_ids = Vec::with_capacity(chunk.len());
        for normalized in chunk {
            let session = conversation_session_from_normalized(source, normalized, &now);
            external_ids.push(normalized.external_id.clone());
            built_sessions.push(session);
        }

        let tombstones =
            load_cleanup_tombstones_batch_sqlx(read_pool, &source.id, &external_ids).await?;
        let existing_fps =
            load_existing_session_fingerprints_batch_sqlx(read_pool, &source.id, &external_ids)
                .await?;

        let mut candidate_indices = Vec::new();
        let mut candidate_session_ids = Vec::new();
        for (idx, (normalized, session)) in chunk.iter().zip(built_sessions.iter()).enumerate() {
            if is_droppable_internal_session(normalized, session)
                || tombstones.contains(&normalized.external_id)
            {
                skipped_session_count += 1;
                succeeded_external_ids.push(normalized.external_id.clone());
                completed_session_count += 1;
                on_progress(completed_session_count, sessions.len());
                continue;
            }
            if !force_reparse {
                if let (Some(discovered), Some(stored_opt)) = (
                    session.source_fingerprint.as_deref(),
                    existing_fps.get(&normalized.external_id),
                ) {
                    if stored_opt.as_deref() == Some(discovered) {
                        skipped_session_count += 1;
                        succeeded_external_ids.push(normalized.external_id.clone());
                        completed_session_count += 1;
                        on_progress(completed_session_count, sessions.len());
                        continue;
                    }
                }
            }
            candidate_indices.push(idx);
            candidate_session_ids.push(session.id.clone());
        }

        if candidate_indices.is_empty() {
            continue;
        }

        let existing_snapshots = load_existing_session_snapshots_batch_sqlx(
            read_pool,
            ConversationRecordKind::Session,
            &candidate_session_ids,
        )
        .await?;

        // Offload CPU-heavy normalization, path folding, SHA-256 fingerprinting,
        // and triad key derivation outside any SQLite write lock.
        let prep_source_id = source.id.clone();
        let prep_now = now.clone();
        let prep_inputs: Vec<_> = candidate_indices
            .into_iter()
            .map(|idx| {
                let normalized = chunk[idx].clone();
                let session = built_sessions[idx].clone();
                let expected_existing_fp = existing_fps.get(&normalized.external_id).cloned();
                let existing = existing_snapshots.get(&session.id).cloned();
                (idx, normalized, session, expected_existing_fp, existing)
            })
            .collect();

        let prepared_writes = tokio::task::spawn_blocking(move || {
            let mut out = Vec::with_capacity(prep_inputs.len());
            for (idx, normalized, session, expected_existing_fp, existing_opt) in prep_inputs {
                let (existing_fp, existing_turns) = existing_opt.unwrap_or((None, Vec::new()));
                let mut prepared = prepare_session_snapshot(
                    ConversationRecordKind::Session,
                    &prep_source_id,
                    &session.id,
                    &session.adapter_id,
                    normalized.execution_origin.as_deref(),
                    session.started_at.as_deref(),
                    session.updated_at.as_deref(),
                    &normalized.turns,
                    &prep_now,
                );
                preserve_qa_and_translations(
                    existing_fp.as_deref(),
                    session.source_fingerprint.as_deref(),
                    force_reparse,
                    &existing_turns,
                    &mut prepared,
                );
                let diff = compute_incremental_turn_diff(
                    ConversationRecordKind::Session,
                    &existing_turns,
                    prepared,
                );
                let last_cwd = derive_session_last_cwd(&normalized.turns);
                out.push(PreparedSessionWrite {
                    normalized_index: idx,
                    session,
                    expected_existing_fp,
                    diff,
                    last_cwd,
                });
            }
            out
        })
        .await
        .map_err(|err| StoreError::external(format!("prepare batch task failed: {err}")))?;

        // Phase B: commit in short `BEGIN IMMEDIATE` micro-batches.
        let mut cursor = 0usize;
        while cursor < prepared_writes.len() {
            ensure_sync_import_active(cancellation)?;
            let mut end = cursor;
            let mut mutated_turns = 0usize;
            while end < prepared_writes.len()
                && (end - cursor) < MICRO_BATCH_MAX_SESSIONS
                && (end == cursor
                    || mutated_turns + prepared_writes[end].diff.mutated_turn_count()
                        <= MICRO_BATCH_MAX_MUTATED_TURNS)
            {
                mutated_turns += prepared_writes[end].diff.mutated_turn_count();
                end += 1;
            }
            let micro_batch = &prepared_writes[cursor..end];
            cursor = end;

            let mut batch_success = false;
            if let Ok(mut batch_tx) = begin_immediate_with_retry(write_pool, 8).await {
                let mut chunk_changed = Vec::new();
                let mut chunk_skipped = 0usize;
                let mut chunk_ok = true;

                for item in micro_batch {
                    let current_fp: Option<Option<String>> = match sqlx::query_scalar(
                        "SELECT source_fingerprint FROM conversation_sessions \
                         WHERE source_id = ?1 AND external_id = ?2",
                    )
                    .bind(&item.session.source_id)
                    .bind(&item.session.external_id)
                    .fetch_optional(&mut *batch_tx)
                    .await
                    {
                        Ok(fp) => fp,
                        Err(_) => {
                            chunk_ok = false;
                            break;
                        }
                    };
                    if current_fp != item.expected_existing_fp {
                        // Concurrent update detected between Phase A and Phase B: safely
                        // reload and diff inside this transaction.
                        let normalized = &chunk[item.normalized_index];
                        match import_single_session_sqlx_tx(
                            &mut batch_tx,
                            source,
                            normalized,
                            &item.session,
                            &now,
                            &sync_run_id,
                            force_reparse,
                        )
                        .await
                        {
                            Ok(Some(changed_id)) => chunk_changed.push(changed_id),
                            Ok(None) => chunk_skipped += 1,
                            Err(_) => {
                                chunk_ok = false;
                                break;
                            }
                        }
                        continue;
                    }

                    let res: StoreResult<()> = async {
                        upsert_conversation_session_sqlx_tx(&mut batch_tx, &item.session).await?;
                        apply_incremental_session_snapshot_sqlx_tx(
                            &mut batch_tx,
                            ConversationRecordKind::Session,
                            &item.diff,
                        )
                        .await?;
                        update_conversation_session_last_cwd_sqlx_tx(
                            &mut batch_tx,
                            &item.session.id,
                            item.last_cwd.as_deref(),
                        )
                        .await?;
                        Ok(())
                    }
                    .await;
                    if res.is_err() {
                        chunk_ok = false;
                        break;
                    }
                    chunk_changed.push(item.session.id.clone());
                }

                if chunk_ok && !chunk_changed.is_empty() {
                    let meta_res: StoreResult<()> = async {
                        crate::backend::store::bump_state_revision_sqlx(
                            &mut batch_tx,
                            crate::backend::domain::StateDomain::Conversations,
                        )
                        .await?;
                        let revision =
                            super::bump_conversation_search_source_revision_sqlx_tx(&mut batch_tx)
                                .await?;
                        crate::backend::store::append_outbox_event_sqlx_tx(
                            &mut batch_tx,
                            &DomainEvent::conversation_source_committed(
                                &sync_run_id,
                                &source.id,
                                revision,
                                chunk_changed.clone(),
                            ),
                        )
                        .await?;
                        Ok(())
                    }
                    .await;
                    if meta_res.is_err() {
                        chunk_ok = false;
                    }
                }

                if chunk_ok && batch_tx.commit().await.is_ok() {
                    batch_success = true;
                    changed_session_count += chunk_changed.len();
                    skipped_session_count += chunk_skipped;
                    for item in micro_batch {
                        succeeded_external_ids.push(item.session.external_id.clone());
                    }
                    completed_session_count += micro_batch.len();
                    on_progress(completed_session_count, sessions.len());
                    tokio::task::yield_now().await;
                }
            }

            // Fallback: isolate failing session via single-session transactions.
            if !batch_success {
                for item in micro_batch {
                    ensure_sync_import_active(cancellation)?;
                    let normalized = &chunk[item.normalized_index];
                    let mut tx = match begin_immediate_with_retry(write_pool, 8).await {
                        Ok(tx) => tx,
                        Err(err) => {
                            let sanitized = sanitize_store_sync_error_message(&err.to_string());
                            session_failures.push(crate::backend::domain::SessionSyncFailure {
                                session_external_id: normalized.external_id.clone(),
                                stage: "storage".to_string(),
                                error_code: "transaction_begin_failed".to_string(),
                                error_message: sanitized,
                                retryable: true,
                            });
                            let _ = record_conversation_session_failure_sqlx(
                                write_pool,
                                &source.id,
                                "session",
                                &normalized.external_id,
                            )
                            .await;
                            completed_session_count += 1;
                            on_progress(completed_session_count, sessions.len());
                            continue;
                        }
                    };

                    let session_res = import_single_session_sqlx_tx(
                        &mut tx,
                        source,
                        normalized,
                        &item.session,
                        &now,
                        &sync_run_id,
                        force_reparse,
                    )
                    .await;

                    match session_res {
                        Ok(changed_opt) => {
                            let commit_res: StoreResult<()> = async {
                                if let Some(ref changed_id) = changed_opt {
                                    crate::backend::store::bump_state_revision_sqlx(
                                        &mut tx,
                                        crate::backend::domain::StateDomain::Conversations,
                                    )
                                    .await?;
                                    let revision =
                                        super::bump_conversation_search_source_revision_sqlx_tx(
                                            &mut tx,
                                        )
                                        .await?;
                                    crate::backend::store::append_outbox_event_sqlx_tx(
                                        &mut tx,
                                        &DomainEvent::conversation_source_committed(
                                            &sync_run_id,
                                            &source.id,
                                            revision,
                                            vec![changed_id.clone()],
                                        ),
                                    )
                                    .await?;
                                }
                                tx.commit().await.map_err(StoreError::external)?;
                                Ok(())
                            }
                            .await;
                            if let Err(err) = commit_res {
                                let sanitized = sanitize_store_sync_error_message(&err.to_string());
                                session_failures.push(crate::backend::domain::SessionSyncFailure {
                                    session_external_id: normalized.external_id.clone(),
                                    stage: "storage".to_string(),
                                    error_code: "transaction_commit_failed".to_string(),
                                    error_message: sanitized,
                                    retryable: true,
                                });
                            } else {
                                succeeded_external_ids.push(normalized.external_id.clone());
                                if changed_opt.is_some() {
                                    changed_session_count += 1;
                                } else {
                                    skipped_session_count += 1;
                                }
                            }
                        }
                        Err(err) => {
                            let sanitized = sanitize_store_sync_error_message(&err.to_string());
                            session_failures.push(crate::backend::domain::SessionSyncFailure {
                                session_external_id: item.session.external_id.clone(),
                                stage: "storage".to_string(),
                                error_code: "storage_error".to_string(),
                                error_message: sanitized,
                                retryable: true,
                            });
                            let _ = record_conversation_session_failure_sqlx(
                                write_pool,
                                &source.id,
                                "session",
                                &item.session.external_id,
                            )
                            .await;
                        }
                    }
                    completed_session_count += 1;
                    on_progress(completed_session_count, sessions.len());
                }
            }
        }
    }

    let is_cancelled = cancellation.is_some_and(tokio_util::sync::CancellationToken::is_cancelled);

    let missing_or_restored_session_ids =
        if !is_cancelled && sync_mode.reconciles_missing_sessions() {
            let mut tx = begin_immediate_with_retry(write_pool, 8).await?;
            let missing_ids = mark_missing_conversation_sessions_sqlx_tx(
                &mut tx,
                &source.id,
                &incoming_session_ids,
                &sync_run_id,
                &now,
            )
            .await?;
            if !missing_ids.is_empty() {
                crate::backend::store::bump_state_revision_sqlx(
                    &mut tx,
                    crate::backend::domain::StateDomain::Conversations,
                )
                .await?;
                let revision =
                    super::bump_conversation_search_source_revision_sqlx_tx(&mut tx).await?;
                crate::backend::store::append_outbox_event_sqlx_tx(
                    &mut tx,
                    &DomainEvent::conversation_source_committed(
                        &sync_run_id,
                        &source.id,
                        revision,
                        missing_ids.clone(),
                    ),
                )
                .await?;
            }
            tx.commit().await.map_err(StoreError::external)?;
            missing_ids
        } else {
            Vec::new()
        };

    let total_failed = session_failures.len();
    let status = if is_cancelled {
        ConversationSyncStatus::Cancelled
    } else if total_failed > 0 {
        if changed_session_count > 0 || skipped_session_count > 0 {
            ConversationSyncStatus::PartialSuccess
        } else {
            ConversationSyncStatus::Failed
        }
    } else {
        ConversationSyncStatus::Completed
    };

    let status_str = match status {
        ConversationSyncStatus::Completed => "completed",
        ConversationSyncStatus::PartialSuccess => "partial_success",
        ConversationSyncStatus::Failed => "failed",
        ConversationSyncStatus::Cancelled => "cancelled",
        ConversationSyncStatus::Running => "running",
    };

    let mut final_tx = begin_immediate_with_retry(write_pool, 8).await?;
    record_conversation_sync_completion_sqlx_tx(
        &mut final_tx,
        ConversationStreamRef::new(&source.id, &source.adapter_id),
        &now,
        status_str,
        ConversationSyncContract {
            adapter_content_hash,
            card_contract_version,
            payload_policy_version,
            projection_version,
        },
    )
    .await?;
    final_tx.commit().await.map_err(StoreError::external)?;
    let _ = missing_or_restored_session_ids;

    let string_warnings = session_warnings.iter().map(|w| w.message.clone()).collect();
    Ok(ConversationImportResult {
        source_id: source.id.clone(),
        adapter_id: source.adapter_id.clone(),
        dry_run: false,
        sync_run_id: Some(sync_run_id),
        session_count: sessions.len() + initial_failed_count,
        skipped_session_count,
        changed_session_count,
        failed_session_count: total_failed,
        turn_count,
        warning_count: session_warnings.len(),
        warnings: string_warnings,
        session_failures,
        session_warnings,
        status,
        succeeded_external_ids,
    })
}

fn sanitize_store_sync_error_message(message: &str) -> String {
    let mut home_paths = Vec::new();
    let home = std::env::var("HOME").ok();
    let userprofile = std::env::var("USERPROFILE").ok();
    if let Some(h) = home.as_deref() {
        home_paths.push(h);
    }
    if let Some(u) = userprofile.as_deref() {
        home_paths.push(u);
    }
    crate::backend::domain::sanitize_sync_error_message(message, &home_paths)
}
