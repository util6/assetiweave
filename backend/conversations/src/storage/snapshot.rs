//! 会话快照整包替换（ADR-0023）。
//!
//! 对话适配器每次返回的都是单个会话的完整快照，宿主又普遍支持回滚与分支切换，
//! 因此落库粒度统一收口在会话级：版本未变直接短路，版本变化就在单事务里
//! 把该会话的内容事实与交互轮次整体清空后重写。
//!
//! 本层只写业务事实（`conversation_sessions` / `turns` / `parts`）。搜索索引是只读派生产物，
//! 由事实提交后的事件消费者异步推进；旋钮对账（missing / resurrect）属于冷路径，
//! 父快照替换也不承担子会话的物理清理——本地资产遵循保险箱语义。
//!
//! 轮次身份只表达"某会话的第几轮"（`sha256(session_id, turn_index)`），
//! 适配器提供的 `external_id` 降级为导入期的内存临时源键，仅用于解析子代理父子关系。

use std::collections::HashMap;

use crate::model::resolve_turn_started_at;
use crate::model::triad::{merge_turn_triad, split_normalized_turn, TriadPart, TurnProcess};
use crate::model::{
    derive_turn_id, ConversationPart, ConversationRecordKind, ConversationSession,
    ConversationTurn, NormalizedConversationTurn, NormalizedSkillMention,
};
use crate::pricing::usage::TurnUsage;
use asset_core::db::{StoreError, StoreResult};

use super::subagent::{annotate_subagent_anchors, SUBAGENT_EXECUTION_ORIGIN};

/// 两族记录在物理表名、零件列结构与主键前缀上的唯一映射。
///
/// 快照写入与启动期修复钩子共用同一份定义，避免两处各写一遍再慢慢漂移。
#[derive(Debug, Clone, Copy)]
pub(crate) struct RecordTables {
    pub(crate) turns: &'static str,
    pub(crate) parts: &'static str,
    pub(crate) turn_id_prefix: &'static str,
    pub(crate) part_id_prefix: &'static str,
}

impl ConversationRecordKind {
    pub(crate) fn record_tables(self) -> RecordTables {
        match self {
            ConversationRecordKind::Session => RecordTables {
                turns: "conversation_turns",
                parts: "conversation_parts",
                turn_id_prefix: "conversation-turn",
                part_id_prefix: "conversation-part",
            },
            ConversationRecordKind::Web => RecordTables {
                turns: "web_record_turns",
                parts: "web_record_parts",
                turn_id_prefix: "web-record-turn",
                part_id_prefix: "web-record-part",
            },
        }
    }
}

/// 一个已定位身份的轮次及其拆解出的内容事实。
#[derive(Debug, Clone)]
pub(crate) struct PreparedTurn {
    pub turn: ConversationTurn,
    pub parts: Vec<TriadPart>,
    pub skill_mentions: Vec<NormalizedSkillMention>,
}

/// 把被「空 `user_text`」过滤掉的轮次用量并给相邻有效轮。
///
/// 返回与 `turns` 等长的用量数组：位置仍是宿主原始下标，`prepare_session_snapshot`
/// 在重排 `turn_index = 0..N` **之前**按下标取值，保证归并不越位。
///
/// 归并规则：优先并入前一个有效轮，没有则并入后一个；整段没有有效轮时丢弃并记 debug。
/// 逐项 Token 相加，`provider` 取宿主轮；费用币种冲突时丢弃 `hc`、保留 Token。
fn merge_orphan_turn_usages(turns: &[NormalizedConversationTurn]) -> Vec<Option<TurnUsage>> {
    let mut usages = turns
        .iter()
        .map(|turn| turn.usage.clone())
        .collect::<Vec<_>>();
    let valid_indices = turns
        .iter()
        .enumerate()
        .filter(|(_, turn)| !turn.prompt.trim().is_empty())
        .map(|(index, _)| index)
        .collect::<Vec<_>>();

    for (index, turn) in turns.iter().enumerate() {
        if !turn.prompt.trim().is_empty() {
            continue;
        }
        let Some(usage) = usages[index].take().filter(TurnUsage::has_tokens) else {
            continue;
        };
        if valid_indices.is_empty() {
            tracing::debug!(
                orphan_turn_index = index,
                "discarding turn usage: snapshot has no valid human turn to absorb it"
            );
            continue;
        }
        let target = valid_indices
            .iter()
            .rev()
            .find(|candidate| **candidate < index)
            .copied()
            .or_else(|| {
                valid_indices
                    .iter()
                    .find(|candidate| **candidate > index)
                    .copied()
            });
        let Some(target) = target else {
            tracing::debug!(
                orphan_turn_index = index,
                "discarding turn usage: no adjacent valid turn"
            );
            continue;
        };
        match usages[target].as_mut() {
            Some(host) => host.merge_from(&usage),
            None => usages[target] = Some(usage),
        }
    }
    usages
}

