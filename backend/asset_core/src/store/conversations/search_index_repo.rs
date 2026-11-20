use crate::backend::{
    domain::SearchRetrievalMode,
    store::{StoreError, StoreResult},
};
use chrono::Utc;
use sqlx::{AssertSqlSafe, SqliteConnection, SqlitePool};
use uuid::Uuid;

const CONVERSATION_SEARCH_SCHEMA_VERSION: i64 = 5;
const CONVERSATION_SEARCH_TOKENIZER_VERSION: &str = "tantivy-jieba-0.20.0";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationSearchIndexHealth {
    Missing,
    Ready,
    Stale,
    Failed,
    Disabled,
}

impl ConversationSearchIndexHealth {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Ready => "ready",
            Self::Stale => "stale",
            Self::Failed => "failed",
            Self::Disabled => "disabled",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConversationSearchIndexState {
    #[allow(dead_code)]
    pub tenant_id: String,
    #[allow(dead_code)]
    pub index_instance_id: String,
    pub schema_version: i64,
    pub tokenizer_version: String,
    /// 该代索引落盘时使用的检索语料策略版本。
    pub corpus_policy_version: u32,
    pub source_revision: i64,
    pub indexed_revision: Option<i64>,
    pub active_generation: Option<String>,
    pub health: ConversationSearchIndexHealth,
    pub document_count: i64,
    /// 活跃代目录的体积。保留为兼容别名，语义与 [`Self::active_size_bytes`] 相同。
    pub size_bytes: i64,
    /// 当前活跃代目录内全部文件字节数。
    pub active_size_bytes: i64,
    /// 该租户索引根目录（含所有代际与 `.tmp`）的全部文件字节数。
    pub total_disk_bytes: i64,
    /// 根目录下既非活跃代、也非保留上一代的 `generation-*` 目录数（含 `.tmp`）。
    pub orphan_generation_count: i64,
    pub last_built_at: Option<String>,
    pub last_error: Option<String>,
    pub lease_owner: Option<String>,
    pub lease_expires_at: Option<String>,
    pub updated_at: String,
}

impl ConversationSearchIndexState {
    pub fn supported_modes(&self) -> Vec<SearchRetrievalMode> {
        vec![SearchRetrievalMode::Lexical]
    }

