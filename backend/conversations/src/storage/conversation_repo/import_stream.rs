//! Streaming two-phase conversation session batch importer (ADR-0023 / #489 / Q7).
//!
//! Commits sessions in bounded micro-batches as soon as they are read so long full-rescan
//! syncs flush progress incrementally to SQLite and keep resident memory bounded.
//! Missing-session reconciliation and cursor completion ONLY execute in `finalize()`
//! when the full run completes without cancellation.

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

use super::import_advanced::{
    current_session_state_signature_tx, load_existing_session_meta_batch_conn,
    load_sessions_with_usage_batch_conn, sanitize_store_sync_error_message, ExistingSessionMeta,
    PreparedSessionWrite,
};
use super::import_prune::mark_missing_conversation_sessions_sqlx_tx;
use super::import_single::import_single_session_sqlx_tx;
use super::*;
use crate::model::id::split_session_id_for_storage;
use crate::storage::snapshot::{prepare_session_snapshot, preserve_qa_and_translations};
use crate::storage::snapshot_incremental::{
    apply_incremental_session_snapshot_sqlx_tx, compute_incremental_turn_diff,
    compute_incremental_turn_diff_by_hash, load_cleanup_tombstones_batch_conn,
    load_existing_session_snapshots_batch_conn, load_existing_turn_hashes_batch_conn,
    IncrementalTurnDiff,
};
use std::collections::{HashMap, HashSet};

const PHASE_A_PREP_CHUNK_SIZE: usize = 25;
const MICRO_BATCH_MAX_SESSIONS: usize = 10;
const MICRO_BATCH_MAX_MUTATED_TURNS: usize = 80;

pub struct ConversationStreamImporter<'a> {
    read_pool: &'a SqlitePool,
    write_pool: &'a SqlitePool,
    source: &'a ConversationStream,
    adapter_content_hash: Option<&'a str>,
    card_contract_version: Option<u32>,
    payload_policy_version: u32,
    projection_version: Option<u32>,
    sync_mode: crate::model::ConversationSyncMode,
    dry_run: bool,
    now: String,
    sync_run_id: String,
    force_reparse: bool,
    initialized: bool,
    skipped_session_count: usize,
    changed_session_count: usize,
    total_session_count: usize,
    total_turn_count: usize,
    succeeded_external_ids: Vec<String>,
    seen_incoming_session_ids: BTreeSet<String>,
    session_failures: Vec<crate::model::SessionSyncFailure>,
    session_warnings: Vec<crate::model::SessionSyncWarning>,
}

