//! One-shot safe convergence migration from legacy `conversation_*` / `web_record_*`
//! text-PK tables to the 3-tier `BLOB(16)` schema (#492).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use chrono::Utc;
use sqlx::{AssertSqlSafe, Row, Sqlite, SqliteConnection, SqlitePool, Transaction};

use super::turn_write::{
    insert_three_tier_turn_tx, prepare_three_tier_turn, refresh_session_hot_stats_tx,
};
use super::ThreeTierTables;
use crate::backend::domain::conversations::id::{
    derive_session_id_parts, derive_turn_id, format_canonical_session_id,
    split_session_id_for_storage, SessionIdBytes, SessionIdTail,
};
use crate::backend::domain::conversations::stream_id::{
    normalize_polluted_chatgpt_web_source_id_with_os_usernames,
    CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID,
};
use crate::backend::domain::conversations::triad::{TriadPart, TurnProcess};
use crate::backend::domain::conversations::{ConversationRecordKind, ConversationTurn, TurnUsage};
use crate::backend::store::conversations::snapshot::{
    fold_part_attrs_paths, fold_turn_process_paths, PreparedTurn,
};
use crate::backend::store::database::{begin_immediate, table_exists};
use crate::backend::store::{StoreError, StoreResult};

const MIGRATION_VERSION_492: i64 = 20261221000001;
const SESSION_CHUNK_SIZE: usize = 100;

fn is_file_backed_db(db_path: &Path) -> bool {
    !db_path.as_os_str().is_empty()
        && db_path != Path::new(":memory:")
        && !db_path.to_string_lossy().starts_with("file:")
        && db_path.is_file()
}

fn verify_sqlite_header(path: &Path) -> bool {
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let mut header = [0u8; 16];
    file.read_exact(&mut header).is_ok() && &header == b"SQLite format 3\0"
}

fn choose_backup_path(db_path: &Path) -> PathBuf {
    let mut default_bak = db_path.as_os_str().to_os_string();
    default_bak.push(".bak");
    let candidate = PathBuf::from(default_bak);
    if !candidate.exists() {
        return candidate;
    }
    let ts = Utc::now().format("%Y%m%d%H%M%S");
    let mut stamped = db_path.as_os_str().to_os_string();
    stamped.push(format!(".{ts}.bak"));
    PathBuf::from(stamped)
}

