use crate::model::ConversationRecordKind;
use crate::model::ConversationSessionDetail;
use crate::model::ConversationSessionListItem;
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use sqlx::Sqlite;
use sqlx::SqlitePool;
use std::collections::{BTreeMap, HashMap};

use sqlx::Row;

use super::*;
use crate::model::id::{parse_canonical_session_id_parts, SessionIdBytes};
use crate::storage::three_tier::{
    decode_turn_qa_row, load_session_turns_hydrated_sqlx, resolve_session_row_by_canonical_id,
};

#[derive(Debug, Clone, Default)]
pub struct ConversationSessionListFilter<'a> {
    pub adapter_id: Option<&'a str>,
    pub source_id: Option<&'a str>,
    pub query: Option<&'a str>,
    pub project_path: Option<&'a str>,
    pub since: Option<&'a str>,
    pub until: Option<&'a str>,
    /// 传入父会话完整 ID 时改为列出该父会话名下的子代理会话。
    pub parent_session_id: Option<&'a str>,
    /// 正文命中会话集合（来自 Tantivy 或事实回退）。
    ///
    /// `None` 表示"不做正文匹配"；`Some(空集合)` 表示"正文没有命中"，
    /// 两者语义不同，不能合并成一个布尔。
    pub body_match_session_ids: Option<&'a [String]>,
    /// 规范化原始模型名集合（`LOWER(TRIM(model))`），用于模型标签筛选。
    ///
    /// `None` 表示不做标签过滤；`Some(空集合)` 会在 SQL 层命中不到任何会话，
    /// 但正常流程由 Application 层直接短路，不会走到这里。
    pub matching_raw_models_norm: Option<&'a [String]>,
    /// 规范化受管 Skill slug 集合，用于原生 SQL `EXISTS` 关联 `conversation_skill_invocations`。
    pub skill_slugs: Option<&'a [String]>,
    /// 经由 `TrackedSkillCatalogIndex` 归因收窄后的精确匹配会话集合（避免同名异源/禁用路径误命中）。
    pub skill_match_session_ids: Option<&'a [SessionIdBytes]>,
    pub limit: usize,
    pub offset: usize,
    pub order_asc: bool,
}

async fn load_window_boundary_prompts_sqlx(
    pool: &SqlitePool,
    rows: &[ConversationSessionListItemRow],
) -> StoreResult<HashMap<(SessionIdBytes, i64), String>> {
    let mut keys: Vec<(SessionIdBytes, i64)> = Vec::new();
    for row in rows {
        let Some(sid) = row.session_id_bytes() else {
            continue;
        };
        let (start_idx, end_idx) = row.window_bounds();
        if let Some(i) = start_idx {
            keys.push((sid, i));
        }
        if let Some(i) = end_idx {
            if Some(i) != start_idx {
                keys.push((sid, i));
            }
        }
    }
    let mut prompts = HashMap::new();
    if keys.is_empty() {
        return Ok(prompts);
    }
    for chunk in keys.chunks(200) {
        let mut builder = sqlx::QueryBuilder::<Sqlite>::new(
            "SELECT session_id, turn_index, codec, qa_blob FROM conversation_turn_qa WHERE ",
        );
        let mut sep = builder.separated(" OR ");
        for (sid, idx) in chunk {
            sep.push("(session_id = ")
                .push_bind_unseparated(sid.as_slice())
                .push_unseparated(" AND turn_index = ")
                .push_bind_unseparated(*idx)
                .push_unseparated(")");
        }
        let qa_rows = builder
            .build()
            .fetch_all(pool)
            .await
            .map_err(StoreError::external)?;
        for qa_row in qa_rows {
            let sid_vec: Vec<u8> = qa_row.try_get("session_id").map_err(StoreError::external)?;
            let Ok(sid) = SessionIdBytes::try_from(sid_vec.as_slice()) else {
                continue;
            };
            let turn_index: i64 = qa_row.try_get("turn_index").map_err(StoreError::external)?;
            let qa = decode_turn_qa_row(&qa_row)?;
            prompts.insert((sid, turn_index), qa.p);
        }
    }
    Ok(prompts)
}