impl<'a> ConversationStreamImporter<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        read_pool: &'a SqlitePool,
        write_pool: &'a SqlitePool,
        source: &'a ConversationStream,
        adapter_content_hash: Option<&'a str>,
        card_contract_version: Option<u32>,
        payload_policy_version: u32,
        projection_version: Option<u32>,
        sync_mode: crate::model::ConversationSyncMode,
        dry_run: bool,
    ) -> Self {
        let now = Utc::now().to_rfc3339();
        let sync_run_id = stable_id("conversation-sync", &[&source.id, &now]);
        Self {
            read_pool,
            write_pool,
            source,
            adapter_content_hash,
            card_contract_version,
            payload_policy_version,
            projection_version,
            sync_mode,
            dry_run,
            now,
            sync_run_id,
            force_reparse: matches!(sync_mode, crate::model::ConversationSyncMode::Full),
            initialized: false,
            skipped_session_count: 0,
            changed_session_count: 0,
            total_session_count: 0,
            total_turn_count: 0,
            succeeded_external_ids: Vec::new(),
            seen_incoming_session_ids: BTreeSet::new(),
            session_failures: Vec::new(),
            session_warnings: Vec::new(),
        }
    }

    pub fn push_failure(&mut self, failure: crate::model::SessionSyncFailure) {
        self.seen_incoming_session_ids.insert(stable_id(
            "conversation-session",
            &[&self.source.id, &failure.session_external_id],
        ));
        self.session_failures.push(failure);
    }

    pub fn push_failures(
        &mut self,
        failures: impl IntoIterator<Item = crate::model::SessionSyncFailure>,
    ) {
        for failure in failures {
            self.push_failure(failure);
        }
    }

    pub fn push_warnings(
        &mut self,
        warnings: impl IntoIterator<Item = crate::model::SessionSyncWarning>,
    ) {
        self.session_warnings.extend(warnings);
    }

    async fn ensure_initialized(&mut self) -> StoreResult<()> {
        if self.initialized || self.dry_run {
            self.initialized = true;
            return Ok(());
        }
        let stored_contract =
            load_conversation_sync_cursor_sqlx(self.read_pool, &self.source.id).await?;
        let (stored_card, stored_policy, stored_proj) = match stored_contract {
            Some(cursor) => (
                cursor.synced_card_contract_version,
                cursor.synced_payload_policy_version,
                cursor.synced_projection_version,
            ),
            None => (None, None, None),
        };
        let contract_drifted = stored_policy != Some(i64::from(self.payload_policy_version))
            || stored_card != self.card_contract_version.map(i64::from)
            || stored_proj != self.projection_version.map(i64::from);
        self.force_reparse =
            matches!(self.sync_mode, crate::model::ConversationSyncMode::Full) || contract_drifted;
        self.initialized = true;
        Ok(())
    }

    pub async fn import_batch(
        &mut self,
        sessions: &[NormalizedConversationSession],
        cancellation: Option<&tokio_util::sync::CancellationToken>,
        on_progress: &mut impl FnMut(usize, usize),
    ) -> StoreResult<()> {
        if sessions.is_empty() {
            return Ok(());
        }
        ensure_sync_import_active(cancellation)?;
        self.ensure_initialized().await?;
        self.total_session_count += sessions.len();
        self.total_turn_count += sessions.iter().map(|s| s.turns.len()).sum::<usize>();
        for session in sessions {
            self.seen_incoming_session_ids.insert(stable_id(
                "conversation-session",
                &[&self.source.id, &session.external_id],
            ));
        }

        if self.dry_run {
            on_progress(self.total_session_count, self.total_session_count);
            return Ok(());
        }

        let mut batch_completed = self.total_session_count - sessions.len();
        let force_reparse = self.force_reparse;

        for chunk in sessions.chunks(PHASE_A_PREP_CHUNK_SIZE) {
            ensure_sync_import_active(cancellation)?;

            let mut built_sessions = Vec::with_capacity(chunk.len());
            let mut external_ids = Vec::with_capacity(chunk.len());
            for normalized in chunk {
                let session =
                    conversation_session_from_normalized(self.source, normalized, &self.now);
                external_ids.push(normalized.external_id.clone());
                built_sessions.push(session);
            }

            let mut read_snap = asset_core::db::begin_read_snapshot(self.read_pool).await?;
            let tombstones =
                load_cleanup_tombstones_batch_conn(&mut read_snap, &self.source.id, &external_ids)
                    .await?;
            let birth_certs = crate::sync::birth_certificates::load_birth_certificates_batch_conn(
                &mut read_snap,
                &self.source.adapter_id,
                &external_ids,
            )
            .await?;
            let existing_metas = load_existing_session_meta_batch_conn(
                &mut read_snap,
                &self.source.id,
                &external_ids,
            )
            .await?;

            let mut candidate_indices = Vec::new();
            let mut candidate_bin_ids = Vec::new();
            for (idx, (normalized, session)) in
                chunk.iter().zip(built_sessions.iter_mut()).enumerate()
            {
                if let Some(cert) = birth_certs.get(&normalized.external_id) {
                    if cert.disposition == crate::sync::birth_certificates::BIRTH_DISPOSITION_DROP {
                        self.skipped_session_count += 1;
                        self.succeeded_external_ids
                            .push(normalized.external_id.clone());
                        batch_completed += 1;
                        on_progress(batch_completed, self.total_session_count);
                        continue;
                    }
                    crate::sync::birth_certificates::apply_birth_certificate_to_session(
                        session, cert,
                    );
                }
                if is_droppable_internal_session(normalized, session)
                    || tombstones.contains(&normalized.external_id)
                {
                    self.skipped_session_count += 1;
                    self.succeeded_external_ids
                        .push(normalized.external_id.clone());
                    batch_completed += 1;
                    on_progress(batch_completed, self.total_session_count);
                    continue;
                }
                if !force_reparse {
                    if let (Some(discovered), Some(meta)) = (
                        session.source_fingerprint.as_deref(),
                        existing_metas.get(&normalized.external_id),
                    ) {
                        if meta.source_fingerprint.as_deref() == Some(discovered) {
                            self.skipped_session_count += 1;
                            self.succeeded_external_ids
                                .push(normalized.external_id.clone());
                            batch_completed += 1;
                            on_progress(batch_completed, self.total_session_count);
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

            let prep_source_id = self.source.id.clone();
            let prep_now = self.now.clone();
            let prep_inputs: Vec<_> = candidate_indices
                .into_iter()
                .map(|idx| {
                    let normalized = chunk[idx].clone();
                    let session = built_sessions[idx].clone();
                    let meta: Option<ExistingSessionMeta> =
                        existing_metas.get(&normalized.external_id).cloned();
                    let (sid_bytes, _) = split_session_id_for_storage(
                        &session.id,
                        &prep_source_id,
                        &session.external_id,
                    );
                    let hashes = existing_hashes.get(&sid_bytes).cloned().unwrap_or_default();
                    let existing = existing_snapshots.get(&session.id).cloned();
                    (idx, normalized, session, sid_bytes, meta, hashes, existing)
                })
                .collect();

            let prepared_writes = tokio::task::spawn_blocking(move || {
                let mut out = Vec::with_capacity(prep_inputs.len());
                for (idx, normalized, session, sid_bytes, meta, hashes, existing_opt) in prep_inputs
                {
                    let expected_existing_fp = meta.as_ref().map(|m| m.source_fingerprint.clone());
                    let expected_state_sig = meta.as_ref().map_or((0, 0), |m| m.state_sig);
                    let flipped_visible =
                        session.user_visible && meta.as_ref().is_some_and(|m| !m.user_visible);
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
                        flipped_visible,
                        diff,
                        last_cwd,
                    });
                }
                out
            })
            .await
            .map_err(|err| StoreError::external(format!("prepare batch task failed: {err}")))?;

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
                if let Ok(mut batch_tx) = begin_immediate_with_retry(self.write_pool, 8).await {
                    let mut chunk_changed = Vec::new();
                    let mut chunk_skipped = 0usize;
                    let mut chunk_ok = true;

                    for item in micro_batch {
                        let tombstoned: Option<i64> = sqlx::query_scalar(
                            "SELECT 1 FROM conversation_cleanup_tombstones \
                             WHERE source_id = ?1 AND external_id = ?2 LIMIT 1",
                        )
                        .bind(&item.session.source_id)
                        .bind(&item.session.external_id)
                        .fetch_optional(&mut *batch_tx)
                        .await
                        .unwrap_or_else(|err| {
                            tracing::warn!(source_id = %self.source.id, error = %err, "tombstone recheck failed");
                            chunk_ok = false;
                            None
                        });
                        if !chunk_ok {
                            break;
                        }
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
                                Err(_) => {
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
                                    self.source,
                                    normalized,
                                    &item.session,
                                    &self.now,
                                    &self.sync_run_id,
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
                            Err(_) => {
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
                            Err(_) => {
                                chunk_ok = false;
                                break;
                            }
                        };
                        if force_reparse
                            || item.flipped_visible
                            || current_fp != item.expected_existing_fp
                            || matches!(item.expected_existing_fp, Some(None))
                            || current_state_sig != item.expected_state_sig
                        {
                            let normalized = &chunk[item.normalized_index];
                            match import_single_session_sqlx_tx(
                                &mut batch_tx,
                                self.source,
                                normalized,
                                &item.session,
                                &self.now,
                                &self.sync_run_id,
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
                            upsert_conversation_session_sqlx_tx(&mut batch_tx, &item.session)
                                .await?;
                            apply_incremental_session_snapshot_sqlx_tx(
                                &mut batch_tx,
                                ConversationRecordKind::Session,
                                &item.diff,
                            )
                            .await?;
                            crate::storage::skill_invocations::delete_if_hidden_tx(
                                &mut batch_tx,
                                item.diff.session_id,
                                item.session.user_visible,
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
                            asset_core::db::bump_state_revision_sqlx(
                                &mut batch_tx,
                                asset_core::contracts::StateDomain::Conversations,
                            )
                            .await?;
                            let revision =
                                crate::search::state_repo::bump_conversation_search_source_revision_sqlx_tx(
                                    &mut batch_tx,
                                )
                                .await?;
                            let event = DomainEvent::conversation_source_committed(
                                &self.sync_run_id,
                                &self.source.id,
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
                        if meta_res.is_err() {
                            chunk_ok = false;
                        }
                    }

                    if chunk_ok && batch_tx.commit().await.is_ok() {
                        batch_success = true;
                        self.changed_session_count += chunk_changed.len();
                        self.skipped_session_count += chunk_skipped;
                        for item in micro_batch {
                            self.succeeded_external_ids
                                .push(item.session.external_id.clone());
                        }
                        batch_completed += micro_batch.len();
                        on_progress(batch_completed, self.total_session_count);
                        tokio::task::yield_now().await;
                    }
                }

                if !batch_success {
                    for item in micro_batch {
                        ensure_sync_import_active(cancellation)?;
                        let normalized = &chunk[item.normalized_index];
                        let mut tx = match begin_immediate_with_retry(self.write_pool, 8).await {
                            Ok(tx) => tx,
                            Err(err) => {
                                self.session_failures
                                    .push(crate::model::SessionSyncFailure {
                                        session_external_id: normalized.external_id.clone(),
                                        stage: "storage".to_string(),
                                        error_code: "transaction_begin_failed".to_string(),
                                        error_message: sanitize_store_sync_error_message(
                                            &err.to_string(),
                                        ),
                                        retryable: true,
                                    });
                                let _ = record_conversation_session_failure_sqlx(
                                    self.write_pool,
                                    &self.source.id,
                                    "session",
                                    &normalized.external_id,
                                )
                                .await;
                                batch_completed += 1;
                                on_progress(batch_completed, self.total_session_count);
                                continue;
                            }
                        };

                        match import_single_session_sqlx_tx(
                            &mut tx,
                            self.source,
                            normalized,
                            &item.session,
                            &self.now,
                            &self.sync_run_id,
                            force_reparse,
                        )
                        .await
                        {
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
                                            &self.sync_run_id,
                                            &self.source.id,
                                            revision,
                                            vec![changed_id.clone()],
                                        );
                                        let envelope = event
                                            .to_outbox_envelope()
                                            .map_err(StoreError::external)?;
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
                                    self.session_failures
                                        .push(crate::model::SessionSyncFailure {
                                            session_external_id: normalized.external_id.clone(),
                                            stage: "storage".to_string(),
                                            error_code: "transaction_commit_failed".to_string(),
                                            error_message: sanitize_store_sync_error_message(
                                                &err.to_string(),
                                            ),
                                            retryable: true,
                                        });
                                } else {
                                    self.succeeded_external_ids
                                        .push(normalized.external_id.clone());
                                    if changed_opt.is_some() {
                                        self.changed_session_count += 1;
                                    } else {
                                        self.skipped_session_count += 1;
                                    }
                                }
                            }
                            Err(err) => {
                                self.session_failures
                                    .push(crate::model::SessionSyncFailure {
                                        session_external_id: item.session.external_id.clone(),
                                        stage: "storage".to_string(),
                                        error_code: "storage_error".to_string(),
                                        error_message: sanitize_store_sync_error_message(
                                            &err.to_string(),
                                        ),
                                        retryable: true,
                                    });
                                let _ = record_conversation_session_failure_sqlx(
                                    self.write_pool,
                                    &self.source.id,
                                    "session",
                                    &item.session.external_id,
                                )
                                .await;
                            }
                        }
                        batch_completed += 1;
                        on_progress(batch_completed, self.total_session_count);
                    }
                }
            }
        }

        Ok(())
    }

    pub async fn finalize(
        mut self,
        discovered_external_ids: Option<&BTreeSet<String>>,
        cancellation: Option<&tokio_util::sync::CancellationToken>,
    ) -> StoreResult<ConversationImportResult> {
        let initial_failed_count = self.session_failures.len();
        if self.dry_run {
            let status = if !self.session_failures.is_empty() {
                if self.total_session_count > 0 {
                    ConversationSyncStatus::PartialSuccess
                } else {
                    ConversationSyncStatus::Failed
                }
            } else {
                ConversationSyncStatus::Completed
            };
            return Ok(ConversationImportResult {
                source_id: self.source.id.clone(),
                adapter_id: self.source.adapter_id.clone(),
                dry_run: true,
                sync_run_id: None,
                session_count: self.total_session_count + initial_failed_count,
                skipped_session_count: 0,
                changed_session_count: 0,
                failed_session_count: initial_failed_count,
                turn_count: self.total_turn_count,
                warning_count: self.session_warnings.len(),
                warnings: self
                    .session_warnings
                    .iter()
                    .map(|w| w.message.clone())
                    .collect(),
                session_failures: self.session_failures,
                session_warnings: self.session_warnings,
                status,
                succeeded_external_ids: Vec::new(),
            });
        }

        self.ensure_initialized().await?;
        for failure in &self.session_failures {
            let _ = record_conversation_session_failure_sqlx(
                self.write_pool,
                &self.source.id,
                "session",
                &failure.session_external_id,
            )
            .await;
        }

        let mut incoming_session_ids = self.seen_incoming_session_ids;
        if let Some(discovered) = discovered_external_ids {
            for ext_id in discovered {
                incoming_session_ids.insert(stable_id(
                    "conversation-session",
                    &[&self.source.id, ext_id],
                ));
            }
        }

        let is_cancelled =
            cancellation.is_some_and(tokio_util::sync::CancellationToken::is_cancelled);
        if !is_cancelled && self.sync_mode.reconciles_missing_sessions() {
            let mut tx = begin_immediate_with_retry(self.write_pool, 8).await?;
            let missing_ids = mark_missing_conversation_sessions_sqlx_tx(
                &mut tx,
                &self.source.id,
                &incoming_session_ids,
                &self.sync_run_id,
                &self.now,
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
                    &self.sync_run_id,
                    &self.source.id,
                    revision,
                    missing_ids,
                );
                let envelope = event.to_outbox_envelope().map_err(StoreError::external)?;
                asset_core::events::append_outbox_event_sqlx_tx(&mut tx, &envelope).await?;
            }
            tx.commit().await.map_err(StoreError::external)?;
        }

        let total_failed = self.session_failures.len();
        let status = if is_cancelled {
            ConversationSyncStatus::Cancelled
        } else if total_failed > 0 {
            if self.changed_session_count > 0 || self.skipped_session_count > 0 {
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

        let mut final_tx = begin_immediate_with_retry(self.write_pool, 8).await?;
        record_conversation_sync_completion_sqlx_tx(
            &mut final_tx,
            ConversationStreamRef::new(&self.source.id, &self.source.adapter_id),
            &self.now,
            status_str,
            ConversationSyncContract {
                adapter_content_hash: self.adapter_content_hash,
                card_contract_version: self.card_contract_version,
                payload_policy_version: self.payload_policy_version,
                projection_version: self.projection_version,
            },
        )
        .await?;
        final_tx.commit().await.map_err(StoreError::external)?;

        let warnings = self
            .session_warnings
            .iter()
            .map(|w| w.message.clone())
            .collect();
        Ok(ConversationImportResult {
            source_id: self.source.id.clone(),
            adapter_id: self.source.adapter_id.clone(),
            dry_run: false,
            sync_run_id: Some(self.sync_run_id),
            session_count: self.total_session_count + initial_failed_count,
            skipped_session_count: self.skipped_session_count,
            changed_session_count: self.changed_session_count,
            failed_session_count: total_failed,
            turn_count: self.total_turn_count,
            warning_count: self.session_warnings.len(),
            warnings,
            session_failures: self.session_failures,
            session_warnings: self.session_warnings,
            status,
            succeeded_external_ids: self.succeeded_external_ids,
        })
    }
}
