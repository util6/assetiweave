//! Shared 3-tier schema test seeding and pre-#492 migration helpers.
//!
//! Compiled only under `cfg(test)` or the non-default `test-support` feature.

use std::path::Path;

use sqlx::{AssertSqlSafe, Row, SqlitePool};

use super::turn_write::{
    insert_three_tier_turn_tx, prepare_three_tier_turn, refresh_session_hot_stats_tx,
};
use super::ThreeTierTables;
use crate::backend::domain::conversations::id::{
    format_canonical_session_id, split_session_id_for_storage, SessionIdBytes, SessionIdTail,
};
use crate::backend::domain::conversations::triad::{TriadPart, TurnProcess};
use crate::backend::domain::conversations::{ConversationRecordKind, ConversationTurn, TurnUsage};
use crate::backend::store::conversations::snapshot::PreparedTurn;
use crate::backend::store::database::{begin_immediate, connect_pool, MIGRATOR};
use crate::backend::store::{StoreError, StoreResult};

pub const MIGRATION_VERSION_492: i64 = 20261221000001;

/// Opens a SQLite pool and applies all migrations strictly before `#492` (`20261221000001`),
/// leaving the legacy text-PK schema intact for migration & fold regression tests.
pub async fn open_pre_492_pool(db_path: &Path) -> StoreResult<SqlitePool> {
    let pool = connect_pool(db_path).await?;
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS _sqlx_migrations ( \
            version BIGINT PRIMARY KEY, \
            description TEXT NOT NULL, \
            installed_on TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP, \
            success BOOLEAN NOT NULL, \
            checksum BLOB NOT NULL, \
            execution_time BIGINT NOT NULL \
        )",
    )
    .execute(&pool)
    .await
    .map_err(StoreError::external)?;
    for migration in MIGRATOR.iter() {
        if migration.version >= MIGRATION_VERSION_492 {
            continue;
        }
        sqlx::raw_sql(AssertSqlSafe(migration.sql.as_ref()))
            .execute(&pool)
            .await
            .map_err(|err| {
                StoreError::external(format!(
                    "pre-492 migration {} ({}) failed: {err}",
                    migration.version, migration.description
                ))
            })?;
        sqlx::query(
            "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time) \
             VALUES (?1, ?2, 1, ?3, 1)",
        )
        .bind(migration.version)
        .bind(migration.description.as_ref())
        .bind(migration.checksum.as_ref())
        .execute(&pool)
        .await
        .map_err(StoreError::external)?;
    }
    Ok(pool)
}

#[derive(Debug, Clone)]
pub struct SeedSessionRow<'a> {
    pub kind: ConversationRecordKind,
    pub id_hint: &'a str,
    pub source_id: &'a str,
    pub adapter_id: &'a str,
    pub external_id: &'a str,
    pub title: &'a str,
    pub project_path: Option<&'a str>,
    pub started_at: Option<&'a str>,
    pub updated_at: Option<&'a str>,
    pub source_locator: Option<&'a str>,
    pub source_fingerprint: Option<&'a str>,
    pub missing: i64,
    pub created_at: &'a str,
    pub imported_at: &'a str,
    pub execution_origin: &'a str,
    pub execution_purpose: Option<&'a str>,
    pub user_visible: i64,
    pub last_cwd: Option<&'a str>,
    pub parent_session_id: Option<SessionIdBytes>,
}

impl<'a> Default for SeedSessionRow<'a> {
    fn default() -> Self {
        Self {
            kind: ConversationRecordKind::Session,
            id_hint: "",
            source_id: "test-source",
            adapter_id: "test-adapter",
            external_id: "ext-1",
            title: "Test Session",
            project_path: None,
            started_at: Some("2026-01-01T00:00:00Z"),
            updated_at: Some("2026-01-01T00:00:00Z"),
            source_locator: None,
            source_fingerprint: None,
            missing: 0,
            created_at: "2026-01-01T00:00:00Z",
            imported_at: "2026-01-01T00:00:00Z",
            execution_origin: "user",
            execution_purpose: None,
            user_visible: 1,
            last_cwd: None,
            parent_session_id: None,
        }
    }
}

