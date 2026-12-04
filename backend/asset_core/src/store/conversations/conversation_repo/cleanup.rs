//! 对话历史安全清理的存储原语（#305）。
//!
//! 三个能力在这里收口，供上层候选盘点与受控清理直接调用：
//! 1. 清理墓碑：按「租户 + 来源 + 外部标识」记录人工清理，供导入路径跳过；
//! 2. 候选查询：一次性取出正常会话与 `missing` 僵尸会话（现有列表语义不变）；
//! 3. 级联删除：单事务内 parts → turns → 子代理会话（递归）→ sessions，并置索引待重建。

use super::*;

/// 一次人工清理的墓碑记录。
///
/// 身份是 `(tenant_id, source_id, external_id)`：会话主键会随来源重建而变化，
/// 但「这条外部会话被人主动遗忘过」这个事实必须绑在外部身份上。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationCleanupTombstone {
    pub session_id: String,
    pub source_id: String,
    pub external_id: String,
    pub category: Option<String>,
    pub reason: Option<String>,
    pub cleaned_at: String,
}

/// 写入（或刷新）一条清理墓碑。
///
/// 同一身份重复清理时只更新分类、原因与清理时间，不新增行——墓碑表的主键
/// 就是外部身份本身。
pub async fn upsert_conversation_cleanup_tombstone_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    tombstone: &ConversationCleanupTombstone,
) -> StoreResult<()> {
    sqlx::query(
        r#"
        INSERT INTO conversation_cleanup_tombstones (
            tenant_id, source_id, external_id, session_id, category, reason, cleaned_at
        )
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
        ON CONFLICT(tenant_id, source_id, external_id) DO UPDATE SET
            session_id = excluded.session_id,
            category = excluded.category,
            reason = excluded.reason,
            cleaned_at = excluded.cleaned_at
        "#,
    )
    .bind(tenant_id)
    .bind(&tombstone.source_id)
    .bind(&tombstone.external_id)
    .bind(&tombstone.session_id)
    .bind(&tombstone.category)
    .bind(&tombstone.reason)
    .bind(&tombstone.cleaned_at)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?;
    Ok(())
}

/// 清理候选行的筛选条件。
#[derive(Debug, Clone, Copy, Default)]
pub struct ConversationCleanupCandidateFilter<'a> {
    pub source_id: Option<&'a str>,
    /// 是否把 `missing = 1` 的僵尸会话也纳入候选。
    ///
    /// 现有会话列表恒为 `false` 语义（永远看不到 missing）；候选盘点需要显式打开。
    pub include_missing: bool,
    /// 是否纳入 `user_visible = 0` 的隐藏会话（子代理、运行时内部会话）。
    pub include_hidden: bool,
}

/// 一条清理候选会话。
///
/// `short_id` / `first_prompt` / `turn_count` / `estimated_bytes` 都是派生字段：
/// 判定「低价值噪音」与「预估可回收空间」都不需要再去加载整条会话。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationCleanupCandidateRow {
    pub session_id: String,
    pub short_id: String,
    pub external_id: String,
    pub title: String,
    pub source_id: String,
    pub adapter_id: String,
    pub missing: bool,
    pub execution_origin: String,
    pub user_visible: bool,
    pub first_prompt: Option<String>,
    pub turn_count: i64,
    pub estimated_bytes: i64,
    pub updated_at: Option<String>,
    pub imported_at: String,
}

#[derive(Debug, FromRow)]
struct ConversationCleanupCandidateRowSqlx {
    id: String,
    external_id: String,
    title: String,
    source_id: String,
    adapter_id: String,
    missing: i64,
    execution_origin: String,
    user_visible: i64,
    first_prompt: Option<String>,
    turn_count: i64,
    estimated_bytes: i64,
    updated_at: Option<String>,
    imported_at: String,
}

