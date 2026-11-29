//! 轮次级用量事实的读取接缝（写入在 `snapshot`，这里只服务同步收尾的按需查价）。
//!
//! 与看板查询（`usage_query`）刻意分开：那边按时间/来源聚合出 DTO，这里只需要
//! 「本次同步实际落库的会话用到了哪些 `(provider, model)`」这一份最小投影。

use sqlx::{QueryBuilder, Sqlite, SqlitePool};

use crate::backend::domain::conversations::ConversationRecordKind;
use crate::backend::store::StoreResult;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DistinctUsageModelInfo {
    pub provider: String,
    pub model: String,
}

/// Tenant-wide distinct `(provider, model)` pairs that actually carry turn usage.
///
/// The pricing layer uses this to decide which models to fetch prices for. Reading
/// `conversation_turns.usage_json` (instead of the retired daily aggregate) keeps the
/// answer aligned with what the dashboard will display.
pub async fn load_distinct_usage_provider_models_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<Vec<DistinctUsageModelInfo>> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT DISTINCT COALESCE(json_extract(usage_json, '$.p'), '') AS provider, \
                model \
         FROM conversation_turns \
         WHERE tenant_id = ?1 \
           AND usage_json IS NOT NULL \
           AND model IS NOT NULL AND TRIM(model) != '' \
         ORDER BY provider ASC, model ASC",
    )
    .bind(tenant_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(provider, model)| DistinctUsageModelInfo { provider, model })
        .collect())
}

/// 本次同步落库的轮次里出现过的 distinct `(provider, model)`。
///
/// `provider` 取 `usage_json.p`，缺失时返回空串（与定价层 `("", model)` 约定一致）；
/// 没有 `model` 的轮次无法算费，直接排除。
pub async fn load_usage_provider_models_for_sessions_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    session_ids: &[String],
) -> StoreResult<Vec<(String, String)>> {
    if session_ids.is_empty() {
        return Ok(Vec::new());
    }
    build_usage_provider_models_for_sessions_query(tenant_id, session_ids)
        .build_query_as::<(String, String)>()
        .fetch_all(pool)
        .await
        .map_err(crate::backend::store::StoreError::external)
}

/// 把会话列表展开成字面量 `IN (?, ?, ...)` 绑定。
///
/// 旧实现把列表塞进 `json_each(?)`，SQLite 无法把该子查询收缩成索引查找，只能扫过
/// 该租户所有带用量的轮次。字面量绑定让 `(tenant_id, session_id)` 索引重新生效。
fn build_usage_provider_models_for_sessions_query(
    tenant_id: &str,
    session_ids: &[String],
) -> QueryBuilder<Sqlite> {
    let mut builder = QueryBuilder::<Sqlite>::new(
        "SELECT DISTINCT COALESCE(json_extract(t.usage_json, '$.p'), '') AS provider, \
                t.model AS model \
         FROM conversation_turns t INDEXED BY idx_conversation_turns_tenant_session \
         WHERE t.tenant_id = ",
    );
    builder.push_bind(tenant_id);
    builder.push(
        " AND t.usage_json IS NOT NULL \
           AND t.model IS NOT NULL AND TRIM(t.model) != '' \
           AND t.session_id IN (",
    );
    let mut separated = builder.separated(", ");
    for session_id in session_ids {
        separated.push_bind(session_id.as_str());
    }
    separated.push_unseparated(")");
    builder.push(" ORDER BY provider ASC, model ASC");
    builder
}

/// Tenant-wide distinct `(provider, model)` pairs across all observed turns
/// (both `conversation_turns` with or without `usage_json`, and `web_record_turns`).
///
/// When the same trimmed `model` appears both with a non-empty `usage_json.p` and
/// with an empty provider (such as turns without usage or web records), `MAX(provider)`
/// preserves the non-empty provider.
pub async fn load_distinct_observed_provider_models_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
) -> StoreResult<Vec<DistinctUsageModelInfo>> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT MAX(provider) AS provider, model \
         FROM ( \
             SELECT TRIM(model) AS model, \
                    COALESCE(TRIM(json_extract(usage_json, '$.p')), '') AS provider \
             FROM conversation_turns \
             WHERE tenant_id = ?1 \
               AND model IS NOT NULL AND TRIM(model) != '' \
             UNION ALL \
             SELECT TRIM(model) AS model, '' AS provider \
             FROM web_record_turns \
             WHERE tenant_id = ?1 \
               AND model IS NOT NULL AND TRIM(model) != '' \
         ) \
         GROUP BY model \
         ORDER BY provider ASC, model ASC",
    )
    .bind(tenant_id)
    .fetch_all(pool)
    .await?;

    Ok(rows
        .into_iter()
        .map(|(provider, model)| DistinctUsageModelInfo { provider, model })
        .collect())
}

/// Distinct `(provider, model)` pairs observed in the specified synced sessions
/// regardless of whether `usage_json` is populated.
pub async fn load_observed_provider_models_for_sessions_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    session_ids: &[String],
    record_kind: ConversationRecordKind,
) -> StoreResult<Vec<(String, String)>> {
    if session_ids.is_empty() {
        return Ok(Vec::new());
    }
    build_observed_provider_models_for_sessions_query(tenant_id, session_ids, record_kind)
        .build_query_as::<(String, String)>()
        .fetch_all(pool)
        .await
        .map_err(crate::backend::store::StoreError::external)
}

fn build_observed_provider_models_for_sessions_query(
    tenant_id: &str,
    session_ids: &[String],
    record_kind: ConversationRecordKind,
) -> QueryBuilder<Sqlite> {
    let mut builder = match record_kind {
        ConversationRecordKind::Session => QueryBuilder::<Sqlite>::new(
            "SELECT DISTINCT COALESCE(TRIM(json_extract(t.usage_json, '$.p')), '') AS provider, \
                    TRIM(t.model) AS model \
             FROM conversation_turns t INDEXED BY idx_conversation_turns_tenant_session \
             WHERE t.tenant_id = ",
        ),
        ConversationRecordKind::Web => QueryBuilder::<Sqlite>::new(
            "SELECT DISTINCT '' AS provider, \
                    TRIM(t.model) AS model \
             FROM web_record_turns t INDEXED BY idx_web_record_turns_tenant_session \
             WHERE t.tenant_id = ",
        ),
    };
    builder.push_bind(tenant_id.to_string());
    builder.push(" AND t.model IS NOT NULL AND TRIM(t.model) != '' AND t.session_id IN (");
    let mut separated = builder.separated(", ");
    for session_id in session_ids {
        separated.push_bind(session_id.clone());
    }
    separated.push_unseparated(")");
    builder.push(" ORDER BY provider ASC, model ASC");
    builder
}

#[cfg(test)]
#[path = "usage_turn_repo_tests.rs"]
mod tests;
