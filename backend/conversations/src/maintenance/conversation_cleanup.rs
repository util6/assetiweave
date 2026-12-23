//! 对话历史受控级联清理（#307）。
//!
//! 把只读盘点（[`super::conversation_cleanup_candidates`]）变成「可执行、可回退、
//! 可审计」的删除，但默认仍然**什么都不删**：
//!
//! - 目标二选一：显式会话标识（完整或短 ID），或复用候选分类判定；
//! - 写入条件严格是 `confirm && !dry_run`，其余情况零写入（不删行、不写墓碑、不
//!   bump 检索修订号）；
//! - 被项目记忆主题树锚点引用的会话默认跳过并列入 `skipped_protected`，只有
//!   `force_referenced` 才允许删除；
//! - 真正的删除复用存储层单事务级联原语
//!   [`delete_conversation_sessions_cascade_sqlx`]（parts → turns → 递归子代理 →
//!   sessions），提交后交给既有索引收敛入口，并跑一次孤儿自检。
//!
//! 本模块不碰文件系统、不写索引：记忆引用与索引收敛都通过既有 `AppService`
//! 公开能力完成。

use crate::params::{ConversationCleanupCandidateParams, ConversationCleanupParams};
use asset_core::contracts::{AppError, AppResult};
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::{HashMap, HashSet};

use crate::maintenance::cleanup_repo::delete_conversation_sessions_cascade_sqlx;
use crate::model::conversation_id_fragment;
use crate::service::ConversationsService;
use sqlx::SqlitePool;

use super::conversation_cleanup_candidates::{
    resolve_categories, ConversationCleanupCandidateCategory,
};

/// 清理报告的 schema 版本。
pub const CONVERSATION_CLEANUP_SCHEMA_VERSION: u32 = 1;

/// 清理目标的来源模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationCleanupMode {
    /// 显式点名会话（完整或短 ID）。
    Sessions,
    /// 按候选分类过滤。
    Categories,
}

/// 请求回显：让调用方与审计日志能确认到底选了什么。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ConversationCleanupRequest {
    pub mode: ConversationCleanupMode,
    pub session_ids: Vec<String>,
    pub categories: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    pub force_referenced: bool,
}

/// 一条将被清理 / 已清理的目标会话。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ConversationCleanupTarget {
    pub session_id: String,
    pub short_id: String,
    pub external_id: String,
    pub source_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub memory_referenced: bool,
}

/// 被记忆锚点保护而跳过的候选。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ConversationCleanupSkipped {
    pub session_id: String,
    pub short_id: String,
    pub external_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub reason: String,
    pub anchor_hint: String,
}

/// 级联删除计数。dry-run 下恒为零（什么都没删）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ConversationCleanupDeleted {
    pub sessions: usize,
    pub subagent_sessions: usize,
    pub turns: usize,
    pub parts: usize,
}

/// 清理事务提交后的轻量孤儿自检（复用 data audit 的孤儿检查口径）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ConversationCleanupPostCheck {
    pub orphan_turns: i64,
    pub orphan_parts: i64,
}

/// 受控清理报告。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ConversationCleanupReport {
    pub schema_version: u32,
    /// 是否实际处于干跑（未写入）。
    pub dry_run: bool,
    /// 调用方是否携带了 `--yes` 语义。
    pub confirm: bool,
    pub requested: ConversationCleanupRequest,
    /// 通过保护过滤后、真正进入删除的目标数。
    pub resolved_count: usize,
    pub deleted: ConversationCleanupDeleted,
    pub targets: Vec<ConversationCleanupTarget>,
    pub skipped_protected: Vec<ConversationCleanupSkipped>,
    pub not_found: Vec<String>,
    /// 实际写入的墓碑数（只覆盖显式点名的根会话）。
    pub tombstoned_count: usize,
    /// 清理后的检索源修订号；dry-run 下为当前值（可能为 `null`）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search_revision: Option<i64>,
    /// 索引状态：`ready` / `stale_scheduled` / `dry_run` / `noop` / 原始健康度。
    pub index_status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_check: Option<ConversationCleanupPostCheck>,
}

/// 解析后的待删除会话（内部用）。
struct ResolvedSession {
    session_id: String,
    short_id: String,
    external_id: String,
    source_id: String,
    category: Option<String>,
    memory_referenced: bool,
}