/// 把一次会话快照准备成可直接落库的轮次序列。
///
/// 纯内存同步计算：先把空轮次的用量并给相邻有效轮，再过滤空白轮次、
/// 按数组顺序重排 `turn_index = 0..N`、算出位置主键，随后第二遍拆解三元组与内容事实；
/// 父轮次里的子代理锚点在此补算确定性 `child_session_id`。
#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_session_snapshot(
    kind: ConversationRecordKind,
    source_id: &str,
    session_id: &str,
    adapter_id: &str,
    execution_origin: Option<&str>,
    session_user_visible: bool,
    session_started_at: Option<&str>,
    session_updated_at: Option<&str>,
    turns: &[NormalizedConversationTurn],
    now: &str,
) -> Vec<PreparedTurn> {
    let tables = kind.record_tables();
    // 用量归并必须发生在 turn_index 重排之前：此处下标仍是宿主原始顺序。
    let turn_usages = merge_orphan_turn_usages(turns);
    let valid_turns = turns
        .iter()
        .enumerate()
        .filter(|(_, turn)| !turn.prompt.trim().is_empty())
        .collect::<Vec<_>>();

    let mut source_key_to_turn_id = HashMap::<String, String>::new();
    let mut turn_ids = Vec::with_capacity(valid_turns.len());
    for (index, (_, turn)) in valid_turns.iter().enumerate() {
        let turn_id = derive_turn_id(tables.turn_id_prefix, session_id, index as i64);
        if let Some(key) = turn.source_key() {
            source_key_to_turn_id
                .entry(key.to_string())
                .or_insert_with(|| turn_id.clone());
        }
        turn_ids.push(turn_id);
    }

    let split_adapter_id = match kind {
        ConversationRecordKind::Session => adapter_id,
        ConversationRecordKind::Web => "web",
    };
    // 子代理会话自身也是"1 问 = 1 轮"，但它的首轮把逐轮工具链与最终汇报压进了同一轮，
    // 汇报之后可能还跟着一次工具执行，和三段式"取最后一条助手输出"的规则不一致。
    let is_subagent_session =
        matches!(execution_origin, Some(origin) if origin == SUBAGENT_EXECUTION_ORIGIN);
    let detect_anchors = matches!(kind, ConversationRecordKind::Session);

    let mut prepared = Vec::with_capacity(valid_turns.len());
    for (index, (source_index, turn)) in valid_turns.into_iter().enumerate() {
        let turn_id = turn_ids[index].clone();
        let turn_index = index as i64;
        let mut triad = split_normalized_turn(split_adapter_id, &turn.prompt, &turn.parts);
        if detect_anchors {
            annotate_subagent_anchors(source_id, &turn.parts, &mut triad);
        }
        if (is_subagent_session || turn.is_subagent())
            && matches!(kind, ConversationRecordKind::Session)
        {
            triad.promote_trailing_assistant_output(&turn.parts);
        }

        let parent_turn_id = turn
            .parent_external_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .and_then(|key| source_key_to_turn_id.get(key).cloned());
        let title = turn.title.clone();
        let turn_kind = turn.turn_kind.clone();
        let agent_role = turn.agent_role.clone();
        let prompt_kind = turn.prompt_kind.clone();
        let prompt_tag = prompt_kind
            .is_some()
            .then(|| turn.prompt_tag.clone())
            .flatten();

        if title.is_some()
            || turn_kind.is_some()
            || agent_role.is_some()
            || parent_turn_id.is_some()
            || prompt_kind.is_some()
            || prompt_tag.is_some()
        {
            let process = triad.process.get_or_insert_with(TurnProcess::default);
            if title.is_some() {
                process.title = title.clone();
            }
            if turn_kind.is_some() {
                process.turn_kind = turn_kind.clone();
            }
            if agent_role.is_some() {
                process.agent_role = agent_role.clone();
            }
            if parent_turn_id.is_some() {
                process.parent_turn_id = parent_turn_id.clone();
            }
            if prompt_kind.is_some() {
                process.prompt_kind = prompt_kind.clone();
            }
            if prompt_tag.is_some() {
                process.prompt_tag = prompt_tag.clone();
            }
        }

        // 落库前把 cwd 折成便携锚点。放在这里而不是 `split` 内部，是因为 `split` 里有
        // 「多个命令的 cwd 相同才提升到顶层」的字符串比较，折叠若提前介入会改变该判断。
        if let Some(process) = triad.process.as_mut() {
            fold_turn_process_paths(process);
        }
        let process_json = triad
            .process
            .as_ref()
            .filter(|process| !process.is_empty())
            .map(|process| serde_json::to_string(process).unwrap_or_default());
        let started_at = resolve_turn_started_at(
            turn.started_at.as_deref(),
            session_updated_at,
            session_started_at,
            now,
        );

        let skill_mentions = if matches!(kind, ConversationRecordKind::Session)
            && crate::storage::skill_invocations::is_turn_eligible_for_skill_invocations(
                session_user_visible,
                prompt_kind.as_deref(),
                turn_kind.as_deref(),
            ) {
            turn.skill_mentions.clone()
        } else {
            Vec::new()
        };

        prepared.push(PreparedTurn {
            turn: ConversationTurn {
                id: turn_id,
                session_id: session_id.to_string(),
                turn_index,
                prompt: triad.prompt,
                title,
                started_at,
                ended_at: turn.ended_at.clone(),
                imported_at: now.to_string(),
                model: turn.model.clone(),
                process: process_json,
                response: triad.response,
                turn_kind,
                agent_role,
                parent_turn_id,
                usage: turn_usages[source_index]
                    .clone()
                    .filter(TurnUsage::has_tokens),
                prompt_kind,
                prompt_tag,
            },
            parts: fold_part_attrs_paths(triad.parts),
            skill_mentions,
        });
    }
    prepared
}