pub async fn seed_three_tier_session_sqlx(
    pool: &SqlitePool,
    row: &SeedSessionRow<'_>,
) -> StoreResult<(String, SessionIdBytes)> {
    let (head, tail) = split_session_id_for_storage(row.id_hint, row.source_id, row.external_id);
    let canonical = format_canonical_session_id(row.kind, &head, &tail);
    match row.kind {
        ConversationRecordKind::Session => {
            sqlx::query(
                "INSERT INTO conversation_sessions (\
                    session_id, id_hash_tail, parent_session_id, source_id, adapter_id, external_id, \
                    title, project_path, started_at, updated_at, source_locator, source_fingerprint, \
                    missing, created_at, imported_at, execution_origin, execution_purpose, \
                    user_visible, last_cwd\
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
            )
            .bind(head.as_slice())
            .bind(tail.as_slice())
            .bind(row.parent_session_id.as_ref().map(|b| b.as_slice()))
            .bind(row.source_id)
            .bind(row.adapter_id)
            .bind(row.external_id)
            .bind(row.title)
            .bind(row.project_path)
            .bind(row.started_at)
            .bind(row.updated_at)
            .bind(row.source_locator)
            .bind(row.source_fingerprint)
            .bind(row.missing)
            .bind(row.created_at)
            .bind(row.imported_at)
            .bind(row.execution_origin)
            .bind(row.execution_purpose)
            .bind(row.user_visible)
            .bind(row.last_cwd)
            .execute(pool)
            .await
            .map_err(StoreError::external)?;
        }
        ConversationRecordKind::Web => {
            sqlx::query(
                "INSERT INTO web_record_sessions (\
                    session_id, id_hash_tail, source_id, adapter_id, external_id, title, \
                    started_at, updated_at, source_locator, source_fingerprint, missing, \
                    created_at, imported_at\
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            )
            .bind(head.as_slice())
            .bind(tail.as_slice())
            .bind(row.source_id)
            .bind(row.adapter_id)
            .bind(row.external_id)
            .bind(row.title)
            .bind(row.started_at)
            .bind(row.updated_at)
            .bind(row.source_locator)
            .bind(row.source_fingerprint)
            .bind(row.missing)
            .bind(row.created_at)
            .bind(row.imported_at)
            .execute(pool)
            .await
            .map_err(StoreError::external)?;
        }
    }
    Ok((canonical, head))
}

#[derive(Debug, Clone)]
pub struct SeedTurnRow<'a> {
    pub kind: ConversationRecordKind,
    pub session_id: SessionIdBytes,
    pub canonical_session_id: &'a str,
    pub turn_index: i64,
    pub prompt: &'a str,
    pub response: Option<&'a str>,
    pub process_json: Option<&'a str>,
    pub started_at: &'a str,
    pub ended_at: Option<&'a str>,
    pub imported_at: &'a str,
    pub model: Option<&'a str>,
    pub usage: Option<TurnUsage>,
    pub prompt_kind: Option<&'a str>,
    pub prompt_tag: Option<&'a str>,
    pub turn_kind: Option<&'a str>,
    pub agent_role: Option<&'a str>,
    pub title: Option<&'a str>,
    pub parent_turn_id: Option<&'a str>,
    pub parts: Vec<TriadPart>,
}

impl<'a> Default for SeedTurnRow<'a> {
    fn default() -> Self {
        Self {
            kind: ConversationRecordKind::Session,
            session_id: [0u8; 16],
            canonical_session_id: "",
            turn_index: 0,
            prompt: "",
            response: None,
            process_json: None,
            started_at: "2026-01-01T00:00:00Z",
            ended_at: None,
            imported_at: "2026-01-01T00:00:00Z",
            model: None,
            usage: None,
            prompt_kind: None,
            prompt_tag: None,
            turn_kind: None,
            agent_role: None,
            title: None,
            parent_turn_id: None,
            parts: Vec::new(),
        }
    }
}