impl ConversationsService {
    /// 受控清理对话会话。
    ///
    /// 写入只发生在 `confirm && !dry_run` 的情况下；其它情况一律只读干跑。
    pub async fn cleanup_conversations(
        &self,
        params: ConversationCleanupParams,
    ) -> AppResult<ConversationCleanupReport> {
        let session_ids: Vec<String> = params
            .session_ids
            .iter()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .collect();
        let category_inputs = params
            .categories
            .iter()
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>();

        if session_ids.is_empty() && category_inputs.is_empty() {
            return Err(AppError::Validation(
                "conversation cleanup requires either --session or --category; refusing to \
                 silently select everything"
                    .to_string(),
            ));
        }
        if !session_ids.is_empty() && !category_inputs.is_empty() {
            return Err(AppError::Validation(
                "--session and --category are mutually exclusive; pass exactly one of them"
                    .to_string(),
            ));
        }

        let effective_dry_run = params.dry_run || !params.confirm;
        let memory_references = self
            .memory_references
            .referenced_session_ids()
            .await
            .map_err(AppError::from)?;

        let (mut resolved, mut not_found, mode, requested_categories) = if !session_ids.is_empty() {
            let (resolved, not_found) = self
                .resolve_sessions_by_identifier(&session_ids, &memory_references)
                .await?;
            (
                resolved,
                not_found,
                ConversationCleanupMode::Sessions,
                Vec::new(),
            )
        } else {
            let categories = resolve_categories(&category_inputs)?;
            let report = self
                .list_conversation_cleanup_candidates(ConversationCleanupCandidateParams {
                    source_id: params.source_id.clone(),
                    categories: category_inputs.clone(),
                    // 与 `data candidates` 完全一致的噪声 / 宽限期参数（含字节护栏）。
                    noise: params.noise,
                    limit: None,
                    offset: Some(0),
                })
                .await?;
            if report.items.is_empty() {
                return Err(AppError::Validation(format!(
                    "no conversations matched the cleanup category filter [{}]; refusing to \
                     succeed on an empty selection",
                    requested_category_names(&categories).join(", ")
                )));
            }
            let resolved = report
                .items
                .iter()
                .map(|item| ResolvedSession {
                    session_id: item.session_id.clone(),
                    short_id: item.short_id.clone(),
                    external_id: item.external_id.clone(),
                    source_id: item.source_id.clone(),
                    category: Some(item.category.as_str().to_string()),
                    memory_referenced: item.memory_referenced,
                })
                .collect::<Vec<_>>();
            (
                resolved,
                Vec::new(),
                ConversationCleanupMode::Categories,
                requested_category_names(&categories),
            )
        };

        // 记忆保护过滤：默认跳过被引用会话，只有 force_referenced 才放行。
        let mut skipped_protected = Vec::new();
        if !params.force_referenced {
            let mut kept = Vec::with_capacity(resolved.len());
            for session in resolved.drain(..) {
                if session.memory_referenced {
                    skipped_protected.push(ConversationCleanupSkipped {
                        session_id: session.session_id.clone(),
                        short_id: session.short_id.clone(),
                        external_id: session.external_id.clone(),
                        category: session.category.clone(),
                        reason: "referenced by a project memory topic-tree anchor".to_string(),
                        anchor_hint: format!(
                            "run `aiwc memory project state` and look for node source_session_id = {} (short {}); use --force-referenced only if the anchor can be discarded",
                            session.session_id, session.short_id
                        ),
                    });
                } else {
                    kept.push(session);
                }
            }
            resolved = kept;
        }

        // 去重并固定顺序，避免重复 --session 造成重复计数。
        resolved.sort_by(|left, right| left.session_id.cmp(&right.session_id));
        resolved.dedup_by(|left, right| left.session_id == right.session_id);

        let targets: Vec<ConversationCleanupTarget> = resolved
            .iter()
            .map(|session| ConversationCleanupTarget {
                session_id: session.session_id.clone(),
                short_id: session.short_id.clone(),
                external_id: session.external_id.clone(),
                source_id: session.source_id.clone(),
                category: session.category.clone(),
                memory_referenced: session.memory_referenced,
            })
            .collect();
        let requested = ConversationCleanupRequest {
            mode,
            session_ids: session_ids.clone(),
            categories: requested_categories,
            source_id: params.source_id.clone(),
            force_referenced: params.force_referenced,
        };

        // 只读分支（无事可做 / 干跑）都需要当前检索修订号，统一在分支前读一次。
        let current_search_revision = read_search_revision(self.kernel.pool()).await?;

        if resolved.is_empty() {
            // 没有可删目标：not_found / 全部受保护都不算失败，但索引无需收敛。
            return Ok(ConversationCleanupReport {
                schema_version: CONVERSATION_CLEANUP_SCHEMA_VERSION,
                dry_run: effective_dry_run,
                confirm: params.confirm,
                requested,
                resolved_count: 0,
                deleted: ConversationCleanupDeleted::default(),
                targets,
                skipped_protected,
                not_found,
                tombstoned_count: 0,
                search_revision: current_search_revision,
                index_status: if effective_dry_run {
                    "dry_run".to_string()
                } else {
                    "noop".to_string()
                },
                post_check: None,
            });
        }

        if effective_dry_run {
            return Ok(ConversationCleanupReport {
                schema_version: CONVERSATION_CLEANUP_SCHEMA_VERSION,
                dry_run: true,
                confirm: params.confirm,
                requested,
                resolved_count: targets.len(),
                deleted: ConversationCleanupDeleted::default(),
                targets,
                skipped_protected,
                not_found,
                tombstoned_count: 0,
                search_revision: current_search_revision,
                index_status: "dry_run".to_string(),
                post_check: None,
            });
        }

        let target_ids: Vec<String> = resolved
            .iter()
            .map(|session| session.session_id.clone())
            .collect();
        let batch_category = priority_category(&resolved);
        let delete_result = delete_conversation_sessions_cascade_sqlx(
            self.kernel.pool(),
            &target_ids,
            batch_category.as_deref(),
            Some("manual conversation data cleanup"),
        )
        .await?;

        for missing in &delete_result.not_found_session_ids {
            if !not_found.contains(missing) {
                not_found.push(missing.clone());
            }
        }

        // 索引收敛走既有入口：不在此处自造索引逻辑，只在删除使索引失效时调度既有重建。
        let scheduled = self.ensure_conversation_search_index_current().await?;
        let status = self.get_conversation_search_index_status().await?;
        let index_status = if status.health == "ready"
            && status.indexed_revision == Some(status.source_revision)
        {
            "ready".to_string()
        } else if scheduled {
            "stale_scheduled".to_string()
        } else {
            status.health.clone()
        };

        let post_check = orphan_counts(self.kernel.pool()).await?;

        Ok(ConversationCleanupReport {
            schema_version: CONVERSATION_CLEANUP_SCHEMA_VERSION,
            dry_run: false,
            confirm: true,
            requested,
            resolved_count: target_ids.len(),
            deleted: ConversationCleanupDeleted {
                sessions: delete_result.deleted.sessions,
                subagent_sessions: delete_result.deleted.subagent_sessions,
                turns: delete_result.deleted.turns,
                parts: delete_result.deleted.parts,
            },
            targets,
            skipped_protected,
            not_found,
            tombstoned_count: delete_result.tombstoned.len(),
            search_revision: Some(delete_result.search_source_revision),
            index_status,
            post_check: Some(post_check),
        })
    }