/// Creates a verified `.bak` snapshot before applying migration `20261221000001`
/// on any non-empty legacy on-disk database.
pub(crate) async fn maybe_create_pre_492_backup(
    db_path: &Path,
    pool: &SqlitePool,
) -> StoreResult<Option<PathBuf>> {
    if !is_file_backed_db(db_path) {
        return Ok(None);
    }
    if table_exists(pool, "_sqlx_migrations").await? {
        let already: Option<i64> =
            sqlx::query_scalar("SELECT 1 FROM _sqlx_migrations WHERE version = ?1 LIMIT 1")
                .bind(MIGRATION_VERSION_492)
                .fetch_optional(pool)
                .await
                .map_err(StoreError::external)?;
        if already.is_some() {
            return Ok(None);
        }
    }
    let mut has_data = false;
    for table in ["conversation_sessions", "web_record_sessions"] {
        if table_exists(pool, table).await? {
            let count: i64 =
                sqlx::query_scalar(AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
                    .fetch_one(pool)
                    .await
                    .map_err(StoreError::external)?;
            if count > 0 {
                has_data = true;
                break;
            }
        }
    }
    if !has_data {
        return Ok(None);
    }

    let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(pool)
        .await;
    let backup_path = choose_backup_path(db_path);
    let mut tmp_os = backup_path.as_os_str().to_os_string();
    tmp_os.push(".tmp");
    let tmp_path = PathBuf::from(tmp_os);
    if tmp_path.exists() {
        let _ = fs::remove_file(&tmp_path);
    }
    fs::copy(db_path, &tmp_path).map_err(|err| {
        StoreError::external(format!(
            "failed to copy pre-#492 backup {}: {err}",
            tmp_path.display()
        ))
    })?;
    if !verify_sqlite_header(&tmp_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(StoreError::external(
            "pre-#492 backup failed SQLite header verification",
        ));
    }
    fs::rename(&tmp_path, &backup_path).map_err(|err| {
        let _ = fs::remove_file(&tmp_path);
        StoreError::external(format!(
            "failed to finalize pre-#492 backup {}: {err}",
            backup_path.display()
        ))
    })?;
    tracing::info!(
        backup = %backup_path.display(),
        "created pre-#492 SQLite backup before 3-tier schema convergence"
    );
    Ok(Some(backup_path))
}


/// Hook invoked inside the convergence transaction after polluted ChatGPT web
/// source ids are normalized, so other domains can rebind their own rows
/// atomically without this module knowing their tables.
#[async_trait::async_trait]
pub trait SourceIdRebindHook: Send + Sync {
    async fn on_chatgpt_sources_rebound(
        &self,
        conn: &mut SqliteConnection,
        old_source_ids: &HashSet<String>,
        canonical_source_id: &str,
    ) -> StoreResult<()>;
}

struct LegacySessionMeta {
    old_id: String,
    session_id: SessionIdBytes,
    tail: SessionIdTail,
    canonical_id: String,
    adapter_id: String,
    execution_purpose: Option<String>,
    source_id: String,
    external_id: String,
    sort_stamp: (String, String),
}

async fn drop_legacy_staging_tables(tx: &mut Transaction<'_, Sqlite>) -> StoreResult<()> {
    for table in [
        "_legacy_v1_conversation_parts",
        "_legacy_v1_conversation_turns",
        "_legacy_v1_conversation_sessions",
        "_legacy_v1_web_record_parts",
        "_legacy_v1_web_record_turns",
        "_legacy_v1_web_record_sessions",
    ] {
        sqlx::query(AssertSqlSafe(format!("DROP TABLE IF EXISTS {table}")))
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
    }
    Ok(())
}

/// Migrates staged `_legacy_v1_*` tables into the converged 3-tier schema,
/// normalizes polluted `chatgpt-web` source IDs, drops legacy staging tables,
/// checks FK integrity, and compacts the database file.
pub(crate) async fn converge_legacy_conversation_tables(
    db_path: &Path,
    pool: &SqlitePool,
    on_chatgpt_sources_rebound: Option<&dyn SourceIdRebindHook>,
) -> StoreResult<bool> {
    let has_conv = table_exists(pool, "_legacy_v1_conversation_sessions").await?;
    let has_web = table_exists(pool, "_legacy_v1_web_record_sessions").await?;
    if !has_conv && !has_web {
        return Ok(false);
    }

    let conv_count: i64 = if has_conv {
        sqlx::query_scalar("SELECT COUNT(*) FROM _legacy_v1_conversation_sessions")
            .fetch_one(pool)
            .await
            .map_err(StoreError::external)?
    } else {
        0
    };
    let web_count: i64 = if has_web {
        sqlx::query_scalar("SELECT COUNT(*) FROM _legacy_v1_web_record_sessions")
            .fetch_one(pool)
            .await
            .map_err(StoreError::external)?
    } else {
        0
    };

    if conv_count == 0 && web_count == 0 {
        let mut tx = begin_immediate(pool).await?;
        drop_legacy_staging_tables(&mut tx).await?;
        tx.commit().await.map_err(StoreError::external)?;
        return Ok(false);
    }

    let mut tx = begin_immediate(pool).await?;
    let polluted_sources = collect_and_normalize_polluted_chatgpt_streams(&mut tx).await?;
    if let Some(hook) = on_chatgpt_sources_rebound {
        hook.on_chatgpt_sources_rebound(
            &mut tx,
            &polluted_sources,
            CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID,
        )
        .await?;
    }
    if has_conv && conv_count > 0 {
        migrate_conversation_family(&mut tx, &polluted_sources).await?;
    }
    if has_web && web_count > 0 {
        migrate_web_record_family(&mut tx, &polluted_sources).await?;
    }
    normalize_polluted_tombstones(&mut tx, &polluted_sources).await?;
    drop_legacy_staging_tables(&mut tx).await?;
    crate::backend::store::bump_state_revision_sqlx(
        &mut tx,
        crate::backend::domain::StateDomain::Conversations,
    )
    .await?;
    tx.commit().await.map_err(StoreError::external)?;

    // Post-commit mandatory integrity checks and space reclamation.
    verify_foreign_keys_clean(pool).await?;
    if is_file_backed_db(db_path) {
        let mut conn = pool.acquire().await.map_err(StoreError::external)?;
        let _ = sqlx::query("PRAGMA auto_vacuum = INCREMENTAL")
            .execute(&mut *conn)
            .await;
        sqlx::query("VACUUM")
            .execute(&mut *conn)
            .await
            .map_err(StoreError::external)?;
        let _ = sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&mut *conn)
            .await;
        let check: String = sqlx::query_scalar("PRAGMA integrity_check")
            .fetch_one(&mut *conn)
            .await
            .map_err(StoreError::external)?;
        if check != "ok" {
            return Err(StoreError::Validation(format!(
                "post-#492 PRAGMA integrity_check failed: {check}"
            )));
        }
    }
    Ok(true)
}