#[derive(Debug, Clone)]
pub(crate) struct ExistingTurnSnapshot {
    pub turn: ConversationTurn,
    pub parts: Vec<TriadPart>,
}

pub(crate) async fn load_existing_session_snapshot_sqlx_tx(
    conn: &mut sqlx::SqliteConnection,
    kind: ConversationRecordKind,
    session_id: &str,
) -> StoreResult<(Option<String>, Vec<ExistingTurnSnapshot>)> {
    load_existing_session_snapshot_with_conn(conn, kind, session_id).await
}

pub(crate) async fn load_existing_session_snapshot_with_conn(
    conn: &mut sqlx::SqliteConnection,
    kind: ConversationRecordKind,
    session_id: &str,
) -> StoreResult<(Option<String>, Vec<ExistingTurnSnapshot>)> {
    use super::three_tier::{
        build_session_canonical_id, decode_turn_doc_row, decode_turn_qa_row, ThreeTierTables,
    };
    use crate::model::id::parse_canonical_session_id_parts;
    use crate::model::turn_doc::{StoredTurnPart, TurnDocV1, TurnQaV1};
    use sqlx::Row;

    let Some((sid_bytes, tail_bytes)) = parse_canonical_session_id_parts(session_id) else {
        return Ok((None, Vec::new()));
    };
    let tables = ThreeTierTables::for_kind(kind);
    let existing_fp = if matches!(kind, ConversationRecordKind::Session) {
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT source_fingerprint FROM conversation_sessions WHERE session_id = ?1",
        )
        .bind(sid_bytes.as_slice())
        .fetch_optional(&mut *conn)
        .await
        .map_err(StoreError::external)?
        .flatten()
    } else {
        None
    };

    let usage_column = if tables.has_usage {
        "t.usage_json"
    } else {
        "NULL AS usage_json"
    };
    let canonical_sid = build_session_canonical_id(kind, &sid_bytes, &tail_bytes);
    let turn_sql = format!(
        "SELECT t.turn_index, t.parent_turn_idx, t.prompt_kind, t.prompt_tag, t.turn_kind, \
                t.agent_role, t.title, t.started_at, t.ended_at, t.model, t.imported_at, \
                {usage_column} \
         FROM {turns} t WHERE t.session_id = ?1 ORDER BY t.turn_index ASC",
        turns = tables.turns,
    );
    let turn_rows = sqlx::query(sqlx::AssertSqlSafe(turn_sql))
        .bind(sid_bytes.as_slice())
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    if turn_rows.is_empty() {
        return Ok((existing_fp, Vec::new()));
    }

    let qa_sql = format!(
        "SELECT turn_index, codec, qa_blob FROM {} WHERE session_id = ?1",
        tables.qa
    );
    let qa_rows = sqlx::query(sqlx::AssertSqlSafe(qa_sql))
        .bind(sid_bytes.as_slice())
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    let mut qa_by_idx = HashMap::with_capacity(qa_rows.len());
    for r in qa_rows {
        let idx: i64 = r.try_get("turn_index").map_err(StoreError::external)?;
        qa_by_idx.insert(idx, decode_turn_qa_row(&r)?);
    }

    let doc_sql = format!(
        "SELECT turn_index, codec, doc_blob FROM {} WHERE session_id = ?1",
        tables.docs
    );
    let doc_rows = sqlx::query(sqlx::AssertSqlSafe(doc_sql))
        .bind(sid_bytes.as_slice())
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;
    let mut doc_by_idx = HashMap::with_capacity(doc_rows.len());
    for r in doc_rows {
        let idx: i64 = r.try_get("turn_index").map_err(StoreError::external)?;
        doc_by_idx.insert(idx, decode_turn_doc_row(&r)?);
    }

    let mut turns = Vec::with_capacity(turn_rows.len());
    for row in turn_rows {
        let turn_index: i64 = row.try_get("turn_index").map_err(StoreError::external)?;
        let turn_id = derive_turn_id(tables.turn_id_prefix, &canonical_sid, turn_index);
        let qa: TurnQaV1 = qa_by_idx.remove(&turn_index).unwrap_or_default();
        let doc: TurnDocV1 = doc_by_idx.remove(&turn_index).unwrap_or_default();
        let parent_turn_idx: Option<i64> = row
            .try_get("parent_turn_idx")
            .map_err(StoreError::external)?;
        let parent_turn_id =
            parent_turn_idx.map(|i| derive_turn_id(tables.turn_id_prefix, &canonical_sid, i));
        let process_raw = doc
            .process
            .as_ref()
            .filter(|p| !p.is_empty())
            .and_then(|p| serde_json::to_string(p).ok());
        let usage_json: Option<String> = row.try_get("usage_json").map_err(StoreError::external)?;
        let parts: Vec<TriadPart> = doc
            .parts
            .iter()
            .map(StoredTurnPart::to_triad_part)
            .collect();
        turns.push(ExistingTurnSnapshot {
            turn: ConversationTurn {
                id: turn_id,
                session_id: canonical_sid.clone(),
                turn_index,
                prompt: qa.p,
                title: row.try_get("title").map_err(StoreError::external)?,
                started_at: row.try_get("started_at").map_err(StoreError::external)?,
                ended_at: row.try_get("ended_at").map_err(StoreError::external)?,
                imported_at: row.try_get("imported_at").map_err(StoreError::external)?,
                model: row.try_get("model").map_err(StoreError::external)?,
                process: process_raw,
                response: qa.r,
                turn_kind: row.try_get("turn_kind").map_err(StoreError::external)?,
                agent_role: row.try_get("agent_role").map_err(StoreError::external)?,
                parent_turn_id,
                usage: usage_json.as_deref().and_then(TurnUsage::decode_json),
                prompt_kind: row.try_get("prompt_kind").map_err(StoreError::external)?,
                prompt_tag: row.try_get("prompt_tag").map_err(StoreError::external)?,
            },
            parts,
        });
    }

    Ok((existing_fp, turns))
}

