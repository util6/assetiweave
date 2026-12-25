use super::import_prune::*;
use super::import_single::*;
use super::*;
use crate::model::id::{split_session_id_for_storage, SessionIdBytes};
use crate::storage::snapshot::{prepare_session_snapshot, preserve_qa_and_translations};
use crate::storage::snapshot_incremental::{
    apply_incremental_session_snapshot_sqlx_tx, compute_incremental_turn_diff,
    compute_incremental_turn_diff_by_hash, load_cleanup_tombstones_batch_conn,
    load_existing_session_snapshots_batch_conn, load_existing_turn_hashes_batch_conn,
    IncrementalTurnDiff,
};
use sqlx::Row;
use std::collections::{HashMap, HashSet};

const PHASE_A_PREP_CHUNK_SIZE: usize = 25;
const MICRO_BATCH_MAX_SESSIONS: usize = 10;
const MICRO_BATCH_MAX_MUTATED_TURNS: usize = 80;

#[derive(Debug, Clone)]
struct ExistingSessionMeta {
    session_id: SessionIdBytes,
    source_fingerprint: Option<String>,
    state_sig: (i64, i64),
}

struct PreparedSessionWrite {
    normalized_index: usize,
    session: ConversationSession,
    expected_existing_fp: Option<Option<String>>,
    expected_state_sig: (i64, i64),
    diff: IncrementalTurnDiff,
    last_cwd: Option<String>,
}

async fn load_existing_session_meta_batch_conn(
    conn: &mut sqlx::SqliteConnection,
    source_id: &str,
    external_ids: &[String],
) -> StoreResult<HashMap<String, ExistingSessionMeta>> {
    let mut out = HashMap::new();
    if external_ids.is_empty() {
        return Ok(out);
    }
    let ext_json = serde_json::to_string(external_ids).map_err(StoreError::external)?;
    let rows = sqlx::query(
        "SELECT session_id, external_id, source_fingerprint, turn_count, \
                qa_chars + detail_chars AS payload_chars \
         FROM conversation_sessions \
         WHERE source_id = ?1 AND external_id IN (SELECT value FROM json_each(?2))",
    )
    .bind(source_id)
    .bind(&ext_json)
    .fetch_all(conn)
    .await
    .map_err(StoreError::external)?;
    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let Ok(session_id) = SessionIdBytes::try_from(sid_vec.as_slice()) else {
            continue;
        };
        let external_id: String = row.try_get("external_id").map_err(StoreError::external)?;
        let source_fingerprint: Option<String> = row
            .try_get("source_fingerprint")
            .map_err(StoreError::external)?;
        let turn_count: i64 = row.try_get("turn_count").map_err(StoreError::external)?;
        let payload_chars: i64 = row.try_get("payload_chars").map_err(StoreError::external)?;
        out.insert(
            external_id,
            ExistingSessionMeta {
                session_id,
                source_fingerprint,
                state_sig: (turn_count, payload_chars),
            },
        );
    }
    Ok(out)
}

async fn load_sessions_with_usage_batch_conn(
    conn: &mut sqlx::SqliteConnection,
    session_ids: &[SessionIdBytes],
) -> StoreResult<HashSet<SessionIdBytes>> {
    let mut out = HashSet::new();
    if session_ids.is_empty() {
        return Ok(out);
    }
    let mut builder = sqlx::QueryBuilder::<Sqlite>::new(
        "SELECT DISTINCT session_id FROM conversation_turns \
         WHERE usage_json IS NOT NULL AND session_id IN (",
    );
    let mut sep = builder.separated(", ");
    for sid in session_ids {
        sep.push_bind(sid.as_slice());
    }
    sep.push_unseparated(")");
    let rows = builder
        .build()
        .fetch_all(conn)
        .await
        .map_err(StoreError::external)?;
    for row in rows {
        let sid_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        if let Ok(sid) = SessionIdBytes::try_from(sid_vec.as_slice()) {
            out.insert(sid);
        }
    }
    Ok(out)
}