    /// 把完整或短会话 ID 解析成真实会话行；无法解析的收集进 `not_found`。
    async fn resolve_sessions_by_identifier(
        &self,
        inputs: &[String],
        memory_references: &HashSet<String>,
    ) -> AppResult<(Vec<ResolvedSession>, Vec<String>)> {
        use crate::model::id::{format_canonical_session_id, SessionIdBytes, SessionIdTail};
        use crate::model::ConversationRecordKind;

        let raw_rows: Vec<(Vec<u8>, Vec<u8>, String, String)> = sqlx::query_as(
            r#"
            SELECT session_id, id_hash_tail, source_id, external_id
            FROM conversation_sessions
            ORDER BY session_id ASC
            "#,
        )
        .fetch_all(self.kernel.pool())
        .await
        .map_err(AppError::external)?;
        let rows: Vec<(String, String, String)> = raw_rows
            .into_iter()
            .filter_map(|(sid, tail, source_id, external_id)| {
                let head = SessionIdBytes::try_from(sid.as_slice()).ok()?;
                let tail = SessionIdTail::try_from(tail.as_slice()).ok()?;
                Some((
                    format_canonical_session_id(ConversationRecordKind::Session, &head, &tail),
                    source_id,
                    external_id,
                ))
            })
            .collect();

        let mut by_full: HashMap<String, usize> = HashMap::new();
        let mut by_short: HashMap<String, Vec<usize>> = HashMap::new();
        for (index, (id, _, _)) in rows.iter().enumerate() {
            by_full.insert(id.clone(), index);
            by_short
                .entry(conversation_id_fragment(id))
                .or_default()
                .push(index);
        }

        let mut resolved = Vec::new();
        let mut not_found = Vec::new();
        let mut seen = HashSet::new();
        for input in inputs {
            let normalized = input.trim().to_ascii_lowercase();
            if normalized.is_empty() {
                continue;
            }
            let index = if normalized.starts_with("conversation-session-") {
                by_full.get(&normalized).copied()
            } else {
                match by_short.get(&normalized) {
                    Some(matches) if matches.len() == 1 => Some(matches[0]),
                    Some(matches) if matches.len() > 1 => {
                        return Err(AppError::Validation(format!(
                            "session identifier `{input}` is ambiguous: it matches {} sessions; pass a full session id instead",
                            matches.len()
                        )));
                    }
                    _ => None,
                }
            };
            let Some(index) = index else {
                not_found.push(input.clone());
                continue;
            };
            let (session_id, source_id, external_id) = &rows[index];
            if !seen.insert(session_id.clone()) {
                continue;
            }
            let short_id = conversation_id_fragment(session_id);
            let memory_referenced =
                memory_references.contains(session_id) || memory_references.contains(&short_id);
            resolved.push(ResolvedSession {
                session_id: session_id.clone(),
                short_id,
                external_id: external_id.clone(),
                source_id: source_id.clone(),
                category: None,
                memory_referenced,
            });
        }
        Ok((resolved, not_found))
    }
}