async fn verify_foreign_keys_clean(pool: &SqlitePool) -> StoreResult<()> {
    let violations = sqlx::query("PRAGMA foreign_key_check")
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;
    if !violations.is_empty() {
        let sample: Vec<String> = violations
            .iter()
            .take(5)
            .map(|r| {
                let tbl: String = r.try_get(0).unwrap_or_default();
                let parent: String = r.try_get(2).unwrap_or_default();
                format!("{tbl}->{parent}")
            })
            .collect();
        return Err(StoreError::Validation(format!(
            "post-#492 PRAGMA foreign_key_check failed with {} violation(s): {}",
            violations.len(),
            sample.join(", ")
        )));
    }
    Ok(())
}

type LegacyStreamRow = (
    String,
    String,
    String,
    String,
    String,
    Option<String>,
    String,
    String,
);

async fn collect_and_normalize_polluted_chatgpt_streams(
    tx: &mut Transaction<'_, Sqlite>,
) -> StoreResult<HashSet<String>> {
    let usernames = crate::backend::store::conversations::host_os_usernames();
    let os_usernames: Vec<&str> = usernames.iter().map(String::as_str).collect();
    let mut polluted = HashSet::new();
    let stream_rows: Vec<LegacyStreamRow> = sqlx::query_as(
        "SELECT id, adapter_id, name, kind, location, config_json, created_at, updated_at \
             FROM conversation_streams WHERE adapter_id = 'chatgpt-web'",
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    let canonical = CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID;
    let has_canonical: Option<i64> =
        sqlx::query_scalar("SELECT 1 FROM conversation_streams WHERE id = ?1 LIMIT 1")
            .bind(canonical)
            .fetch_optional(&mut **tx)
            .await
            .map_err(StoreError::external)?;
    let mut canonical_present = has_canonical.is_some();

    for (id, adapter_id, name, kind, location, config_json, created_at, updated_at) in stream_rows {
        if normalize_polluted_chatgpt_web_source_id_with_os_usernames(
            &adapter_id,
            &id,
            &os_usernames,
        )
        .is_none()
        {
            continue;
        }
        polluted.insert(id.clone());
        if !canonical_present {
            sqlx::query(
                "INSERT INTO conversation_streams \
                 (id, adapter_id, name, kind, location, config_json, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .bind(canonical)
            .bind(&adapter_id)
            .bind(&name)
            .bind(&kind)
            .bind(&location)
            .bind(&config_json)
            .bind(&created_at)
            .bind(&updated_at)
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
            canonical_present = true;
        }
        sqlx::query("DELETE FROM conversation_streams WHERE id = ?1")
            .bind(&id)
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
    }

    let cursor_rows: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT stream_key, adapter_id, last_synced_at \
         FROM conversation_sync_cursors WHERE adapter_id = 'chatgpt-web'",
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    for (stream_key, adapter_id, last_synced_at) in cursor_rows {
        if normalize_polluted_chatgpt_web_source_id_with_os_usernames(
            &adapter_id,
            &stream_key,
            &os_usernames,
        )
        .is_none()
        {
            continue;
        }
        polluted.insert(stream_key.clone());
        let existing_canonical: Option<Option<String>> = sqlx::query_scalar(
            "SELECT last_synced_at FROM conversation_sync_cursors WHERE stream_key = ?1",
        )
        .bind(canonical)
        .fetch_optional(&mut **tx)
        .await
        .map_err(StoreError::external)?;
        match existing_canonical {
            None => {
                sqlx::query(
                    "UPDATE conversation_sync_cursors SET stream_key = ?1 WHERE stream_key = ?2",
                )
                .bind(canonical)
                .bind(&stream_key)
                .execute(&mut **tx)
                .await
                .map_err(StoreError::external)?;
            }
            Some(existing_ts) => {
                if last_synced_at.as_deref() > existing_ts.as_deref() {
                    sqlx::query("DELETE FROM conversation_sync_cursors WHERE stream_key = ?1")
                        .bind(canonical)
                        .execute(&mut **tx)
                        .await
                        .map_err(StoreError::external)?;
                    sqlx::query(
                        "UPDATE conversation_sync_cursors SET stream_key = ?1 WHERE stream_key = ?2",
                    )
                    .bind(canonical)
                    .bind(&stream_key)
                    .execute(&mut **tx)
                    .await
                    .map_err(StoreError::external)?;
                } else {
                    sqlx::query("DELETE FROM conversation_sync_cursors WHERE stream_key = ?1")
                        .bind(&stream_key)
                        .execute(&mut **tx)
                        .await
                        .map_err(StoreError::external)?;
                }
            }
        }
    }

    Ok(polluted)
}

async fn normalize_polluted_tombstones(
    tx: &mut Transaction<'_, Sqlite>,
    polluted_sources: &HashSet<String>,
) -> StoreResult<()> {
    if polluted_sources.is_empty() {
        return Ok(());
    }
    let canonical = CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID;
    for old_source in polluted_sources {
        let rows: Vec<(String, Option<String>, Option<String>, String)> = sqlx::query_as(
            "SELECT external_id, category, reason, cleaned_at \
             FROM conversation_cleanup_tombstones WHERE source_id = ?1",
        )
        .bind(old_source)
        .fetch_all(&mut **tx)
        .await
        .map_err(StoreError::external)?;
        for (external_id, category, reason, cleaned_at) in rows {
            let (head, tail) = derive_session_id_parts(canonical, &external_id);
            let new_sid = format_canonical_session_id(ConversationRecordKind::Web, &head, &tail);
            sqlx::query(
                "INSERT INTO conversation_cleanup_tombstones \
                 (source_id, external_id, session_id, category, reason, cleaned_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
                 ON CONFLICT(source_id, external_id) DO UPDATE SET \
                     session_id = CASE WHEN excluded.cleaned_at >= conversation_cleanup_tombstones.cleaned_at \
                                       THEN excluded.session_id ELSE conversation_cleanup_tombstones.session_id END, \
                     cleaned_at = MAX(conversation_cleanup_tombstones.cleaned_at, excluded.cleaned_at)",
            )
            .bind(canonical)
            .bind(&external_id)
            .bind(new_sid)
            .bind(category)
            .bind(reason)
            .bind(cleaned_at)
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
        }
        sqlx::query("DELETE FROM conversation_cleanup_tombstones WHERE source_id = ?1")
            .bind(old_source)
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
    }
    Ok(())
}

async fn migrate_conversation_family(
    tx: &mut Transaction<'_, Sqlite>,
    polluted_sources: &HashSet<String>,
) -> StoreResult<()> {
    let usernames = crate::backend::store::conversations::host_os_usernames();
    let os_usernames: Vec<&str> = usernames.iter().map(String::as_str).collect();
    let rows = sqlx::query(
        "SELECT id, source_id, adapter_id, external_id, title, project_path, started_at, \
                updated_at, source_locator, source_fingerprint, missing, created_at, imported_at, \
                execution_origin, execution_purpose, user_visible, last_cwd \
         FROM _legacy_v1_conversation_sessions",
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    let mut metas = Vec::with_capacity(rows.len());
    let mut old_to_bytes = HashMap::<String, SessionIdBytes>::with_capacity(rows.len());

    for row in rows {
        let old_id: String = row.try_get("id").map_err(StoreError::external)?;
        let raw_source_id: String = row.try_get("source_id").map_err(StoreError::external)?;
        let adapter_id: String = row.try_get("adapter_id").map_err(StoreError::external)?;
        let external_id: String = row.try_get("external_id").map_err(StoreError::external)?;
        let normalized_source = if polluted_sources.contains(&raw_source_id) {
            Some(CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID)
        } else {
            normalize_polluted_chatgpt_web_source_id_with_os_usernames(
                &adapter_id,
                &raw_source_id,
                &os_usernames,
            )
        };
        let (source_id, head, tail) = if let Some(clean_src) = normalized_source {
            let (h, t) = derive_session_id_parts(clean_src, &external_id);
            (clean_src.to_string(), h, t)
        } else {
            let (h, t) = split_session_id_for_storage(&old_id, &raw_source_id, &external_id);
            (raw_source_id, h, t)
        };
        let canonical_id =
            format_canonical_session_id(ConversationRecordKind::Session, &head, &tail);
        let execution_purpose: Option<String> = row
            .try_get("execution_purpose")
            .map_err(StoreError::external)?;
        let title: String = row.try_get("title").map_err(StoreError::external)?;
        let project_path: Option<String> =
            row.try_get("project_path").map_err(StoreError::external)?;
        let started_at: Option<String> = row.try_get("started_at").map_err(StoreError::external)?;
        let updated_at: Option<String> = row.try_get("updated_at").map_err(StoreError::external)?;
        let source_locator: Option<String> = row
            .try_get("source_locator")
            .map_err(StoreError::external)?;
        let source_fingerprint: Option<String> = row
            .try_get("source_fingerprint")
            .map_err(StoreError::external)?;
        let missing: i64 = row.try_get("missing").map_err(StoreError::external)?;
        let created_at: String = row.try_get("created_at").map_err(StoreError::external)?;
        let imported_at: String = row.try_get("imported_at").map_err(StoreError::external)?;
        let execution_origin: String = row
            .try_get::<Option<String>, _>("execution_origin")
            .map_err(StoreError::external)?
            .unwrap_or_else(|| "user".to_string());
        let user_visible: i64 = row
            .try_get::<Option<i64>, _>("user_visible")
            .map_err(StoreError::external)?
            .unwrap_or(1);
        let last_cwd: Option<String> = row.try_get("last_cwd").map_err(StoreError::external)?;

        sqlx::query(
            "INSERT OR REPLACE INTO conversation_sessions (\
                session_id, id_hash_tail, parent_session_id, source_id, adapter_id, external_id, \
                title, project_path, started_at, updated_at, source_locator, source_fingerprint, \
                missing, created_at, imported_at, execution_origin, execution_purpose, \
                user_visible, last_cwd\
             ) VALUES (?1,?2,NULL,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)",
        )
        .bind(head.as_slice())
        .bind(tail.as_slice())
        .bind(&source_id)
        .bind(&adapter_id)
        .bind(&external_id)
        .bind(&title)
        .bind(&project_path)
        .bind(&started_at)
        .bind(&updated_at)
        .bind(&source_locator)
        .bind(&source_fingerprint)
        .bind(missing)
        .bind(&created_at)
        .bind(&imported_at)
        .bind(&execution_origin)
        .bind(&execution_purpose)
        .bind(user_visible)
        .bind(&last_cwd)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;

        old_to_bytes.insert(old_id.clone(), head);
        metas.push(LegacySessionMeta {
            old_id,
            session_id: head,
            tail,
            canonical_id,
            adapter_id,
            execution_purpose,
            source_id,
            external_id,
            sort_stamp: (updated_at.unwrap_or_default(), imported_at),
        });
    }

    // Pass 2: link `parent_session_id` only when parent exists.
    for meta in &metas {
        let Some(ref purpose) = meta.execution_purpose else {
            continue;
        };
        let parent_old = serde_json::from_str::<serde_json::Value>(purpose)
            .ok()
            .and_then(|v| v.get("parent_session_id")?.as_str().map(str::to_string));
        if let Some(parent_id_str) = parent_old {
            if let Some(parent_bytes) = old_to_bytes.get(&parent_id_str) {
                sqlx::query(
                    "UPDATE conversation_sessions SET parent_session_id = ?1 WHERE session_id = ?2",
                )
                .bind(parent_bytes.as_slice())
                .bind(meta.session_id.as_slice())
                .execute(&mut **tx)
                .await
                .map_err(StoreError::external)?;
            }
        }
    }

    migrate_turns_for_family(tx, ConversationRecordKind::Session, &metas).await
}

async fn migrate_web_record_family(
    tx: &mut Transaction<'_, Sqlite>,
    polluted_sources: &HashSet<String>,
) -> StoreResult<()> {
    let usernames = crate::backend::store::conversations::host_os_usernames();
    let os_usernames: Vec<&str> = usernames.iter().map(String::as_str).collect();
    let rows = sqlx::query(
        "SELECT id, source_id, adapter_id, external_id, title, started_at, updated_at, \
                source_locator, source_fingerprint, missing, created_at, imported_at \
         FROM _legacy_v1_web_record_sessions",
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    let mut winners =
        HashMap::<(String, String), (LegacySessionMeta, sqlx::sqlite::SqliteRow)>::new();
    for row in rows {
        let old_id: String = row.try_get("id").map_err(StoreError::external)?;
        let raw_source_id: String = row.try_get("source_id").map_err(StoreError::external)?;
        let adapter_id: String = row.try_get("adapter_id").map_err(StoreError::external)?;
        let external_id: String = row.try_get("external_id").map_err(StoreError::external)?;
        let updated_at: Option<String> = row.try_get("updated_at").map_err(StoreError::external)?;
        let imported_at: String = row.try_get("imported_at").map_err(StoreError::external)?;

        let normalized_source = if polluted_sources.contains(&raw_source_id) {
            Some(CANONICAL_CHATGPT_WEB_EXPORT_SOURCE_ID)
        } else {
            normalize_polluted_chatgpt_web_source_id_with_os_usernames(
                &adapter_id,
                &raw_source_id,
                &os_usernames,
            )
        };
        let (source_id, head, tail) = if let Some(clean_src) = normalized_source {
            let (h, t) = derive_session_id_parts(clean_src, &external_id);
            (clean_src.to_string(), h, t)
        } else {
            let (h, t) = split_session_id_for_storage(&old_id, &raw_source_id, &external_id);
            (raw_source_id, h, t)
        };
        let canonical_id = format_canonical_session_id(ConversationRecordKind::Web, &head, &tail);
        let sort_stamp = (updated_at.unwrap_or_default(), imported_at);
        let key = (source_id.clone(), external_id.clone());
        let replace = winners
            .get(&key)
            .is_none_or(|(prev, _)| sort_stamp >= prev.sort_stamp);
        if replace {
            winners.insert(
                key,
                (
                    LegacySessionMeta {
                        old_id,
                        session_id: head,
                        tail,
                        canonical_id,
                        adapter_id,
                        execution_purpose: None,
                        source_id,
                        external_id,
                        sort_stamp,
                    },
                    row,
                ),
            );
        }
    }

    let mut metas = Vec::with_capacity(winners.len());
    for (_, (meta, row)) in winners {
        let title: String = row.try_get("title").map_err(StoreError::external)?;
        let started_at: Option<String> = row.try_get("started_at").map_err(StoreError::external)?;
        let updated_at: Option<String> = row.try_get("updated_at").map_err(StoreError::external)?;
        let source_locator: Option<String> = row
            .try_get("source_locator")
            .map_err(StoreError::external)?;
        let source_fingerprint: Option<String> = row
            .try_get("source_fingerprint")
            .map_err(StoreError::external)?;
        let missing: i64 = row.try_get("missing").map_err(StoreError::external)?;
        let created_at: String = row.try_get("created_at").map_err(StoreError::external)?;
        let imported_at: String = row.try_get("imported_at").map_err(StoreError::external)?;

        sqlx::query(
            "INSERT INTO web_record_sessions (\
                session_id, id_hash_tail, source_id, adapter_id, external_id, title, \
                started_at, updated_at, source_locator, source_fingerprint, missing, \
                created_at, imported_at\
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
        )
        .bind(meta.session_id.as_slice())
        .bind(meta.tail.as_slice())
        .bind(&meta.source_id)
        .bind(&meta.adapter_id)
        .bind(&meta.external_id)
        .bind(&title)
        .bind(&started_at)
        .bind(&updated_at)
        .bind(&source_locator)
        .bind(&source_fingerprint)
        .bind(missing)
        .bind(&created_at)
        .bind(&imported_at)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;

        metas.push(meta);
    }

    migrate_turns_for_family(tx, ConversationRecordKind::Web, &metas).await
}

async fn migrate_turns_for_family(
    tx: &mut Transaction<'_, Sqlite>,
    kind: ConversationRecordKind,
    metas: &[LegacySessionMeta],
) -> StoreResult<()> {
    let tables = ThreeTierTables::for_kind(kind);
    let legacy_turns = format!("_legacy_v1_{}", tables.turns);
    let legacy_parts = if tables.is_web {
        "_legacy_v1_web_record_parts"
    } else {
        "_legacy_v1_conversation_parts"
    };
    let usage_col = if tables.has_usage {
        "t.usage_json"
    } else {
        "NULL AS usage_json"
    };
    let attrs_col = if tables.is_web {
        "NULL AS attrs_json"
    } else {
        "p.attrs_json"
    };

    for chunk in metas.chunks(SESSION_CHUNK_SIZE) {
        let old_ids: Vec<&str> = chunk.iter().map(|m| m.old_id.as_str()).collect();
        let meta_by_old: HashMap<&str, &LegacySessionMeta> =
            chunk.iter().map(|m| (m.old_id.as_str(), m)).collect();
        let ids_json = serde_json::to_string(&old_ids).map_err(StoreError::external)?;

        let parts_sql = format!(
            "SELECT p.turn_id, p.part_index, p.kind, p.content, {attrs_col}, p.translated_text \
             FROM {legacy_parts} p \
             JOIN {legacy_turns} t ON t.id = p.turn_id \
             WHERE t.session_id IN (SELECT value FROM json_each(?1)) \
             ORDER BY p.turn_id ASC, p.part_index ASC"
        );
        let part_rows = sqlx::query(AssertSqlSafe(parts_sql))
            .bind(&ids_json)
            .fetch_all(&mut **tx)
            .await
            .map_err(StoreError::external)?;
        let mut parts_by_turn = HashMap::<String, Vec<TriadPart>>::new();
        for pr in part_rows {
            let tid: String = pr.try_get("turn_id").map_err(StoreError::external)?;
            parts_by_turn.entry(tid).or_default().push(TriadPart {
                part_index: pr.try_get("part_index").map_err(StoreError::external)?,
                kind: pr.try_get("kind").map_err(StoreError::external)?,
                content: pr.try_get("content").map_err(StoreError::external)?,
                attrs_json: pr.try_get("attrs_json").map_err(StoreError::external)?,
                translated_text: pr
                    .try_get("translated_text")
                    .map_err(StoreError::external)?,
            });
        }

        let turns_sql = format!(
            "SELECT t.id, t.session_id, t.turn_index, t.prompt, t.process, t.response, \
                    t.started_at, t.ended_at, t.model, t.imported_at, {usage_col} \
             FROM {legacy_turns} t \
             WHERE t.session_id IN (SELECT value FROM json_each(?1)) \
             ORDER BY t.session_id ASC, t.turn_index ASC"
        );
        let turn_rows = sqlx::query(AssertSqlSafe(turns_sql))
            .bind(&ids_json)
            .fetch_all(&mut **tx)
            .await
            .map_err(StoreError::external)?;

        let mut turns_by_old_sid = HashMap::<String, Vec<sqlx::sqlite::SqliteRow>>::new();
        for tr in turn_rows {
            let sid: String = tr.try_get("session_id").map_err(StoreError::external)?;
            turns_by_old_sid.entry(sid).or_default().push(tr);
        }

        for (old_sid, rows) in turns_by_old_sid {
            let Some(meta) = meta_by_old.get(old_sid.as_str()) else {
                continue;
            };
            let sibling_count = rows.len() as i64;
            let mut old_tid_to_index = HashMap::<String, i64>::with_capacity(rows.len());
            for tr in &rows {
                if let (Ok(tid), Ok(idx)) = (
                    tr.try_get::<String, _>("id"),
                    tr.try_get::<i64, _>("turn_index"),
                ) {
                    old_tid_to_index.insert(tid, idx);
                }
            }
            for tr in rows {
                let old_tid: String = tr.try_get("id").map_err(StoreError::external)?;
                let turn_index: i64 = tr.try_get("turn_index").map_err(StoreError::external)?;
                let new_tid = derive_turn_id(tables.turn_id_prefix, &meta.canonical_id, turn_index);
                let raw_process: Option<String> =
                    tr.try_get("process").map_err(StoreError::external)?;
                let mut parsed_proc = raw_process
                    .as_deref()
                    .and_then(|s| serde_json::from_str::<TurnProcess>(s).ok());
                if let Some(ref mut proc_val) = parsed_proc {
                    if let Some(ref old_parent_tid) = proc_val.parent_turn_id {
                        if let Some(&parent_idx) = old_tid_to_index.get(old_parent_tid) {
                            proc_val.parent_turn_id = Some(derive_turn_id(
                                tables.turn_id_prefix,
                                &meta.canonical_id,
                                parent_idx,
                            ));
                        }
                    }
                    fold_turn_process_paths(proc_val);
                }
                let process_json = parsed_proc
                    .as_ref()
                    .filter(|p| !p.is_empty())
                    .and_then(|p| serde_json::to_string(p).ok());
                let raw_parts = parts_by_turn.remove(&old_tid).unwrap_or_default();
                let parts = fold_part_attrs_paths(raw_parts);
                let usage_json: Option<String> =
                    tr.try_get("usage_json").map_err(StoreError::external)?;

                let prepared = PreparedTurn {
                    turn: ConversationTurn {
                        id: new_tid,
                        session_id: meta.canonical_id.clone(),
                        turn_index,
                        prompt: tr.try_get("prompt").map_err(StoreError::external)?,
                        title: parsed_proc.as_ref().and_then(|p| p.title.clone()),
                        started_at: tr.try_get("started_at").map_err(StoreError::external)?,
                        ended_at: tr.try_get("ended_at").map_err(StoreError::external)?,
                        imported_at: tr.try_get("imported_at").map_err(StoreError::external)?,
                        model: tr.try_get("model").map_err(StoreError::external)?,
                        process: process_json,
                        response: tr.try_get("response").map_err(StoreError::external)?,
                        turn_kind: parsed_proc.as_ref().and_then(|p| p.turn_kind.clone()),
                        agent_role: parsed_proc.as_ref().and_then(|p| p.agent_role.clone()),
                        parent_turn_id: parsed_proc.as_ref().and_then(|p| p.parent_turn_id.clone()),
                        usage: usage_json.as_deref().and_then(TurnUsage::decode_json),
                        prompt_kind: parsed_proc.as_ref().and_then(|p| p.prompt_kind.clone()),
                        prompt_tag: parsed_proc.as_ref().and_then(|p| p.prompt_tag.clone()),
                    },
                    parts,
                };
                let three_tier = prepare_three_tier_turn(
                    kind,
                    meta.session_id,
                    &meta.canonical_id,
                    &prepared,
                    sibling_count,
                )?;
                insert_three_tier_turn_tx(tx, kind, &three_tier).await?;
            }
            refresh_session_hot_stats_tx(tx, kind, &meta.session_id).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "migration_tests.rs"]
mod tests;
