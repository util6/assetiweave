use super::import_stream::ConversationStreamImporter;
use super::*;
use crate::model::id::SessionIdBytes;
use crate::model::ConversationSession;
use crate::model::ConversationStream;
use crate::model::NormalizedConversationSession;
use crate::storage::snapshot_incremental::IncrementalTurnDiff;
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use sqlx::Row;
use sqlx::Sqlite;
use sqlx::SqlitePool;
use std::collections::BTreeSet;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone)]
pub(super) struct ExistingSessionMeta {
    pub(super) session_id: SessionIdBytes,
    pub(super) source_fingerprint: Option<String>,
    pub(super) user_visible: bool,
    pub(super) state_sig: (i64, i64),
}

pub(super) struct PreparedSessionWrite {
    pub(super) normalized_index: usize,
    pub(super) session: ConversationSession,
    pub(super) expected_existing_fp: Option<Option<String>>,
    pub(super) expected_state_sig: (i64, i64),
    pub(super) flipped_visible: bool,
    pub(super) diff: IncrementalTurnDiff,
    pub(super) last_cwd: Option<String>,
}

pub(super) async fn load_existing_session_meta_batch_conn(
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
        "SELECT session_id, external_id, source_fingerprint, user_visible, turn_count, \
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
        let user_visible: i64 = row.try_get("user_visible").map_err(StoreError::external)?;
        let turn_count: i64 = row.try_get("turn_count").map_err(StoreError::external)?;
        let payload_chars: i64 = row.try_get("payload_chars").map_err(StoreError::external)?;
        out.insert(
            external_id,
            ExistingSessionMeta {
                session_id,
                source_fingerprint,
                user_visible: user_visible != 0,
                state_sig: (turn_count, payload_chars),
            },
        );
    }
    Ok(out)
}

pub(super) async fn load_sessions_with_usage_batch_conn(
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

pub(super) async fn current_session_state_signature_tx(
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

/// Two-phase import (#489): delegates to [`ConversationStreamImporter`] so batch
/// and streaming sync paths share one implementation.
#[allow(clippy::too_many_arguments)]
pub async fn import_conversation_sessions_advanced_with_pools_sqlx(
    read_pool: &SqlitePool,
    write_pool: &SqlitePool,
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
    ensure_sync_import_active(cancellation)?;
    on_progress(0, sessions.len());
    let mut importer = ConversationStreamImporter::new(
        read_pool,
        write_pool,
        source,
        adapter_content_hash,
        card_contract_version,
        payload_policy_version,
        projection_version,
        sync_mode,
        dry_run,
    );
    importer.push_failures(session_failures);
    importer.push_warnings(session_warnings);
    importer
        .import_batch(sessions, cancellation, on_progress)
        .await?;
    importer
        .finalize(discovered_external_ids, cancellation)
        .await
}

pub(super) fn sanitize_store_sync_error_message(message: &str) -> String {
    let home_paths = asset_core::host::host_home_env_paths();
    let home_refs: Vec<&str> = home_paths.iter().map(String::as_str).collect();
    crate::model::sanitize_sync_error_message(message, &home_refs)
}
