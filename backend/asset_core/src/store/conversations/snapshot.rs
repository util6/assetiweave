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

use sqlx::{Sqlite, Transaction};

use crate::backend::domain::conversations::resolve_turn_started_at;
use crate::backend::domain::conversations::triad::{
    merge_turn_triad, split_normalized_turn, TriadPart, TurnProcess,
};
use crate::backend::domain::{
    derive_part_id, derive_part_id_key, derive_turn_id, ConversationPart, ConversationRecordKind,
    ConversationSession, ConversationTurn, NormalizedConversationTurn, TurnUsage,
};
use crate::backend::store::{StoreError, StoreResult};

use super::subagent::{annotate_subagent_anchors, SUBAGENT_EXECUTION_ORIGIN};

/// 两族记录在物理表名、零件列结构与主键前缀上的唯一映射。
///
/// 快照写入与启动期修复钩子共用同一份定义，避免两处各写一遍再慢慢漂移。
#[derive(Debug, Clone, Copy)]
pub(crate) struct RecordTables {
    pub(crate) turns: &'static str,
    pub(crate) parts: &'static str,
    pub(crate) parts_have_attrs: bool,
    /// 网页记录没有 Token 语义，`web_record_turns` 不带 `usage_json` 列。
    pub(crate) has_usage: bool,
    pub(crate) turn_id_prefix: &'static str,
    pub(crate) part_id_prefix: &'static str,
}