pub async fn list_conversation_sessions_filtered_sqlx(
    pool: &SqlitePool,
    filter: ConversationSessionListFilter<'_>,
) -> StoreResult<Vec<ConversationSessionListItem>> {
    let needle = normalize_query(filter.query);
    let id_needle = filter
        .query
        .and_then(crate::model::conversation_id_search_term);
    let project_needle = filter
        .project_path
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_ascii_lowercase);
    let has_window = filter.since.is_some() || filter.until.is_some();
    let parent_sid_bytes: Option<SessionIdBytes> = match filter.parent_session_id {
        Some(raw) => match parse_canonical_session_id_parts(raw) {
            Some((head, _)) => Some(head),
            None => return Ok(Vec::new()),
        },
        None => None,
    };
    let body_match_bytes: Option<Vec<SessionIdBytes>> = filter.body_match_session_ids.map(|ids| {
        ids.iter()
            .filter_map(|raw| parse_canonical_session_id_parts(raw).map(|(h, _)| h))
            .collect()
    });
    let matching_models_json = filter
        .matching_raw_models_norm
        .map(|models| serde_json::to_string(models).unwrap_or_else(|_| "[]".to_string()));
    let skill_slugs_json = filter
        .skill_slugs
        .map(|slugs| serde_json::to_string(slugs).unwrap_or_else(|_| "[]".to_string()));
    let order_dir = if filter.order_asc { "ASC" } else { "DESC" };
    let limit = i64::try_from(filter.limit).map_err(|_| {
        StoreError::external(format!("invalid conversation limit: {}", filter.limit))
    })?;
    let offset = i64::try_from(filter.offset).map_err(|_| {
        StoreError::external(format!("invalid conversation offset: {}", filter.offset))
    })?;

    let mut qb = sqlx::QueryBuilder::<Sqlite>::new(
        "SELECT s.session_id, s.id_hash_tail, s.source_id, s.adapter_id, s.external_id, \
                s.title, s.project_path, s.started_at, s.updated_at, s.source_locator, \
                s.source_fingerprint, s.missing, s.created_at, s.imported_at, \
                s.execution_origin, s.execution_purpose, s.user_visible, s.last_cwd, \
                s.turn_count, s.latest_prompt_preview AS latest_prompt, ",
    );
    if has_window {
        qb.push(
            "(SELECT COUNT(*) FROM conversation_turns t WHERE t.session_id = s.session_id AND (",
        )
        .push_bind(filter.since)
        .push(" IS NULL OR COALESCE(t.started_at, t.imported_at) >= ")
        .push_bind(filter.since)
        .push(") AND (")
        .push_bind(filter.until)
        .push(" IS NULL OR COALESCE(t.started_at, t.imported_at) <= ")
        .push_bind(filter.until)
        .push(
            ")) AS window_turn_count, \
         (SELECT t.turn_index FROM conversation_turns t WHERE t.session_id = s.session_id AND (",
        )
        .push_bind(filter.since)
        .push(" IS NULL OR COALESCE(t.started_at, t.imported_at) >= ")
        .push_bind(filter.since)
        .push(") AND (")
        .push_bind(filter.until)
        .push(" IS NULL OR COALESCE(t.started_at, t.imported_at) <= ")
        .push_bind(filter.until)
        .push(
            ") ORDER BY t.turn_index ASC LIMIT 1) AS window_start_turn_index, \
         (SELECT t.turn_index FROM conversation_turns t WHERE t.session_id = s.session_id AND (",
        )
        .push_bind(filter.since)
        .push(" IS NULL OR COALESCE(t.started_at, t.imported_at) >= ")
        .push_bind(filter.since)
        .push(") AND (")
        .push_bind(filter.until)
        .push(" IS NULL OR COALESCE(t.started_at, t.imported_at) <= ")
        .push_bind(filter.until)
        .push(") ORDER BY t.turn_index DESC LIMIT 1) AS window_end_turn_index ");
    } else {
        qb.push("NULL AS window_turn_count, NULL AS window_start_turn_index, NULL AS window_end_turn_index ");
    }
    qb.push("FROM conversation_sessions s WHERE s.missing = 0 ");

    if let Some(parent_bytes) = parent_sid_bytes {
        qb.push(
            "AND s.user_visible = 0 AND s.execution_origin = 'subagent' AND s.parent_session_id = ",
        )
        .push_bind(parent_bytes.to_vec())
        .push(" ");
    } else {
        qb.push("AND s.user_visible = 1 ");
    }

    if let Some(adapter_id) = filter.adapter_id {
        qb.push("AND s.adapter_id = ")
            .push_bind(adapter_id)
            .push(" ");
    }
    if let Some(source_id) = filter.source_id {
        qb.push("AND s.source_id = ").push_bind(source_id).push(" ");
    }
    if let Some(ref q) = needle {
        qb.push("AND (instr(lower(s.title), ")
            .push_bind(q.as_str())
            .push(") > 0 OR instr(lower(COALESCE(s.project_path, '')), ")
            .push_bind(q.as_str())
            .push(") > 0 OR instr(lower(s.external_id), ")
            .push_bind(q.as_str())
            .push(") > 0");
        if let Some(ref id_q) = id_needle {
            qb.push(" OR instr(lower('conversation-session-' || hex(s.session_id) || hex(s.id_hash_tail)), ")
                .push_bind(id_q.as_str())
                .push(") > 0");
        }
        if let Some(ref ids) = body_match_bytes {
            if !ids.is_empty() {
                qb.push(" OR s.session_id IN (");
                let mut sep = qb.separated(", ");
                for sid in ids {
                    sep.push_bind(sid.as_slice());
                }
                sep.push_unseparated(")");
            }
        }
        qb.push(") ");
    }
    if let Some(ref p) = project_needle {
        qb.push("AND (s.project_path = ")
            .push_bind(p.as_str())
            .push(" OR instr(lower(COALESCE(s.project_path, '')), ")
            .push_bind(p.as_str())
            .push(") > 0) ");
    }
    if has_window {
        qb.push(
            "AND (EXISTS (SELECT 1 FROM conversation_turns t WHERE t.session_id = s.session_id AND (",
        )
        .push_bind(filter.since)
        .push(" IS NULL OR COALESCE(t.started_at, t.imported_at) >= ")
        .push_bind(filter.since)
        .push(") AND (")
        .push_bind(filter.until)
        .push(" IS NULL OR COALESCE(t.started_at, t.imported_at) <= ")
        .push_bind(filter.until)
        .push(")) OR ((")
        .push_bind(filter.since)
        .push(" IS NULL OR COALESCE(s.updated_at, s.imported_at) >= ")
        .push_bind(filter.since)
        .push(") AND (")
        .push_bind(filter.until)
        .push(" IS NULL OR COALESCE(s.updated_at, s.imported_at) <= ")
        .push_bind(filter.until)
        .push("))) ");
    }
    if let Some(ref models_json) = matching_models_json {
        qb.push(
            "AND EXISTS (SELECT 1 FROM conversation_turns mt \
             WHERE mt.session_id = s.session_id \
               AND mt.model IS NOT NULL AND TRIM(mt.model) != '' \
               AND LOWER(TRIM(mt.model)) IN (SELECT value FROM json_each(",
        )
        .push_bind(models_json.as_str())
        .push(
            ")) AND (COALESCE(mt.prompt_kind, '') <> 'system' \
                 OR NOT EXISTS (SELECT 1 FROM conversation_turns ns \
                     WHERE ns.session_id = s.session_id \
                       AND ns.model IS NOT NULL AND TRIM(ns.model) != '' \
                       AND COALESCE(ns.prompt_kind, '') <> 'system'))) ",
        );
    }
    if let Some(ref slugs_json) = skill_slugs_json {
        qb.push(
            "AND EXISTS (SELECT 1 FROM conversation_skill_invocations csi \
             INNER JOIN conversation_turns st \
               ON st.session_id = csi.session_id AND st.turn_index = csi.turn_index \
             WHERE csi.session_id = s.session_id \
               AND COALESCE(st.prompt_kind, '') <> 'system' \
               AND (st.turn_kind IS NULL OR st.turn_kind NOT IN ('subagent', 'agent')) \
               AND csi.skill_slug IN (SELECT value FROM json_each(",
        )
        .push_bind(slugs_json.as_str())
        .push("))) ");
    }
    if let Some(skill_ids) = filter.skill_match_session_ids {
        if skill_ids.is_empty() {
            return Ok(Vec::new());
        }
        // Pack binary session IDs into a single JSON parameter via `unhex()` to avoid hitting
        // SQLite's bind-parameter limit on popular skills.
        let hex_ids: Vec<String> = skill_ids
            .iter()
            .map(|sid| {
                let mut out = String::with_capacity(sid.len() * 2);
                for byte in sid {
                    use std::fmt::Write;
                    let _ = write!(&mut out, "{byte:02x}");
                }
                out
            })
            .collect();
        let hex_json = serde_json::to_string(&hex_ids).unwrap_or_else(|_| "[]".to_string());
        qb.push("AND s.session_id IN (SELECT unhex(value) FROM json_each(")
            .push_bind(hex_json)
            .push(")) ");
    }

    qb.push(format!(
        "ORDER BY COALESCE(s.updated_at, s.imported_at) {order_dir}, s.title ASC LIMIT "
    ))
    .push_bind(limit)
    .push(" OFFSET ")
    .push_bind(offset);

    let rows: Vec<ConversationSessionListItemRow> = qb
        .build_query_as()
        .fetch_all(pool)
        .await
        .map_err(StoreError::external)?;

    let window_prompts = if has_window {
        load_window_boundary_prompts_sqlx(pool, &rows).await?
    } else {
        HashMap::new()
    };

    rows.into_iter()
        .map(|row| {
            let sid = row.session_id_bytes();
            let (start_idx, end_idx) = row.window_bounds();
            let start_prompt = sid
                .zip(start_idx)
                .and_then(|k| window_prompts.get(&k).cloned());
            let end_prompt = sid
                .zip(end_idx)
                .and_then(|k| window_prompts.get(&k).cloned());
            row.into_item(start_prompt, end_prompt)
        })
        .collect()
}