pub(crate) fn preserve_qa_and_translations(
    existing_source_fp: Option<&str>,
    new_source_fp: Option<&str>,
    force_reparse: bool,
    existing_turns: &[ExistingTurnSnapshot],
    prepared: &mut Vec<PreparedTurn>,
) {
    if existing_turns.is_empty() {
        return;
    }

    let same_source_content =
        force_reparse && existing_source_fp.is_some() && existing_source_fp == new_source_fp;

    // Guardrail: re-parsing the same underlying source snapshot must never lose turns.
    if same_source_content && prepared.len() < existing_turns.len() {
        tracing::warn!(
            session_id = %existing_turns[0].turn.session_id,
            existing_turns = existing_turns.len(),
            reparsed_turns = prepared.len(),
            "force_reparse yielded fewer turns for identical source_fingerprint; preserving tail turns"
        );
        for existing in &existing_turns[prepared.len()..] {
            prepared.push(PreparedTurn {
                turn: existing.turn.clone(),
                parts: existing.parts.clone(),
                skill_mentions: Vec::new(),
            });
        }
    }

    for (idx, entry) in prepared.iter_mut().enumerate() {
        let Some(existing) = existing_turns.get(idx) else {
            continue;
        };
        if entry.turn.prompt.trim().is_empty() && !existing.turn.prompt.trim().is_empty() {
            entry.turn.prompt = existing.turn.prompt.clone();
        }
        let new_resp_empty = entry
            .turn
            .response
            .as_deref()
            .map(str::trim)
            .unwrap_or("")
            .is_empty();
        let old_resp_nonempty = existing
            .turn
            .response
            .as_deref()
            .map(str::trim)
            .is_some_and(|s| !s.is_empty());
        if new_resp_empty && old_resp_nonempty && entry.turn.prompt == existing.turn.prompt {
            entry.turn.response = existing.turn.response.clone();
        }

        // 旧适配器（或第三方适配器）重同步时不输出 usage：prompt 未变就没理由清零
        // 已入库的权威用量，否则每次同步都会静默抹掉历史计费事实。
        if entry.turn.usage.is_none()
            && existing.turn.usage.is_some()
            && entry.turn.prompt == existing.turn.prompt
        {
            entry.turn.usage = existing.turn.usage.clone();
        }

        // Migrate TurnProcess? No — #492 stores translations in the content-addressed
        // `(session_id, content_hash)` sidecar table, so positional translation copying
        // in `preserve_qa_and_translations` is permanently retired.
        let _ = idx;
    }
}