impl ConversationRecordKind {
    pub(crate) fn record_tables(self) -> RecordTables {
        match self {
            ConversationRecordKind::Session => RecordTables {
                turns: "conversation_turns",
                parts: "conversation_parts",
                parts_have_attrs: true,
                has_usage: true,
                turn_id_prefix: "conversation-turn",
                part_id_prefix: "conversation-part",
            },
            ConversationRecordKind::Web => RecordTables {
                turns: "web_record_turns",
                parts: "web_record_parts",
                parts_have_attrs: false,
                has_usage: false,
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
    tx: &mut Transaction<'_, Sqlite>,
    kind: ConversationRecordKind,
    session_id: &str,
) -> StoreResult<(Option<String>, Vec<ExistingTurnSnapshot>)> {
    load_existing_session_snapshot_with_conn(tx, kind, session_id).await
}

pub(crate) async fn load_existing_session_snapshot_with_conn(
    conn: &mut sqlx::SqliteConnection,
    kind: ConversationRecordKind,
    session_id: &str,
) -> StoreResult<(Option<String>, Vec<ExistingTurnSnapshot>)> {
    use sqlx::Row;

    let tables = kind.record_tables();
    let existing_fp = if matches!(kind, ConversationRecordKind::Session) {
        sqlx::query_scalar::<_, Option<String>>(
            "SELECT source_fingerprint FROM conversation_sessions WHERE id = ?1",
        )
        .bind(session_id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(StoreError::external)?
        .flatten()
    } else {
        None
    };

    let usage_column = if tables.has_usage {
        "usage_json"
    } else {
        "NULL AS usage_json"
    };
    let turn_sql = format!(
        "SELECT id, session_id, turn_index, prompt, process, response, \
                started_at, ended_at, model, imported_at, {usage_column} \
         FROM {turns} WHERE session_id = ?1 ORDER BY turn_index ASC",
        turns = tables.turns,
    );
    let turn_rows = sqlx::query(sqlx::AssertSqlSafe(turn_sql))
        .bind(session_id)
        .fetch_all(&mut *conn)
        .await
        .map_err(StoreError::external)?;

    let mut turns = Vec::with_capacity(turn_rows.len());
    for row in turn_rows {
        let turn_id: String = row.try_get("id").map_err(StoreError::external)?;
        let part_sql = if tables.parts_have_attrs {
            format!(
                "SELECT part_index, kind, content, attrs_json, translated_text \
                 FROM {parts} WHERE turn_id = ?1 ORDER BY part_index ASC",
                parts = tables.parts,
            )
        } else {
            format!(
                "SELECT part_index, kind, content, NULL AS attrs_json, translated_text \
                 FROM {parts} WHERE turn_id = ?1 ORDER BY part_index ASC",
                parts = tables.parts,
            )
        };
        let part_rows = sqlx::query(sqlx::AssertSqlSafe(part_sql))
            .bind(&turn_id)
            .fetch_all(&mut *conn)
            .await
            .map_err(StoreError::external)?;

        let mut parts = Vec::with_capacity(part_rows.len());
        for prow in part_rows {
            parts.push(TriadPart {
                part_index: prow.try_get("part_index").map_err(StoreError::external)?,
                kind: prow.try_get("kind").map_err(StoreError::external)?,
                content: prow.try_get("content").map_err(StoreError::external)?,
                attrs_json: prow.try_get("attrs_json").map_err(StoreError::external)?,
                translated_text: prow
                    .try_get("translated_text")
                    .map_err(StoreError::external)?,
            });
        }

        let process_raw: Option<String> = row.try_get("process").map_err(StoreError::external)?;
        let parsed_process = process_raw
            .as_deref()
            .and_then(|json| serde_json::from_str::<TurnProcess>(json).ok());
        let usage_json: Option<String> = row.try_get("usage_json").map_err(StoreError::external)?;
        turns.push(ExistingTurnSnapshot {
            turn: ConversationTurn {
                id: turn_id,
                session_id: row.try_get("session_id").map_err(StoreError::external)?,
                turn_index: row.try_get("turn_index").map_err(StoreError::external)?,
                prompt: row.try_get("prompt").map_err(StoreError::external)?,
                title: parsed_process.as_ref().and_then(|p| p.title.clone()),
                started_at: row.try_get("started_at").map_err(StoreError::external)?,
                ended_at: row.try_get("ended_at").map_err(StoreError::external)?,
                imported_at: row.try_get("imported_at").map_err(StoreError::external)?,
                model: row.try_get("model").map_err(StoreError::external)?,
                process: process_raw,
                response: row.try_get("response").map_err(StoreError::external)?,
                turn_kind: parsed_process.as_ref().and_then(|p| p.turn_kind.clone()),
                agent_role: parsed_process.as_ref().and_then(|p| p.agent_role.clone()),
                parent_turn_id: parsed_process
                    .as_ref()
                    .and_then(|p| p.parent_turn_id.clone()),
                usage: usage_json.as_deref().and_then(TurnUsage::decode_json),
                prompt_kind: parsed_process.as_ref().and_then(|p| p.prompt_kind.clone()),
                prompt_tag: parsed_process.as_ref().and_then(|p| p.prompt_tag.clone()),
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

        // Migrate TurnProcess response translation & command item translations when content matches.
        if let Some(old_proc) = existing
            .turn
            .process
            .as_deref()
            .and_then(|json| serde_json::from_str::<TurnProcess>(json).ok())
        {
            let mut new_proc = entry
                .turn
                .process
                .as_deref()
                .and_then(|json| serde_json::from_str::<TurnProcess>(json).ok())
                .unwrap_or_default();
            let mut proc_dirty = false;

            if new_proc.response_translated_text.is_none()
                && old_proc.response_translated_text.is_some()
                && entry.turn.response == existing.turn.response
            {
                new_proc.response_translated_text = old_proc.response_translated_text.clone();
                proc_dirty = true;
            }
            for item in &mut new_proc.items {
                if item.translated_text.is_some() {
                    continue;
                }
                if let Some(old_item) = old_proc
                    .items
                    .iter()
                    .find(|oi| oi.translated_text.is_some() && oi.content == item.content)
                {
                    item.translated_text = old_item.translated_text.clone();
                    proc_dirty = true;
                }
            }
            if proc_dirty && !new_proc.is_empty() {
                entry.turn.process = serde_json::to_string(&new_proc).ok();
            }
        }

        // Migrate intermediate part translations by (kind, content), fallback by non-empty content.
        for part in &mut entry.parts {
            if part.translated_text.is_some() {
                continue;
            }
            if let Some(matched) = existing.parts.iter().find(|op| {
                op.translated_text.is_some() && op.kind == part.kind && op.content == part.content
            }) {
                part.translated_text = matched.translated_text.clone();
            } else if part
                .content
                .as_deref()
                .is_some_and(|c| !c.trim().is_empty())
            {
                if let Some(matched) = existing
                    .parts
                    .iter()
                    .find(|op| op.translated_text.is_some() && op.content == part.content)
                {
                    part.translated_text = matched.translated_text.clone();
                }
            }
        }
    }
}

/// 在单事务内完成一个会话的整包替换。
///
/// 顺序固定为：清内容事实 → 清交互轮次 → 批量写新快照。派生索引与子会话清理不在此边界内：
/// 前者由事实提交后的消费者异步推进，后者属于冷路径的显式对账。
/// 调用方负责先 `UPSERT` 会话主表行与成功版本凭据。
pub(crate) async fn replace_session_snapshot_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    kind: ConversationRecordKind,
    session: &ConversationSession,
    prepared: &[PreparedTurn],
) -> StoreResult<()> {
    let tables = kind.record_tables();

    super::conversation_repo::triad_keys::delete_triad_part_keys_for_session_tx(
        tx,
        kind,
        &session.id,
    )
    .await?;

    let delete_parts = format!(
        "DELETE FROM {parts} WHERE turn_id IN \
         (SELECT id FROM {turns} WHERE session_id = ?1)",
        parts = tables.parts,
        turns = tables.turns,
    );
    sqlx::query(sqlx::AssertSqlSafe(delete_parts))
        .bind(&session.id)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;

    let delete_turns = format!(
        "DELETE FROM {turns} WHERE session_id = ?1",
        turns = tables.turns,
    );
    sqlx::query(sqlx::AssertSqlSafe(delete_turns))
        .bind(&session.id)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;

    let mut triad_keys = Vec::new();
    for entry in prepared {
        insert_turn_sqlx_tx(tx, tables, &entry.turn).await?;
        insert_parts_sqlx_tx(tx, tables, &entry.turn.id, &entry.parts).await?;
        triad_keys.extend(
            super::conversation_repo::triad_keys::extract_triad_part_key_rows(
                kind,
                &entry.turn.session_id,
                &entry.turn.id,
                entry.turn.process.as_deref(),
                entry.turn.response.as_deref(),
            ),
        );
    }
    super::conversation_repo::triad_keys::insert_triad_part_keys_tx(tx, &triad_keys).await?;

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

pub(super) async fn insert_turn_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tables: RecordTables,
    turn: &ConversationTurn,
) -> StoreResult<()> {
    // 两族表的列清单已不再同构：`conversation_turns` 多一列 `usage_json`，
    // 网页记录没有 Token 语义，不能也不该写一个永远为 NULL 的列。
    if tables.has_usage {
        let insert = format!(
            "INSERT INTO {turns} (\
                id, session_id, turn_index, prompt, process, response, \
                started_at, ended_at, model, imported_at, usage_json\
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            turns = tables.turns,
        );
        sqlx::query(sqlx::AssertSqlSafe(insert))
            .bind(&turn.id)
            .bind(&turn.session_id)
            .bind(turn.turn_index)
            .bind(&turn.prompt)
            .bind(&turn.process)
            .bind(&turn.response)
            .bind(&turn.started_at)
            .bind(&turn.ended_at)
            .bind(&turn.model)
            .bind(&turn.imported_at)
            .bind(turn.usage.as_ref().and_then(TurnUsage::encode_json))
            .execute(&mut **tx)
            .await
            .map_err(StoreError::external)?;
        return Ok(());
    }

    let insert = format!(
        "INSERT INTO {turns} (\
            id, session_id, turn_index, prompt, process, response, \
            started_at, ended_at, model, imported_at\
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        turns = tables.turns,
    );
    sqlx::query(sqlx::AssertSqlSafe(insert))
        .bind(&turn.id)
        .bind(&turn.session_id)
        .bind(turn.turn_index)
        .bind(&turn.prompt)
        .bind(&turn.process)
        .bind(&turn.response)
        .bind(&turn.started_at)
        .bind(&turn.ended_at)
        .bind(&turn.model)
        .bind(&turn.imported_at)
        .execute(&mut **tx)
        .await
        .map_err(StoreError::external)?;
    Ok(())
}

pub(super) async fn insert_parts_sqlx_tx(
    tx: &mut Transaction<'_, Sqlite>,
    tables: RecordTables,
    turn_id: &str,
    parts: &[TriadPart],
) -> StoreResult<()> {
    for part in parts {
        let part_id = derive_part_id(tables.part_id_prefix, turn_id, part.part_index);
        let id_key = derive_part_id_key(&part_id).unwrap_or([0u8; 8]);
        if tables.parts_have_attrs {
            let insert = format!(
                "INSERT INTO {parts} (\
                    turn_id, part_index, id_key, kind, content, attrs_json, translated_text\
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                parts = tables.parts,
            );
            sqlx::query(sqlx::AssertSqlSafe(insert))
                .bind(turn_id)
                .bind(part.part_index)
                .bind(id_key.as_slice())
                .bind(&part.kind)
                .bind(&part.content)
                .bind(&part.attrs_json)
                .bind(&part.translated_text)
                .execute(&mut **tx)
                .await
                .map_err(StoreError::external)?;
        } else {
            let insert = format!(
                "INSERT INTO {parts} (\
                    turn_id, part_index, id_key, kind, content, translated_text\
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                parts = tables.parts,
            );
            sqlx::query(sqlx::AssertSqlSafe(insert))
                .bind(turn_id)
                .bind(part.part_index)
                .bind(id_key.as_slice())
                .bind(&part.kind)
                .bind(&part.content)
                .bind(part.translated_text.clone())
                .execute(&mut **tx)
                .await
                .map_err(StoreError::external)?;
        }
    }
    Ok(())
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
        crate::backend::store::path_codec::normalize_path_for_storage(trimmed)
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
    let folded = crate::backend::store::path_codec::normalize_path_for_storage(&path)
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