#[allow(dead_code)]
pub async fn list_conversation_sessions_sqlx(
    pool: &SqlitePool,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    query: Option<&str>,
    limit: usize,
    offset: usize,
) -> StoreResult<Vec<ConversationSessionListItem>> {
    list_conversation_sessions_filtered_sqlx(
        pool,
        ConversationSessionListFilter {
            adapter_id,
            source_id,
            query,
            project_path: None,
            since: None,
            until: None,
            parent_session_id: None,
            body_match_session_ids: None,
            matching_raw_models_norm: None,
            skill_slugs: None,
            skill_match_session_ids: None,
            limit,
            offset,
            order_asc: false,
        },
    )
    .await
}

pub(super) const LIST_RECENT_CONVERSATION_SESSIONS_SQL: &str = r#"
        SELECT s.session_id, s.id_hash_tail, s.source_id, s.adapter_id, s.external_id,
               s.title, s.project_path, s.started_at, s.updated_at, s.source_locator,
               s.source_fingerprint, s.missing, s.created_at, s.imported_at,
               s.execution_origin, s.execution_purpose, s.user_visible,
               s.turn_count,
               s.updated_at AS last_activity_at,
               s.last_cwd AS cwd,
               COALESCE(NULLIF(trim(a.name), ''), s.adapter_id) AS source_agent
        FROM conversation_sessions s
        LEFT JOIN conversation_adapters a
          ON a.id = s.adapter_id
        WHERE s.user_visible = 1
          AND s.missing = 0
          AND (
                ?3 = ''
                OR s.project_path IS NULL
                OR (
                    s.project_path <> ?3
                    AND instr(s.project_path, ?3 || '/') <> 1
                )
              )
          AND s.updated_at IS NOT NULL
          AND CASE
                WHEN trim(s.updated_at) GLOB '[0-9]*'
                 AND trim(s.updated_at) NOT GLOB '*[^0-9]*'
                THEN datetime(
                    CASE WHEN length(trim(s.updated_at)) >= 12
                         THEN CAST(trim(s.updated_at) AS REAL) / 1000.0
                         ELSE CAST(trim(s.updated_at) AS REAL)
                    END,
                    'unixepoch'
                )
                ELSE datetime(s.updated_at)
              END >= datetime(?1)
          AND CASE
                WHEN trim(s.updated_at) GLOB '[0-9]*'
                 AND trim(s.updated_at) NOT GLOB '*[^0-9]*'
                THEN datetime(
                    CASE WHEN length(trim(s.updated_at)) >= 12
                         THEN CAST(trim(s.updated_at) AS REAL) / 1000.0
                         ELSE CAST(trim(s.updated_at) AS REAL)
                    END,
                    'unixepoch'
                )
                ELSE datetime(s.updated_at)
              END <= datetime(?2)
        ORDER BY CASE
                   WHEN trim(s.updated_at) GLOB '[0-9]*'
                    AND trim(s.updated_at) NOT GLOB '*[^0-9]*'
                   THEN datetime(
                       CASE WHEN length(trim(s.updated_at)) >= 12
                            THEN CAST(trim(s.updated_at) AS REAL) / 1000.0
                            ELSE CAST(trim(s.updated_at) AS REAL)
                       END,
                       'unixepoch'
                   )
                   ELSE datetime(s.updated_at)
                 END DESC,
                 s.session_id ASC
        "#;