/// 在单事务内完成一个会话的整包替换。
///
/// 顺序固定为：清内容事实 → 清交互轮次 → 批量写新快照。派生索引与子会话清理不在此边界内：
/// 前者由事实提交后的消费者异步推进，后者属于冷路径的显式对账。
/// 调用方负责先 `UPSERT` 会话主表行与成功版本凭据。
pub(crate) async fn replace_session_snapshot_sqlx_tx(
    conn: &mut sqlx::SqliteConnection,
    kind: ConversationRecordKind,
    session: &ConversationSession,
    prepared: &[PreparedTurn],
) -> StoreResult<()> {
    use super::three_tier::{
        insert_three_tier_turn_tx, prepare_three_tier_turn, refresh_session_hot_stats_tx,
        ThreeTierTables,
    };
    use crate::model::id::split_session_id_for_storage;

    let tables = ThreeTierTables::for_kind(kind);
    let (session_id, _) =
        split_session_id_for_storage(&session.id, &session.source_id, &session.external_id);

    // `ON DELETE CASCADE` clears `*_turn_qa`, `*_turn_docs`, and `*_part_index`,
    // while preserving `*_translations` keyed only by `(session_id, content_hash)`.
    let delete_turns = format!("DELETE FROM {} WHERE session_id = ?1", tables.turns);
    sqlx::query(sqlx::AssertSqlSafe(delete_turns))
        .bind(session_id.as_slice())
        .execute(&mut *conn)
        .await
        .map_err(StoreError::external)?;

    let sibling_count = prepared.len() as i64;
    for entry in prepared {
        let three_tier =
            prepare_three_tier_turn(kind, session_id, &session.id, entry, sibling_count)?;
        insert_three_tier_turn_tx(conn, kind, &three_tier).await?;
    }
    refresh_session_hot_stats_tx(conn, kind, &session_id).await?;
    Ok(())
}