fn requested_category_names(categories: &[ConversationCleanupCandidateCategory]) -> Vec<String> {
    categories
        .iter()
        .map(|category| category.as_str().to_string())
        .collect()
}

/// 多分类命中时取优先级 `missing_migrated > missing_stale > low_value_noise`。
fn priority_category(sessions: &[ResolvedSession]) -> Option<String> {
    sessions
        .iter()
        .filter_map(|session| session.category.as_deref())
        .filter_map(ConversationCleanupCandidateCategory::parse)
        .min_by_key(|category| category.rank())
        .map(|category| category.as_str().to_string())
}

/// 只读地取当前检索源修订号，不在干跑时创建索引状态行。
async fn read_search_revision(pool: &SqlitePool) -> AppResult<Option<i64>> {
    sqlx::query_scalar::<_, i64>(
        "SELECT source_revision FROM conversation_search_index_state WHERE id = 1",
    )
    .fetch_optional(pool)
    .await
    .map_err(AppError::external)
}

/// 复用 `data audit` 的孤儿检查口径（三层表），只统计不落审计账本 (#492)。
async fn orphan_counts(pool: &SqlitePool) -> AppResult<ConversationCleanupPostCheck> {
    let orphan_turns = sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COUNT(*)
        FROM conversation_turns t
        LEFT JOIN conversation_sessions s
          ON s.session_id = t.session_id
        WHERE s.session_id IS NULL
        "#,
    )
    .fetch_one(pool)
    .await
    .map_err(AppError::external)?;
    let orphan_qa = sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COUNT(*)
        FROM conversation_turn_qa q
        LEFT JOIN conversation_turns t
          ON t.session_id = q.session_id AND t.turn_index = q.turn_index
        WHERE t.session_id IS NULL
        "#,
    )
    .fetch_one(pool)
    .await
    .map_err(AppError::external)?;
    let orphan_docs = sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COUNT(*)
        FROM conversation_turn_docs d
        LEFT JOIN conversation_turns t
          ON t.session_id = d.session_id AND t.turn_index = d.turn_index
        WHERE t.session_id IS NULL
        "#,
    )
    .fetch_one(pool)
    .await
    .map_err(AppError::external)?;
    let orphan_part_index = sqlx::query_scalar::<_, i64>(
        r#"
        SELECT COUNT(*)
        FROM conversation_part_index pi
        LEFT JOIN conversation_turns t
          ON t.session_id = pi.session_id AND t.turn_index = pi.turn_index
        WHERE t.session_id IS NULL
        "#,
    )
    .fetch_one(pool)
    .await
    .map_err(AppError::external)?;
    Ok(ConversationCleanupPostCheck {
        orphan_turns,
        orphan_parts: orphan_qa + orphan_docs + orphan_part_index,
    })
}

#[cfg(test)]
#[path = "conversation_cleanup_tests.rs"]
mod tests;
