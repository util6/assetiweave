//! Session 级模型轮次统计：列表标签聚合的唯一 SQL 来源。
//!
//! 统计口径与 `aggregate_session_model_tags`（域层纯逻辑）共享同一份事实：
//! 每个 `(session_id, TRIM(model))` 分组同时给出「非系统轮」与「全部轮」计数，
//! 由域层决定采用哪一列，从而保证列表展示与列表筛选在系统轮边界上严格等价。

use super::*;
use std::collections::HashMap;

/// 一次批量查询覆盖的会话数上限，避免超出 SQLite 绑定变量上限。
const SESSION_ID_CHUNK_SIZE: usize = 400;

/// 单个会话内某个原始模型名的轮次分布。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionModelTurnCount {
    pub session_id: String,
    pub raw_model: String,
    pub non_system_count: usize,
    pub total_count: usize,
}

fn turn_scan_index(record_kind: ConversationRecordKind) -> &'static str {
    match record_kind {
        ConversationRecordKind::Session => "idx_conversation_turns_tenant_session_model",
        ConversationRecordKind::Web => "idx_web_record_turns_tenant_session_model",
    }
}

/// 按 `session_id IN (...)` 批量聚合各会话的模型轮次分布。
///
/// 返回 `session_id -> Vec<SessionModelTurnCount>`；空入参直接返回空映射，
/// 不发起任何 SQL。
pub async fn load_session_model_turn_counts_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    record_kind: ConversationRecordKind,
    session_ids: &[String],
) -> StoreResult<HashMap<String, Vec<SessionModelTurnCount>>> {
    if session_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let mut unique_ids: Vec<&str> = Vec::with_capacity(session_ids.len());
    let mut seen = std::collections::HashSet::new();
    for session_id in session_ids {
        let trimmed = session_id.trim();
        if trimmed.is_empty() || !seen.insert(trimmed) {
            continue;
        }
        unique_ids.push(trimmed);
    }
    if unique_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let tables = record_kind.tables();
    let index = turn_scan_index(record_kind);
    let mut grouped: HashMap<String, Vec<SessionModelTurnCount>> = HashMap::new();

    for chunk in unique_ids.chunks(SESSION_ID_CHUNK_SIZE) {
        let mut builder = sqlx::QueryBuilder::<Sqlite>::new(format!(
            "SELECT t.session_id, TRIM(t.model) AS raw_model, \
                    SUM(CASE WHEN COALESCE(json_extract(t.process, '$.prompt_kind'), '') <> 'system' \
                        THEN 1 ELSE 0 END) AS non_system_count, \
                    COUNT(*) AS total_count \
             FROM {} t INDEXED BY {} \
             WHERE t.tenant_id = ",
            tables.turns, index
        ));
        builder.push_bind(tenant_id);
        builder.push(" AND t.model IS NOT NULL AND TRIM(t.model) != '' AND t.session_id IN (");
        for (position, session_id) in chunk.iter().enumerate() {
            if position > 0 {
                builder.push(", ");
            }
            builder.push_bind(*session_id);
        }
        builder.push(") GROUP BY t.session_id, TRIM(t.model)");

        let rows = builder
            .build_query_as::<(String, String, i64, i64)>()
            .fetch_all(pool)
            .await
            .map_err(StoreError::external)?;

        for (session_id, raw_model, non_system_count, total_count) in rows {
            grouped
                .entry(session_id.clone())
                .or_default()
                .push(SessionModelTurnCount {
                    session_id,
                    raw_model,
                    non_system_count: usize::try_from(non_system_count).map_err(|_| {
                        StoreError::external("invalid non-system turn count for model tags")
                    })?,
                    total_count: usize::try_from(total_count)
                        .map_err(|_| StoreError::external("invalid turn count for model tags"))?,
                });
        }
    }

    Ok(grouped)
}

/// 生成「非系统轮优先、全系统轮回退」的模型标签 `EXISTS` 过滤片段。
///
/// 内层 `NOT EXISTS` 同步要求 `ns.model` 非空，保证与 `load_session_model_turn_counts_sqlx`
/// （忽略无 `model` 轮）在「无模型常规轮 + 有模型系统轮」边界下严格数学等价。
pub fn model_tag_filter_sql_predicate(turns_table: &str, param_index: usize) -> String {
    format!(
        "(?{param_index} IS NULL OR EXISTS (\
            SELECT 1 FROM {turns_table} mt \
            WHERE mt.tenant_id = s.tenant_id \
              AND mt.session_id = s.id \
              AND mt.model IS NOT NULL \
              AND TRIM(mt.model) != '' \
              AND LOWER(TRIM(mt.model)) IN (SELECT value FROM json_each(?{param_index})) \
              AND (\
                  COALESCE(json_extract(mt.process, '$.prompt_kind'), '') <> 'system' \
                  OR NOT EXISTS (\
                      SELECT 1 FROM {turns_table} ns \
                      WHERE ns.tenant_id = s.tenant_id \
                        AND ns.session_id = s.id \
                        AND ns.model IS NOT NULL \
                        AND TRIM(ns.model) != '' \
                        AND COALESCE(json_extract(ns.process, '$.prompt_kind'), '') <> 'system'\
                  )\
              )\
        ))"
    )
}

#[cfg(test)]
#[path = "model_tags_tests.rs"]
mod tests;