/// 一次性取出「正常会话 + `missing` 僵尸会话」的候选行。
///
/// 刻意不复用 `list_conversation_sessions_filtered_sqlx`：那条路径硬编码
/// `missing = 0` 且带检索命中、模型标签等列表语义，改它会污染用户可见列表。
pub async fn list_conversation_cleanup_candidates_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    filter: ConversationCleanupCandidateFilter<'_>,
) -> StoreResult<Vec<ConversationCleanupCandidateRow>> {
    let rows = sqlx::query_as::<_, ConversationCleanupCandidateRowSqlx>(
        r#"
        SELECT s.id, s.external_id, s.title, s.source_id, s.adapter_id, s.missing,
               s.execution_origin, s.user_visible, s.updated_at, s.imported_at,
               (
                   SELECT COUNT(*)
                   FROM conversation_turns t
                   WHERE t.tenant_id = s.tenant_id AND t.session_id = s.id
               ) AS turn_count,
               (
                   SELECT t.prompt
                   FROM conversation_turns t
                   WHERE t.tenant_id = s.tenant_id AND t.session_id = s.id
                   ORDER BY t.turn_index ASC
                   LIMIT 1
               ) AS first_prompt,
               COALESCE((
                   SELECT SUM(
                       length(CAST(COALESCE(t.prompt, '') AS BLOB))
                       + length(CAST(COALESCE(t.process, '') AS BLOB))
                       + length(CAST(COALESCE(t.response, '') AS BLOB))
                   )
                   FROM conversation_turns t
                   WHERE t.tenant_id = s.tenant_id AND t.session_id = s.id
               ), 0) + COALESCE((
                   SELECT SUM(
                       length(CAST(COALESCE(p.content, '') AS BLOB))
                       + length(CAST(COALESCE(p.attrs_json, '') AS BLOB))
                       + length(CAST(COALESCE(p.translated_text, '') AS BLOB))
                   )
                   FROM conversation_parts p
                   JOIN conversation_turns t
                     ON t.tenant_id = p.tenant_id AND t.id = p.turn_id
                   WHERE p.tenant_id = s.tenant_id AND t.session_id = s.id
               ), 0) AS estimated_bytes
        FROM conversation_sessions s
        WHERE s.tenant_id = ?1
          AND (?2 IS NULL OR s.source_id = ?2)
          AND (?3 = 1 OR s.missing = 0)
          AND (?4 = 1 OR s.user_visible = 1)
        ORDER BY s.source_id ASC, s.id ASC
        "#,
    )
    .bind(tenant_id)
    .bind(filter.source_id)
    .bind(i64::from(filter.include_missing))
    .bind(i64::from(filter.include_hidden))
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;

    Ok(rows
        .into_iter()
        .map(|row| ConversationCleanupCandidateRow {
            short_id: crate::backend::domain::conversations::conversation_id_fragment(&row.id),
            session_id: row.id,
            external_id: row.external_id,
            title: row.title,
            source_id: row.source_id,
            adapter_id: row.adapter_id,
            missing: row.missing == 1,
            execution_origin: row.execution_origin,
            user_visible: row.user_visible != 0,
            first_prompt: row.first_prompt,
            turn_count: row.turn_count,
            estimated_bytes: row.estimated_bytes,
            updated_at: row.updated_at,
            imported_at: row.imported_at,
        })
        .collect())
}

/// 该外部会话是否已被人工清理。
///
/// 导入路径在写入会话前调用；命中即整会话跳过，未命中行为与今天完全一致。
pub async fn conversation_cleanup_tombstone_exists_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    source_id: &str,
    external_id: &str,
) -> StoreResult<bool> {
    sqlx::query_scalar(
        r#"
        SELECT EXISTS(
            SELECT 1 FROM conversation_cleanup_tombstones
            WHERE tenant_id = ?1 AND source_id = ?2 AND external_id = ?3
        )
        "#,
    )
    .bind(tenant_id)
    .bind(source_id)
    .bind(external_id)
    .fetch_one(pool)
    .await
    .map_err(StoreError::external)
}