    pub fn is_compatible(&self) -> bool {
        self.schema_version == CONVERSATION_SEARCH_SCHEMA_VERSION
            && self.tokenizer_version == CONVERSATION_SEARCH_TOKENIZER_VERSION
            && self.corpus_policy_version
                == crate::backend::domain::conversations::search_corpus::search_corpus_policy_version()
    }
}

pub async fn load_or_create_conversation_search_index_state_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<ConversationSearchIndexState> {
    let now = Utc::now().to_rfc3339();
    sqlx::query(
        r#"
        INSERT INTO conversation_search_index_state (
            tenant_id, index_instance_id, schema_version, tokenizer_version,
            corpus_policy_version, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
        ON CONFLICT(tenant_id) DO NOTHING
        "#,
    )
    .bind(tenant_id)
    .bind(Uuid::new_v4().to_string())
    .bind(CONVERSATION_SEARCH_SCHEMA_VERSION)
    .bind(CONVERSATION_SEARCH_TOKENIZER_VERSION)
    .bind(i64::from(
        crate::backend::domain::conversations::search_corpus::search_corpus_policy_version(),
    ))
    .bind(&now)
    .execute(pool)
    .await?;

    let row = sqlx::query_as::<_, SearchIndexStateRow>(
        r#"
        SELECT tenant_id, index_instance_id, schema_version, tokenizer_version,
               corpus_policy_version, source_revision, indexed_revision, active_generation, health,
               document_count, size_bytes, active_size_bytes, total_disk_bytes,
               orphan_generation_count, last_built_at, last_error,
               lease_owner, lease_expires_at, updated_at
        FROM conversation_search_index_state
        WHERE tenant_id = ?1
        "#,
    )
    .bind(tenant_id)
    .fetch_one(pool)
    .await?;
    map_search_index_state(row)
}

#[allow(dead_code)]

pub async fn bump_conversation_search_source_revision_sqlx_tx(
    connection: &mut SqliteConnection,
    tenant_id: &str,
) -> StoreResult<i64> {
    let tenant_exists =
        sqlx::query_scalar::<_, i64>("SELECT EXISTS(SELECT 1 FROM tenants WHERE id = ?1)")
            .bind(tenant_id)
            .fetch_one(&mut *connection)
            .await?;
    if tenant_exists == 0 {
        return Ok(0);
    }
    sqlx::query(
        r#"
        INSERT INTO conversation_search_index_state (
            tenant_id, index_instance_id, schema_version, tokenizer_version,
            corpus_policy_version, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
        ON CONFLICT(tenant_id) DO NOTHING
        "#,
    )
    .bind(tenant_id)
    .bind(Uuid::new_v4().to_string())
    .bind(CONVERSATION_SEARCH_SCHEMA_VERSION)
    .bind(CONVERSATION_SEARCH_TOKENIZER_VERSION)
    .bind(i64::from(
        crate::backend::domain::conversations::search_corpus::search_corpus_policy_version(),
    ))
    .bind(Utc::now().to_rfc3339())
    .execute(&mut *connection)
    .await?;
    let revision = sqlx::query_scalar::<_, i64>(
        r#"
        UPDATE conversation_search_index_state
        SET source_revision = source_revision + 1,
            health = CASE WHEN health = 'ready' THEN 'stale' ELSE health END,
            updated_at = ?1
        WHERE tenant_id = ?2
        RETURNING source_revision
        "#,
    )
    .bind(Utc::now().to_rfc3339())
    .bind(tenant_id)
    .fetch_one(connection)
    .await?;
    Ok(revision)
}

pub async fn try_acquire_conversation_search_writer_lease_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    owner: &str,
    now: &str,
    expires_at: &str,
) -> StoreResult<bool> {
    load_or_create_conversation_search_index_state_sqlx(pool, tenant_id).await?;
    let result = sqlx::query(
        r#"
        UPDATE conversation_search_index_state
        SET lease_owner = ?1, lease_expires_at = ?2, updated_at = ?3
        WHERE tenant_id = ?4
          AND (
              lease_owner IS NULL
              OR lease_owner = ?1
              OR lease_expires_at IS NULL
              OR lease_expires_at <= ?3
          )
        "#,
    )
    .bind(owner)
    .bind(expires_at)
    .bind(now)
    .bind(tenant_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

#[derive(Debug, sqlx::FromRow)]
struct SearchIndexStateRow {
    tenant_id: String,
    index_instance_id: String,
    schema_version: i64,
    tokenizer_version: String,
    corpus_policy_version: i64,
    source_revision: i64,
    indexed_revision: Option<i64>,
    active_generation: Option<String>,
    health: String,
    document_count: i64,
    size_bytes: i64,
    active_size_bytes: i64,
    total_disk_bytes: i64,
    orphan_generation_count: i64,
    last_built_at: Option<String>,
    last_error: Option<String>,
    lease_owner: Option<String>,
    lease_expires_at: Option<String>,
    updated_at: String,
}

pub async fn complete_conversation_search_index_rebuild_with_offset_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    expected_revision: i64,
    generation: &str,
    document_count: i64,
    size_bytes: i64,
    consumer_offset: Option<(&str, i64)>,
) -> StoreResult<bool> {
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        r#"
        UPDATE conversation_search_index_state
        SET indexed_revision = ?1, active_generation = ?2, health = 'ready',
            document_count = ?3, size_bytes = ?4, last_built_at = ?5,
            last_error = NULL, lease_owner = NULL, lease_expires_at = NULL,
            schema_version = ?6, tokenizer_version = ?7,
            corpus_policy_version = ?9, updated_at = ?5
        WHERE tenant_id = ?8 AND source_revision = ?1
        "#,
    )
    .bind(expected_revision)
    .bind(generation)
    .bind(document_count)
    .bind(size_bytes)
    .bind(&now)
    .bind(CONVERSATION_SEARCH_SCHEMA_VERSION)
    .bind(CONVERSATION_SEARCH_TOKENIZER_VERSION)
    .bind(tenant_id)
    .bind(i64::from(
        crate::backend::domain::conversations::search_corpus::search_corpus_policy_version(),
    ))
    .execute(&mut *tx)
    .await?;
    if result.rows_affected() == 1 {
        if let Some((consumer_id, last_seq)) = consumer_offset {
            sqlx::query(
                "INSERT INTO domain_event_consumer_offsets (consumer_id, tenant_id, last_seq, updated_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (consumer_id, tenant_id) DO UPDATE SET last_seq = MAX(last_seq, excluded.last_seq), updated_at = excluded.updated_at",
            )
            .bind(consumer_id)
            .bind(tenant_id)
            .bind(last_seq)
            .bind(&now)
            .execute(&mut *tx)
            .await
            ?;
        }
    }
    tx.commit().await?;
    Ok(result.rows_affected() == 1)
}

/// 记录一次按会话增量推进的结果。
///
/// 索引写入在租约内完成，因此这里无条件释放租约；但 `indexed_revision` 只有在
/// 推进期间 `source_revision` 没有前进时才追平，否则保持 `stale` 交给后续事件收敛。
pub async fn complete_conversation_search_index_advance_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    expected_revision: i64,
    generation: &str,
    document_count: i64,
    size_bytes: i64,
    consumer_offset: Option<(&str, i64)>,
) -> StoreResult<bool> {
    let now = Utc::now().to_rfc3339();
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        r#"
        UPDATE conversation_search_index_state
        SET indexed_revision = CASE WHEN source_revision = ?1 THEN ?1 ELSE indexed_revision END,
            health = CASE WHEN source_revision = ?1 THEN 'ready' ELSE 'stale' END,
            document_count = ?2, size_bytes = ?3, last_built_at = ?4,
            last_error = NULL, lease_owner = NULL, lease_expires_at = NULL,
            schema_version = ?5, tokenizer_version = ?6, corpus_policy_version = ?7,
            updated_at = ?4
        WHERE tenant_id = ?8 AND active_generation = ?9
        "#,
    )
    .bind(expected_revision)
    .bind(document_count)
    .bind(size_bytes)
    .bind(&now)
    .bind(CONVERSATION_SEARCH_SCHEMA_VERSION)
    .bind(CONVERSATION_SEARCH_TOKENIZER_VERSION)
    .bind(i64::from(
        crate::backend::domain::conversations::search_corpus::search_corpus_policy_version(),
    ))
    .bind(tenant_id)
    .bind(generation)
    .execute(&mut *tx)
    .await?;
    let caught_up = result.rows_affected() == 1
        && sqlx::query_scalar::<_, i64>(
            "SELECT CASE WHEN indexed_revision = source_revision THEN 1 ELSE 0 END \
             FROM conversation_search_index_state WHERE tenant_id = ?1",
        )
        .bind(tenant_id)
        .fetch_optional(&mut *tx)
        .await?
        .is_some_and(|value| value == 1);
    if result.rows_affected() == 1 {
        if let Some((consumer_id, last_seq)) = consumer_offset {
            sqlx::query(
                "INSERT INTO domain_event_consumer_offsets (consumer_id, tenant_id, last_seq, updated_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (consumer_id, tenant_id) DO UPDATE SET last_seq = MAX(last_seq, excluded.last_seq), updated_at = excluded.updated_at",
            )
            .bind(consumer_id)
            .bind(tenant_id)
            .bind(last_seq)
            .bind(&now)
            .execute(&mut *tx)
            .await?;
        }
    }
    // 代际已被换掉时不推进 offset：那一批会话的写入落到了旧代际上，
    // 让消费者重放一遍是幂等且安全的；反过来推进 offset 才会真的丢更新。
    tx.commit().await?;
    Ok(caught_up)
}