async fn current_session_state_signature_tx(
    conn: &mut sqlx::SqliteConnection,
    session_id: &str,
) -> StoreResult<(i64, i64)> {
    let Some((sid_bytes, _)) = crate::model::id::parse_canonical_session_id_parts(session_id)
    else {
        return Ok((0, 0));
    };
    let row: Option<(i64, i64)> = sqlx::query_as(
        "SELECT turn_count, qa_chars + detail_chars \
         FROM conversation_sessions WHERE session_id = ?1",
    )
    .bind(sid_bytes.as_slice())
    .fetch_optional(&mut *conn)
    .await
    .map_err(StoreError::external)?;
    Ok(row.unwrap_or((0, 0)))
}

#[allow(clippy::too_many_arguments)]
pub async fn import_conversation_sessions_advanced_sqlx(
    pool: &SqlitePool,
    source: &ConversationStream,
    sessions: &[NormalizedConversationSession],
    discovered_external_ids: Option<&BTreeSet<String>>,
    session_failures: Vec<crate::model::SessionSyncFailure>,
    session_warnings: Vec<crate::model::SessionSyncWarning>,
    adapter_content_hash: Option<&str>,
    card_contract_version: Option<u32>,
    payload_policy_version: u32,
    projection_version: Option<u32>,
    sync_mode: crate::model::ConversationSyncMode,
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
    mut session_failures: Vec<crate::model::SessionSyncFailure>,
    session_warnings: Vec<crate::model::SessionSyncWarning>,
    adapter_content_hash: Option<&str>,
    card_contract_version: Option<u32>,
    payload_policy_version: u32,
    projection_version: Option<u32>,
    sync_mode: crate::model::ConversationSyncMode,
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
    let force_reparse =
        matches!(sync_mode, crate::model::ConversationSyncMode::Full) || contract_drifted;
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

        let mut read_snap = asset_core::db::begin_read_snapshot(read_pool).await?;
        let tombstones =
            load_cleanup_tombstones_batch_conn(&mut read_snap, &source.id, &external_ids).await?;
        let birth_certs = crate::sync::birth_certificates::load_birth_certificates_batch_conn(
            &mut read_snap,
            &source.adapter_id,
            &external_ids,
        )
        .await?;
        let existing_metas =
            load_existing_session_meta_batch_conn(&mut read_snap, &source.id, &external_ids)
                .await?;

        let mut candidate_indices = Vec::new();
        let mut candidate_bin_ids = Vec::new();
        for (idx, (normalized, session)) in chunk.iter().zip(built_sessions.iter_mut()).enumerate()
        {
            if let Some(cert) = birth_certs.get(&normalized.external_id) {
                if cert.disposition == crate::sync::birth_certificates::BIRTH_DISPOSITION_DROP {
                    skipped_session_count += 1;
                    succeeded_external_ids.push(normalized.external_id.clone());
                    completed_session_count += 1;
                    on_progress(completed_session_count, sessions.len());
                    continue;
                }
                crate::sync::birth_certificates::apply_birth_certificate_to_session(session, cert);
            }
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
                if let (Some(discovered), Some(meta)) = (
                    session.source_fingerprint.as_deref(),
                    existing_metas.get(&normalized.external_id),
                ) {
                    if meta.source_fingerprint.as_deref() == Some(discovered) {
                        skipped_session_count += 1;
                        succeeded_external_ids.push(normalized.external_id.clone());
                        completed_session_count += 1;
                        on_progress(completed_session_count, sessions.len());
                        continue;
                    }
                }
            }
            candidate_indices.push(idx);
            if let Some(meta) = existing_metas.get(&normalized.external_id) {
                candidate_bin_ids.push(meta.session_id);
            }
        }

        if candidate_indices.is_empty() {
            let _ = read_snap.rollback().await;
            continue;
        }

        // Ensure non-subagent parent sessions precede subagent children within the batch
        // so `parent_session_id` FK checks resolve in a single pass.
        candidate_indices
            .sort_by_key(|&idx| u8::from(built_sessions[idx].execution_origin == "subagent"));

        let existing_hashes = load_existing_turn_hashes_batch_conn(
            &mut read_snap,
            ConversationRecordKind::Session,
            &candidate_bin_ids,
        )
        .await?;
        let usage_sessions = if force_reparse {
            HashSet::new()
        } else {
            load_sessions_with_usage_batch_conn(&mut read_snap, &candidate_bin_ids).await?
        };

        // Only decompress full existing snapshots when `force_reparse` or incoming turns
        // might require QA/usage preservation; normal incremental appends stay hot-hash-only.
        let mut snapshot_needed_ids = Vec::new();
        for &idx in &candidate_indices {
            let normalized = &chunk[idx];
            let session = &built_sessions[idx];
            let Some(meta) = existing_metas.get(&normalized.external_id) else {
                continue;
            };
            let has_missing_qa_or_usage = normalized.turns.iter().any(|t| {
                t.prompt.trim().is_empty()
                    || t.parts
                        .iter()
                        .all(|p| p.role != crate::model::ConversationPartRole::Assistant)
                    || (usage_sessions.contains(&meta.session_id) && t.usage.is_none())
            });
            if force_reparse || has_missing_qa_or_usage {
                snapshot_needed_ids.push(session.id.clone());
            }
        }
        let existing_snapshots = if snapshot_needed_ids.is_empty() {
            HashMap::new()
        } else {
            load_existing_session_snapshots_batch_conn(
                &mut read_snap,
                ConversationRecordKind::Session,
                &snapshot_needed_ids,
            )
            .await?
        };
        let _ = read_snap.rollback().await;

        // Offload CPU-heavy normalization, path folding, SHA-256 content hashing,
        // and compression outside any SQLite write lock.
        let prep_source_id = source.id.clone();
        let prep_now = now.clone();
        let prep_inputs: Vec<_> = candidate_indices
            .into_iter()
            .map(|idx| {
                let normalized = chunk[idx].clone();
                let session = built_sessions[idx].clone();
                let meta = existing_metas.get(&normalized.external_id).cloned();
                let expected_existing_fp = meta.as_ref().map(|m| m.source_fingerprint.clone());
                let expected_state_sig = meta.as_ref().map_or((0, 0), |m| m.state_sig);
                let (sid_bytes, _) = split_session_id_for_storage(
                    &session.id,
                    &prep_source_id,
                    &session.external_id,
                );
                let hashes = existing_hashes.get(&sid_bytes).cloned().unwrap_or_default();
                let existing = existing_snapshots.get(&session.id).cloned();
                (
                    idx,
                    normalized,
                    session,
                    sid_bytes,
                    expected_existing_fp,
                    expected_state_sig,
                    hashes,
                    existing,
                )
            })
            .collect();

        let prepared_writes = tokio::task::spawn_blocking(move || {
            let mut out = Vec::with_capacity(prep_inputs.len());
            for (
                idx,
                normalized,
                session,
                sid_bytes,
                expected_existing_fp,
                expected_state_sig,
                hashes,
                existing_opt,
            ) in prep_inputs
            {
                let mut prepared = prepare_session_snapshot(
                    ConversationRecordKind::Session,
                    &prep_source_id,
                    &session.id,
                    &session.adapter_id,
                    normalized.execution_origin.as_deref(),
                    session.user_visible,
                    session.started_at.as_deref(),
                    session.updated_at.as_deref(),
                    &normalized.turns,
                    &prep_now,
                );
                let diff = if let Some((existing_fp, existing_turns)) = existing_opt {
                    preserve_qa_and_translations(
                        existing_fp.as_deref(),
                        session.source_fingerprint.as_deref(),
                        force_reparse,
                        &existing_turns,
                        &mut prepared,
                    );
                    compute_incremental_turn_diff(
                        ConversationRecordKind::Session,
                        &existing_turns,
                        prepared,
                    )
                } else {
                    compute_incremental_turn_diff_by_hash(
                        ConversationRecordKind::Session,
                        sid_bytes,
                        &session.id,
                        &hashes,
                        &prepared,
                    )
                    .unwrap_or_else(|_| IncrementalTurnDiff {
                        session_id: sid_bytes,
                        ..Default::default()
                    })
                };
                let last_cwd = derive_session_last_cwd(&normalized.turns);
                out.push(PreparedSessionWrite {
                    normalized_index: idx,
                    session,
                    expected_existing_fp,
                    expected_state_sig,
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
            match begin_immediate_with_retry(write_pool, 8).await {
                Ok(mut batch_tx) => {
                    let mut chunk_changed = Vec::new();
                    let mut chunk_skipped = 0usize;
                    let mut chunk_ok = true;

                    for item in micro_batch {
                        let tombstoned: Option<i64> = match sqlx::query_scalar(
                            "SELECT 1 FROM conversation_cleanup_tombstones \
                             WHERE source_id = ?1 AND external_id = ?2 LIMIT 1",
                        )
                        .bind(&item.session.source_id)
                        .bind(&item.session.external_id)
                        .fetch_optional(&mut *batch_tx)
                        .await
                        {
                            Ok(row) => row,
                            Err(err) => {
                                tracing::warn!(
                                    source_id = %source.id,
                                    session_id = %item.session.id,
                                    error = %err,
                                    "import micro-batch tombstone recheck failed; falling back to per-session tx"
                                );
                                chunk_ok = false;
                                break;
                            }
                        };
                        if tombstoned.is_some() {
                            chunk_skipped += 1;
                            continue;
                        }

                        let phase_b_cert =
                            match crate::sync::birth_certificates::get_birth_certificate_tx(
                                &mut batch_tx,
                                &item.session.adapter_id,
                                &item.session.external_id,
                            )
                            .await
                            {
                                Ok(cert) => cert,
                                Err(err) => {
                                    tracing::warn!(
                                        source_id = %source.id,
                                        session_id = %item.session.id,
                                        error = %err,
                                        "import micro-batch birth-certificate recheck failed; falling back to per-session tx"
                                    );
                                    chunk_ok = false;
                                    break;
                                }
                            };
                        if let Some(cert) = phase_b_cert {
                            if cert.disposition
                                == crate::sync::birth_certificates::BIRTH_DISPOSITION_DROP
                            {
                                chunk_skipped += 1;
                                continue;
                            }
                            if item.session.user_visible {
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
                                    Err(err) => {
                                        tracing::warn!(
                                            source_id = %source.id,
                                            session_id = %item.session.id,
                                            error = %err,
                                            "import micro-batch birth-certificate hide reload failed; falling back to per-session tx"
                                        );
                                        chunk_ok = false;
                                        break;
                                    }
                                }
                                continue;
                            }
                        }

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
                            Err(err) => {
                                tracing::warn!(
                                    source_id = %source.id,
                                    session_id = %item.session.id,
                                    error = %err,
                                    "import micro-batch fingerprint recheck failed; falling back to per-session tx"
                                );
                                chunk_ok = false;
                                break;
                            }
                        };
                        let current_state_sig = match current_session_state_signature_tx(
                            &mut batch_tx,
                            &item.session.id,
                        )
                        .await
                        {
                            Ok(sig) => sig,
                            Err(err) => {
                                tracing::warn!(
                                    source_id = %source.id,
                                    session_id = %item.session.id,
                                    error = %err,
                                    "import micro-batch state signature recheck failed; falling back to per-session tx"
                                );
                                chunk_ok = false;
                                break;
                            }
                        };
                        if force_reparse
                            || current_fp != item.expected_existing_fp
                            || matches!(item.expected_existing_fp, Some(None))
                            || current_state_sig != item.expected_state_sig
                        {
                            // Concurrent update, absent fingerprint, or force_reparse: safely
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
                                Err(err) => {
                                    tracing::warn!(
                                        source_id = %source.id,
                                        session_id = %item.session.id,
                                        error = %err,
                                        "import micro-batch inline reload failed; falling back to per-session tx"
                                    );
                                    chunk_ok = false;
                                    break;
                                }
                            }
                            continue;
                        }

                        let res: StoreResult<()> = async {
                            upsert_conversation_session_sqlx_tx(&mut batch_tx, &item.session)
                                .await?;
                            apply_incremental_session_snapshot_sqlx_tx(
                                &mut batch_tx,
                                ConversationRecordKind::Session,
                                &item.diff,
                            )
                            .await?;
                            if !item.session.user_visible {
                                crate::storage::skill_invocations::delete_session_skill_invocations_tx(
                                    &mut batch_tx,
                                    item.diff.session_id,
                                )
                                .await?;
                            }
                            update_conversation_session_last_cwd_sqlx_tx(
                                &mut batch_tx,
                                &item.session.id,
                                item.last_cwd.as_deref(),
                            )
                            .await?;
                            Ok(())
                        }
                        .await;
                        if let Err(err) = res {
                            tracing::warn!(
                                source_id = %source.id,
                                session_id = %item.session.id,
                                error = %err,
                                "import micro-batch write failed; falling back to per-session tx"
                            );
                            chunk_ok = false;
                            break;
                        }
                        chunk_changed.push(item.session.id.clone());
                    }

                    if chunk_ok && !chunk_changed.is_empty() {
                        let meta_res: StoreResult<()> = async {
                            asset_core::db::bump_state_revision_sqlx(
                                &mut batch_tx,
                                asset_core::contracts::StateDomain::Conversations,
                            )
                            .await?;
                            let revision = crate::search::state_repo::bump_conversation_search_source_revision_sqlx_tx(
                                &mut batch_tx,
                            )
                            .await?;
                            let event = DomainEvent::conversation_source_committed(
                                &sync_run_id,
                                &source.id,
                                revision,
                                chunk_changed.clone(),
                            );
                            let envelope =
                                event.to_outbox_envelope().map_err(StoreError::external)?;
                            asset_core::events::append_outbox_event_sqlx_tx(
                                &mut batch_tx,
                                &envelope,
                            )
                            .await?;
                            Ok(())
                        }
                        .await;
                        if let Err(err) = meta_res {
                            tracing::warn!(
                                source_id = %source.id,
                                error = %err,
                                "import micro-batch metadata bump failed; falling back to per-session tx"
                            );
                            chunk_ok = false;
                        }
                    }

                    if chunk_ok {
                        match batch_tx.commit().await {
                            Ok(()) => {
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
                            Err(err) => {
                                tracing::warn!(
                                    source_id = %source.id,
                                    error = %err,
                                    "import micro-batch commit failed; falling back to per-session tx"
                                );
                            }
                        }
                    }
                }
                Err(err) => {
                    tracing::warn!(
                        source_id = %source.id,
                        error = %err,
                        "import micro-batch BEGIN IMMEDIATE failed; falling back to per-session tx"
                    );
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
                            session_failures.push(crate::model::SessionSyncFailure {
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
                                    asset_core::db::bump_state_revision_sqlx(
                                        &mut tx,
                                        asset_core::contracts::StateDomain::Conversations,
                                    )
                                    .await?;
                                    let revision =
                                        crate::search::state_repo::bump_conversation_search_source_revision_sqlx_tx(
                                            &mut tx,
                                        )
                                        .await?;
                                    let event = DomainEvent::conversation_source_committed(
                                        &sync_run_id,
                                        &source.id,
                                        revision,
                                        vec![changed_id.clone()],
                                    );
                                    let envelope =
                                        event.to_outbox_envelope().map_err(StoreError::external)?;
                                    asset_core::events::append_outbox_event_sqlx_tx(
                                        &mut tx, &envelope,
                                    )
                                    .await?;
                                }
                                tx.commit().await.map_err(StoreError::external)?;
                                Ok(())
                            }
                            .await;
                            if let Err(err) = commit_res {
                                let sanitized = sanitize_store_sync_error_message(&err.to_string());
                                session_failures.push(crate::model::SessionSyncFailure {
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
                            session_failures.push(crate::model::SessionSyncFailure {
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
            asset_core::db::bump_state_revision_sqlx(
                &mut tx,
                asset_core::contracts::StateDomain::Conversations,
            )
            .await?;
            let revision =
                crate::search::state_repo::bump_conversation_search_source_revision_sqlx_tx(
                    &mut tx,
                )
                .await?;
            let event = DomainEvent::conversation_source_committed(
                &sync_run_id,
                &source.id,
                revision,
                missing_ids,
            );
            let envelope = event.to_outbox_envelope().map_err(StoreError::external)?;
            asset_core::events::append_outbox_event_sqlx_tx(&mut tx, &envelope).await?;
        }
        tx.commit().await.map_err(StoreError::external)?;
    }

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
    let home_paths = asset_core::host::host_home_env_paths();
    let home_refs: Vec<&str> = home_paths.iter().map(String::as_str).collect();
    crate::model::sanitize_sync_error_message(message, &home_refs)
}