/// 事务内版本的墓碑判定，供导入路径在既有写事务里复用。
pub(super) async fn conversation_cleanup_tombstone_exists_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    source_id: &str,
    external_id: &str,
) -> StoreResult<bool> {
    sqlx::query_scalar(
        r#"
        SELECT EXISTS(
            SELECT 1 FROM conversation_cleanup_tombstones
            WHERE tenant_id = ?1 AND source_id = ?2 AND external_id = ?3
        )
        "#,
    )
    .bind(tenant_id)
    .bind(source_id)
    .bind(external_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(StoreError::external)
}

/// 级联删除的各类删除计数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConversationCleanupDeleteCounts {
    /// 删除的 `conversation_sessions` 行总数（含后代子代理会话）。
    pub sessions: usize,
    /// 其中作为后代被连带删除的子代理会话数。
    pub subagent_sessions: usize,
    pub turns: usize,
    pub parts: usize,
}

/// 一次级联删除的事务结果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversationCleanupDeleteResult {
    pub deleted: ConversationCleanupDeleteCounts,
    /// 实际写入的墓碑（只覆盖调用方显式点名的根会话）。
    pub tombstoned: Vec<ConversationCleanupTombstone>,
    /// 调用方点名但库里不存在的会话标识。
    pub not_found_session_ids: Vec<String>,
    pub search_source_revision: i64,
    pub search_index_health: Option<String>,
}

/// 按会话标识集合做级联删除（自建立即写事务并提交）。
///
/// 顺序固定为 parts → turns → 递归子代理会话 → sessions，全部在单事务内完成；
/// 同一事务内递增对话检索源修订号并写入墓碑，任何一步失败都整体回滚。
pub async fn delete_conversation_sessions_cascade_sqlx(
    pool: &SqlitePool,
    tenant_id: &str,
    session_ids: &[String],
    category: Option<&str>,
    reason: Option<&str>,
) -> StoreResult<ConversationCleanupDeleteResult> {
    if session_ids.is_empty() {
        return Ok(ConversationCleanupDeleteResult::default());
    }
    let mut tx = begin_immediate_with_retry(pool, 8).await?;
    let result = delete_conversation_sessions_cascade_sqlx_tx(
        &mut tx,
        tenant_id,
        session_ids,
        category,
        reason,
    )
    .await?;
    tx.commit().await.map_err(StoreError::external)?;
    Ok(result)
}