pub async fn fail_conversation_search_index_rebuild_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    owner: &str,
    error: &str,
) -> StoreResult<()> {
    sqlx::query(
        r#"
        UPDATE conversation_search_index_state
        SET health = 'failed', last_error = ?1, lease_owner = NULL,
            lease_expires_at = NULL, updated_at = ?2
        WHERE tenant_id = ?3 AND lease_owner = ?4
        "#,
    )
    .bind(error)
    .bind(Utc::now().to_rfc3339())
    .bind(tenant_id)
    .bind(owner)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_conversation_search_index_unusable_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    error: &str,
) -> StoreResult<()> {
    sqlx::query(
        r#"
        UPDATE conversation_search_index_state
        SET health = 'failed', last_error = ?1, updated_at = ?2
        WHERE tenant_id = ?3
        "#,
    )
    .bind(error)
    .bind(Utc::now().to_rfc3339())
    .bind(tenant_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 刷新会话搜索索引的三口径磁盘度量投影。
///
/// 只写持久化投影并推进 `updated_at`，**不做任何目录遍历**：度量由调用方在
/// 重建、增量推进或显式维护收口处通过
/// [`measure_index_disk_usage`](crate::backend::infrastructure::search::conversation::storage::measure_index_disk_usage)
/// 完成，状态读取接口因此保持廉价。
///
/// `size_bytes` 同步写入 `active_size_bytes`，保证旧字段作为兼容别名不会与
/// 新口径漂移。
pub async fn update_conversation_search_index_disk_metrics_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    active_size_bytes: i64,
    total_disk_bytes: i64,
    orphan_generation_count: i64,
) -> StoreResult<()> {
    sqlx::query(
        r#"
        UPDATE conversation_search_index_state
        SET active_size_bytes = ?1, total_disk_bytes = ?2, orphan_generation_count = ?3,
            size_bytes = ?1, updated_at = ?4
        WHERE tenant_id = ?5
        "#,
    )
    .bind(active_size_bytes)
    .bind(total_disk_bytes)
    .bind(orphan_generation_count)
    .bind(Utc::now().to_rfc3339())
    .bind(tenant_id)
    .execute(pool)
    .await?;
    Ok(())
}

fn map_search_index_state(row: SearchIndexStateRow) -> StoreResult<ConversationSearchIndexState> {
    Ok(ConversationSearchIndexState {
        tenant_id: row.tenant_id,
        index_instance_id: row.index_instance_id,
        schema_version: row.schema_version,
        tokenizer_version: row.tokenizer_version,
        corpus_policy_version: u32::try_from(row.corpus_policy_version).unwrap_or(0),
        source_revision: row.source_revision,
        indexed_revision: row.indexed_revision,
        active_generation: row.active_generation,
        health: decode_search_index_health(&row.health)?,
        document_count: row.document_count,
        size_bytes: row.size_bytes,
        active_size_bytes: row.active_size_bytes,
        total_disk_bytes: row.total_disk_bytes,
        orphan_generation_count: row.orphan_generation_count,
        last_built_at: row.last_built_at,
        last_error: row.last_error,
        lease_owner: row.lease_owner,
        lease_expires_at: row.lease_expires_at,
        updated_at: row.updated_at,
    })
}

fn decode_search_index_health(value: &str) -> StoreResult<ConversationSearchIndexHealth> {
    match value {
        "missing" => Ok(ConversationSearchIndexHealth::Missing),
        "ready" => Ok(ConversationSearchIndexHealth::Ready),
        "stale" => Ok(ConversationSearchIndexHealth::Stale),
        "failed" => Ok(ConversationSearchIndexHealth::Failed),
        "disabled" => Ok(ConversationSearchIndexHealth::Disabled),
        _ => Err(StoreError::Validation(format!(
            "invalid conversation search index health: {value}"
        ))),
    }
}

#[cfg(test)]
#[path = "search_index_repo_tests.rs"]
mod tests;