pub async fn seed_three_tier_turn_sqlx(
    pool: &SqlitePool,
    row: &SeedTurnRow<'_>,
) -> StoreResult<String> {
    let tables = ThreeTierTables::for_kind(row.kind);
    let parsed_proc = row
        .process_json
        .and_then(|s| serde_json::from_str::<TurnProcess>(s).ok());
    let turn_id = crate::backend::domain::conversations::id::derive_turn_id(
        tables.turn_id_prefix,
        row.canonical_session_id,
        row.turn_index,
    );
    let prepared = PreparedTurn {
        turn: ConversationTurn {
            id: turn_id.clone(),
            session_id: row.canonical_session_id.to_string(),
            turn_index: row.turn_index,
            prompt: row.prompt.to_string(),
            title: row
                .title
                .map(str::to_string)
                .or_else(|| parsed_proc.as_ref().and_then(|p| p.title.clone())),
            started_at: row.started_at.to_string(),
            ended_at: row.ended_at.map(str::to_string),
            imported_at: row.imported_at.to_string(),
            model: row.model.map(str::to_string),
            process: row.process_json.map(str::to_string),
            response: row.response.map(str::to_string),
            turn_kind: row
                .turn_kind
                .map(str::to_string)
                .or_else(|| parsed_proc.as_ref().and_then(|p| p.turn_kind.clone())),
            agent_role: row
                .agent_role
                .map(str::to_string)
                .or_else(|| parsed_proc.as_ref().and_then(|p| p.agent_role.clone())),
            parent_turn_id: row
                .parent_turn_id
                .map(str::to_string)
                .or_else(|| parsed_proc.as_ref().and_then(|p| p.parent_turn_id.clone())),
            usage: row.usage.clone(),
            prompt_kind: row
                .prompt_kind
                .map(str::to_string)
                .or_else(|| parsed_proc.as_ref().and_then(|p| p.prompt_kind.clone())),
            prompt_tag: row
                .prompt_tag
                .map(str::to_string)
                .or_else(|| parsed_proc.as_ref().and_then(|p| p.prompt_tag.clone())),
        },
        parts: row.parts.clone(),
    };
    let three_tier = prepare_three_tier_turn(
        row.kind,
        row.session_id,
        row.canonical_session_id,
        &prepared,
        row.turn_index + 16,
    )?;
    let mut tx = begin_immediate(pool).await?;
    insert_three_tier_turn_tx(&mut tx, row.kind, &three_tier).await?;
    refresh_session_hot_stats_tx(&mut tx, row.kind, &row.session_id).await?;
    tx.commit().await.map_err(StoreError::external)?;
    Ok(turn_id)
}

pub async fn load_canonical_session_ids_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
) -> StoreResult<Vec<String>> {
    let tables = ThreeTierTables::for_kind(kind);
    let rows = sqlx::query(AssertSqlSafe(format!(
        "SELECT session_id, id_hash_tail FROM {} ORDER BY external_id ASC",
        tables.sessions
    )))
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let head_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
        let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
        let head = SessionIdBytes::try_from(head_vec.as_slice()).map_err(StoreError::external)?;
        let tail = SessionIdTail::try_from(tail_vec.as_slice()).map_err(StoreError::external)?;
        out.push(format_canonical_session_id(kind, &head, &tail));
    }
    Ok(out)
}

pub async fn load_canonical_session_id_by_external_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    external_id: &str,
) -> StoreResult<String> {
    let tables = ThreeTierTables::for_kind(kind);
    let row = sqlx::query(AssertSqlSafe(format!(
        "SELECT session_id, id_hash_tail FROM {} WHERE external_id = ?1 LIMIT 1",
        tables.sessions
    )))
    .bind(external_id)
    .fetch_one(pool)
    .await
    .map_err(StoreError::external)?;
    let head_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
    let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
    let head = SessionIdBytes::try_from(head_vec.as_slice()).map_err(StoreError::external)?;
    let tail = SessionIdTail::try_from(tail_vec.as_slice()).map_err(StoreError::external)?;
    Ok(format_canonical_session_id(kind, &head, &tail))
}

pub async fn load_canonical_session_id_by_source_external_sqlx(
    pool: &SqlitePool,
    kind: ConversationRecordKind,
    source_id: &str,
    external_id: &str,
) -> StoreResult<String> {
    let tables = ThreeTierTables::for_kind(kind);
    let row = sqlx::query(AssertSqlSafe(format!(
        "SELECT session_id, id_hash_tail FROM {} WHERE source_id = ?1 AND external_id = ?2 LIMIT 1",
        tables.sessions
    )))
    .bind(source_id)
    .bind(external_id)
    .fetch_one(pool)
    .await
    .map_err(StoreError::external)?;
    let head_vec: Vec<u8> = row.try_get("session_id").map_err(StoreError::external)?;
    let tail_vec: Vec<u8> = row.try_get("id_hash_tail").map_err(StoreError::external)?;
    let head = SessionIdBytes::try_from(head_vec.as_slice()).map_err(StoreError::external)?;
    let tail = SessionIdTail::try_from(tail_vec.as_slice()).map_err(StoreError::external)?;
    Ok(format_canonical_session_id(kind, &head, &tail))
}