/// 把某一轮次当前的提交事实还原成完整 Part 序列（供检索语料抽取使用）。
///
/// 事实表只存三段式与中间零件，命令语义标签与文件路径散落在 `process` / `attrs_json` 里，
/// 因此语料抽取必须复用这套还原逻辑，而不是另写一份读法。
#[allow(clippy::too_many_arguments)]
pub(crate) fn restore_turn_parts(
    adapter_id: &str,
    part_id_prefix: &str,
    turn_id: &str,
    prompt: &str,
    process_json: Option<&str>,
    response: Option<&str>,
    parts: &[TriadPart],
) -> Vec<ConversationPart> {
    let process: Option<TurnProcess> =
        process_json.and_then(|json| serde_json::from_str(json).ok());
    merge_turn_triad(
        adapter_id,
        part_id_prefix,
        turn_id,
        prompt,
        process.as_ref(),
        response,
        parts,
    )
}

/// 把 `TurnProcess` 及其 `items` 上的 `cwd` 折叠为便携锚点。
///
/// 契约见 ADR-0020。`process` 是 `conversation_turns` / `web_record_turns` 里唯一
/// 承载结构化路径的 JSON 列，折叠只在写库前这一步发生，读取侧按原样投影给前端，
/// 由展示层还原 `~`。命令输出（`items[].content`）里的路径属于记录原貌，不在此处理。
pub(crate) fn fold_turn_process_paths(process: &mut TurnProcess) {
    process.cwd = fold_cwd(process.cwd.as_deref());
    for item in &mut process.items {
        item.cwd = fold_cwd(item.cwd.as_deref());
    }
}

fn fold_cwd(raw: Option<&str>) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(
        asset_core::db::path_codec::normalize_path_for_storage(trimmed)
            .unwrap_or_else(|_| trimmed.to_string()),
    )
}

/// 把中间零件属性里的 `file_path` 折叠为便携锚点。
///
/// `attrs_json` 由 adapter 原样透传，其中 `file_path` 表示工具调用涉及的文件。
/// 前端只用它做展示与复制、不做文件 I/O，因此存储侧折叠即可，无需读取侧展开。
pub(crate) fn fold_part_attrs_paths(parts: Vec<TriadPart>) -> Vec<TriadPart> {
    parts
        .into_iter()
        .map(|mut part| {
            part.attrs_json = fold_part_attrs(part.attrs_json);
            part
        })
        .collect()
}

fn fold_part_attrs(raw: Option<String>) -> Option<String> {
    let source = raw?;
    // 快速短路：只有带 `file_path` 的零件才需要解析。不能按 `/Users/` 之类的主机前缀判断，
    // 否则 Linux 的 `/home/...` 会被漏掉。
    if !source.contains("\"file_path\"") {
        return Some(source);
    }
    let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&source) else {
        return Some(source);
    };
    let Some(map) = value.as_object_mut() else {
        return Some(source);
    };
    let Some(path) = map
        .get("file_path")
        .and_then(|value| value.as_str())
        .map(str::to_string)
    else {
        return Some(source);
    };
    let folded = asset_core::db::path_codec::normalize_path_for_storage(&path)
        .unwrap_or_else(|_| path.clone());
    if folded == path {
        return Some(source);
    }
    map.insert("file_path".to_string(), serde_json::Value::String(folded));
    Some(serde_json::to_string(&value).unwrap_or(source))
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