/// 事务内版本的级联删除，供上层把清理并入更大的写事务。
pub async fn delete_conversation_sessions_cascade_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tenant_id: &str,
    session_ids: &[String],
    category: Option<&str>,
    reason: Option<&str>,
) -> StoreResult<ConversationCleanupDeleteResult> {
    if session_ids.is_empty() {
        return Ok(ConversationCleanupDeleteResult::default());
    }
    let cleaned_at = Utc::now().to_rfc3339();
    let requested = serde_json::to_string(session_ids).unwrap_or_else(|_| "[]".to_string());

    // 只有真实存在的根会话才可能被删除或写墓碑；其余如实回报 not_found。
    let root_rows = sqlx::query_as::<_, (String, String, String)>(
        r#"
        SELECT id, source_id, external_id
        FROM conversation_sessions
        WHERE tenant_id = ?1
          AND id IN (SELECT value FROM json_each(?2))
        ORDER BY id ASC
        "#,
    )
    .bind(tenant_id)
    .bind(&requested)
    .fetch_all(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    let found_root_ids: BTreeSet<String> = root_rows.iter().map(|row| row.0.clone()).collect();
    let not_found_session_ids: Vec<String> = session_ids
        .iter()
        .filter(|id| !found_root_ids.contains(*id))
        .cloned()
        .collect();

    if root_rows.is_empty() {
        return Ok(ConversationCleanupDeleteResult {
            not_found_session_ids,
            ..Default::default()
        });
    }

    // 递归收敛「父会话 + 全部后代子代理会话」。
    //
    // 子会话的父子关系只存在于 `execution_purpose.parent_session_id`，没有外键，
    // 因此必须自己走闭包；`UNION`（而非 `UNION ALL`）顺带兜住异常数据的环。
    let tree_ids: Vec<String> = sqlx::query_scalar(
        r#"
        WITH RECURSIVE tree(id) AS (
            SELECT value FROM json_each(?2)
            UNION
            SELECT s.id
            FROM conversation_sessions s
            JOIN tree ON json_valid(s.execution_purpose)
                     AND json_extract(s.execution_purpose, '$.parent_session_id') = tree.id
            WHERE s.tenant_id = ?1
        )
        SELECT DISTINCT t.id
        FROM tree t
        JOIN conversation_sessions s ON s.tenant_id = ?1 AND s.id = t.id
        ORDER BY t.id ASC
        "#,
    )
    .bind(tenant_id)
    .bind(&requested)
    .fetch_all(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    let tree_json = serde_json::to_string(&tree_ids).unwrap_or_else(|_| "[]".to_string());

    let parts_deleted = sqlx::query(
        r#"
        DELETE FROM conversation_parts
        WHERE tenant_id = ?1
          AND turn_id IN (
            SELECT id FROM conversation_turns
            WHERE tenant_id = ?1
              AND session_id IN (SELECT value FROM json_each(?2))
          )
        "#,
    )
    .bind(tenant_id)
    .bind(&tree_json)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?
    .rows_affected();

    let turns_deleted = sqlx::query(
        r#"
        DELETE FROM conversation_turns
        WHERE tenant_id = ?1
          AND session_id IN (SELECT value FROM json_each(?2))
        "#,
    )
    .bind(tenant_id)
    .bind(&tree_json)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?
    .rows_affected();

    let sessions_deleted = sqlx::query(
        r#"
        DELETE FROM conversation_sessions
        WHERE tenant_id = ?1
          AND id IN (SELECT value FROM json_each(?2))
        "#,
    )
    .bind(tenant_id)
    .bind(&tree_json)
    .execute(&mut **tx)
    .await
    .map_err(StoreError::external)?
    .rows_affected();

    // #345: one cascade delete batch → exactly one `conversations` bump, and
    // only when rows actually disappeared.
    if sessions_deleted > 0 {
        crate::backend::store::bump_state_revision_sqlx(
            &mut **tx,
            tenant_id,
            crate::backend::domain::StateDomain::Conversations,
        )
        .await
        .map_err(StoreError::external)?;
    }

    let search_source_revision =
        super::super::search_index_repo::bump_conversation_search_source_revision_sqlx_tx(
            &mut *tx, tenant_id,
        )
        .await?;
    let search_index_health = sqlx::query_scalar::<_, String>(
        "SELECT health FROM conversation_search_index_state WHERE tenant_id = ?1",
    )
    .bind(tenant_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(StoreError::external)?;

    let mut tombstoned = Vec::with_capacity(root_rows.len());
    for (session_id, source_id, external_id) in root_rows {
        let tombstone = ConversationCleanupTombstone {
            session_id,
            source_id,
            external_id,
            category: category.map(str::to_string),
            reason: reason.map(str::to_string),
            cleaned_at: cleaned_at.clone(),
        };
        upsert_conversation_cleanup_tombstone_sqlx_tx(tx, tenant_id, &tombstone).await?;
        tombstoned.push(tombstone);
    }

    let sessions = usize::try_from(sessions_deleted)
        .map_err(|_| StoreError::external("invalid deleted session count"))?;
    Ok(ConversationCleanupDeleteResult {
        deleted: ConversationCleanupDeleteCounts {
            sessions,
            subagent_sessions: sessions.saturating_sub(found_root_ids.len()),
            turns: usize::try_from(turns_deleted)
                .map_err(|_| StoreError::external("invalid deleted turn count"))?,
            parts: usize::try_from(parts_deleted)
                .map_err(|_| StoreError::external("invalid deleted part count"))?,
        },
        tombstoned,
        not_found_session_ids,
        search_source_revision,
        search_index_health,
    })
}

#[cfg(test)]
#[path = "cleanup_tests.rs"]
mod tests;