pub async fn list_recent_conversation_sessions_sqlx(
    pool: &SqlitePool,
    cutoff: &str,
    now: &str,
    excluded_project_root: &str,
) -> StoreResult<Vec<RecentConversationSessionRecord>> {
    let rows = sqlx::query_as::<_, RecentConversationSessionRecordRow>(
        LIST_RECENT_CONVERSATION_SESSIONS_SQL,
    )
    .bind(cutoff)
    .bind(now)
    .bind(excluded_project_root)
    .fetch_all(pool)
    .await
    .map_err(StoreError::external)?;

    rows.into_iter()
        .map(RecentConversationSessionRecordRow::into_record)
        .collect()
}

pub async fn load_conversation_session_detail_sqlx(
    pool: &SqlitePool,
    session_id: &str,
) -> StoreResult<ConversationSessionDetail> {
    let (sid_bytes, _tail, session) =
        resolve_session_row_by_canonical_id(pool, ConversationRecordKind::Session, session_id)
            .await?
            .ok_or_else(|| {
                StoreError::external(format!("conversation session not found: {session_id}"))
            })?;
    let turns = load_session_turns_hydrated_sqlx(
        pool,
        ConversationRecordKind::Session,
        &sid_bytes,
        &session.id,
    )
    .await?;
    Ok(ConversationSessionDetail {
        session,
        short_id: String::new(),
        turns,
        resolved_model_tags: BTreeMap::new(),
    })
}
