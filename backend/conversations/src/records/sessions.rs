use crate::model::ConversationSearchResult;

use crate::params::{
    ConversationSearchParams, ConversationSessionGetParams, ConversationSessionListParams,
    ConversationSessionOutlineParams,
};
use asset_core::contracts::{AppError, AppResult};

use super::*;
use crate::model::{ConversationOutline, ConversationRecordKind};
use crate::model::{ConversationPartKind, ConversationPartRole};
use crate::service::ConversationsService;
struct SessionListTagPlan {
    matching_raw_models: Option<Vec<String>>,
    direct_id_query: bool,
}

async fn prepare_session_list_tag_plan(
    pool: &sqlx::SqlitePool,
    model_tag_ids: Option<&[String]>,
    query: Option<&str>,
) -> AppResult<Option<SessionListTagPlan>> {
    // 标签筛选必须作用于全量分页前查询：先把标签反推成规范化原始模型集合。
    let matching_raw_models =
        crate::pricing::session_model_tags::resolve_matching_raw_models_for_tags(
            pool,
            model_tag_ids,
        )
        .await?;
    if matching_raw_models
        .as_deref()
        .is_some_and(|models| models.is_empty())
    {
        return Ok(None);
    }
    // 有标签过滤时不能走「只按短 ID 找会话」的快捷分支，否则会绕过过滤。
    let direct_id_query = matching_raw_models.is_none()
        && query.is_some_and(|value| crate::model::conversation_id_search_term(value).is_some());
    Ok(Some(SessionListTagPlan {
        matching_raw_models,
        direct_id_query,
    }))
}

impl ConversationsService {
    pub async fn list_conversation_sessions(
        &self,
        params: ConversationSessionListParams,
    ) -> AppResult<Vec<crate::model::ConversationSessionListItem>> {
        let pool = self.kernel.read_pool();
        let adapter_id = params.adapter_id;
        let source_id = params.source_id;
        let query = params.query;
        let limit = params.limit.unwrap_or(50).clamp(1, 500);
        let offset = params.offset.unwrap_or(0);
        let Some(SessionListTagPlan {
            matching_raw_models,
            direct_id_query,
        }) = prepare_session_list_tag_plan(pool, params.model_tag_ids.as_deref(), query.as_deref())
            .await?
        else {
            return Ok(Vec::new());
        };
        let skill_plan = crate::records::skill_invocations_query::prepare_session_list_skill_plan(
            pool,
            self.tracked_skills.as_ref(),
            params.skill_ids.as_deref(),
        )
        .await?;
        if skill_plan
            .as_ref()
            .is_some_and(|plan| plan.skill_slugs.is_empty() || plan.session_ids.is_empty())
        {
            return Ok(Vec::new());
        }
        let parent_session_id = match params
            .parent_session_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            Some(raw) => {
                Some(crate::storage::resolve_conversation_session_id_prefix_sqlx(pool, raw).await?)
            }
            None => None,
        };
        if direct_id_query && skill_plan.is_none() && parent_session_id.is_none() {
            let mut items = crate::storage::list_conversation_sessions_by_id_fragment_sqlx(
                pool,
                crate::model::ConversationRecordKind::Session,
                adapter_id.as_deref(),
                source_id.as_deref(),
                query.as_deref().unwrap_or_default(),
                limit,
                offset,
            )
            .await?;
            crate::pricing::session_model_tags::hydrate_session_list_model_tags(
                pool,
                ConversationRecordKind::Session,
                &mut items,
            )
            .await?;
            hydrate_session_list_short_ids(pool, ConversationRecordKind::Session, &mut items)
                .await?;
            Ok(items)
        } else {
            let (since, until) = resolve_time_window_bounds(
                params.window.as_deref(),
                params.since.as_deref(),
                params.until.as_deref(),
                params.range.as_deref(),
            )?;
            let body_match_session_ids = resolve_body_match_session_ids(
                self,
                ConversationRecordKind::Session,
                query.as_deref(),
                adapter_id.as_deref(),
                source_id.as_deref(),
                parent_session_id.is_none(),
            )
            .await?;
            let filter = crate::storage::ConversationSessionListFilter {
                adapter_id: adapter_id.as_deref(),
                source_id: source_id.as_deref(),
                query: query.as_deref(),
                project_path: params.project_path.as_deref(),
                since: since.as_deref(),
                until: until.as_deref(),
                parent_session_id: parent_session_id.as_deref(),
                body_match_session_ids: body_match_session_ids.as_deref(),
                matching_raw_models_norm: matching_raw_models.as_deref(),
                skill_slugs: skill_plan.as_ref().map(|p| p.skill_slugs.as_slice()),
                skill_match_session_ids: skill_plan.as_ref().map(|p| p.session_ids.as_slice()),
                limit,
                offset,
                order_asc: params.order_asc,
            };
            let mut items =
                crate::storage::list_conversation_sessions_filtered_sqlx(pool, filter).await?;
            crate::pricing::session_model_tags::hydrate_session_list_model_tags(
                pool,
                ConversationRecordKind::Session,
                &mut items,
            )
            .await?;
            hydrate_session_list_short_ids(pool, ConversationRecordKind::Session, &mut items)
                .await?;
            Ok(items)
        }
    }

    pub async fn get_conversation_session(
        &self,
        params: ConversationSessionGetParams,
    ) -> AppResult<crate::model::ConversationSessionDetail> {
        let pool = self.kernel.read_pool();
        let session_id =
            crate::storage::resolve_conversation_session_id_prefix_sqlx(pool, &params.session_id)
                .await?;
        let mut detail = crate::storage::load_conversation_session_detail_sqlx(pool, &session_id)
            .await
            .map_err(AppError::external)?;

        let mut keep_prompts = true;
        if let Some(raw_roles) = params.roles {
            let role_set: std::collections::HashSet<String> = raw_roles
                .into_iter()
                .flat_map(|r| {
                    r.split(',')
                        .map(|s| s.trim().to_lowercase())
                        .collect::<Vec<_>>()
                })
                .filter(|s| !s.is_empty())
                .collect();

            if !role_set.is_empty() {
                keep_prompts = role_set.contains("prompt")
                    || role_set.contains("question")
                    || role_set.contains("user");
                for turn_detail in &mut detail.turns {
                    if !keep_prompts {
                        turn_detail.turn.prompt.clear();
                    }

                    turn_detail.projected_content_nodes.retain(|node| {
                        let kind = node.node_type.to_lowercase();
                        let semantic = node
                            .semantic_role
                            .as_deref()
                            .map(|s| s.to_lowercase())
                            .unwrap_or_default();

                        role_set.contains(&kind)
                            || (!semantic.is_empty() && role_set.contains(&semantic))
                            || (kind == "text" && role_set.contains("answer"))
                    });

                    turn_detail.parts.retain(|part| {
                        let kind = part.kind.as_str().to_lowercase();
                        let role = format!("{:?}", part.role).to_lowercase();

                        role_set.contains(&kind)
                            || role_set.contains(&role)
                            || (part.role == ConversationPartRole::Assistant
                                && part.kind == ConversationPartKind::Text
                                && role_set.contains("answer"))
                            || (part.role == ConversationPartRole::User
                                && role_set.contains("user"))
                    });
                }
            }
        }

        crate::pricing::session_model_tags::hydrate_session_detail_model_tags(pool, &mut detail)
            .await?;
        if keep_prompts {
            crate::records::skill_mentions::hydrate_session_detail_skill_mentions(
                pool,
                self.tracked_skills.as_ref(),
                &mut detail,
            )
            .await?;
        }
        hydrate_session_detail_short_id(pool, ConversationRecordKind::Session, &mut detail).await?;
        Ok(detail)
    }

    pub async fn get_conversation_session_outline(
        &self,
        params: ConversationSessionOutlineParams,
    ) -> AppResult<ConversationOutline> {
        self.get_conversation_outline(crate::params::ConversationOutlineParams {
            id: params.id,
            detail_level: params.detail_level,
            layer: None,
        })
        .await
    }

    pub async fn list_web_record_sessions(
        &self,
        params: ConversationSessionListParams,
    ) -> AppResult<Vec<crate::model::ConversationSessionListItem>> {
        let pool = self.kernel.read_pool();
        let adapter_id = params.adapter_id;
        let source_id = params.source_id;
        let query = params.query;
        let limit = params.limit.unwrap_or(50).clamp(1, 500);
        let offset = params.offset.unwrap_or(0);
        let Some(SessionListTagPlan {
            matching_raw_models,
            direct_id_query,
        }) = prepare_session_list_tag_plan(pool, params.model_tag_ids.as_deref(), query.as_deref())
            .await?
        else {
            return Ok(Vec::new());
        };
        if direct_id_query {
            let mut items = crate::storage::list_conversation_sessions_by_id_fragment_sqlx(
                pool,
                crate::model::ConversationRecordKind::Web,
                adapter_id.as_deref(),
                source_id.as_deref(),
                query.as_deref().unwrap_or_default(),
                limit,
                offset,
            )
            .await?;
            crate::pricing::session_model_tags::hydrate_session_list_model_tags(
                pool,
                ConversationRecordKind::Web,
                &mut items,
            )
            .await?;
            hydrate_session_list_short_ids(pool, ConversationRecordKind::Web, &mut items).await?;
            Ok(items)
        } else {
            let body_match_session_ids = resolve_body_match_session_ids(
                self,
                ConversationRecordKind::Web,
                query.as_deref(),
                adapter_id.as_deref(),
                source_id.as_deref(),
                true,
            )
            .await?;
            let mut items = crate::storage::list_web_record_sessions_with_body_matches_sqlx(
                pool,
                adapter_id.as_deref(),
                source_id.as_deref(),
                query.as_deref(),
                body_match_session_ids.as_deref(),
                matching_raw_models.as_deref(),
                limit,
                offset,
            )
            .await?;
            crate::pricing::session_model_tags::hydrate_session_list_model_tags(
                pool,
                ConversationRecordKind::Web,
                &mut items,
            )
            .await?;
            hydrate_session_list_short_ids(pool, ConversationRecordKind::Web, &mut items).await?;
            Ok(items)
        }
    }

    pub async fn get_web_record_session(
        &self,
        params: ConversationSessionGetParams,
    ) -> AppResult<crate::model::ConversationSessionDetail> {
        let pool = self.kernel.read_pool();
        let session_id =
            crate::storage::resolve_web_record_session_id_prefix_sqlx(pool, &params.session_id)
                .await?;
        let mut detail =
            crate::storage::load_web_record_session_detail_sqlx(pool, &session_id).await?;
        crate::pricing::session_model_tags::hydrate_session_detail_model_tags(pool, &mut detail)
            .await?;
        hydrate_session_detail_short_id(pool, ConversationRecordKind::Web, &mut detail).await?;
        Ok(detail)
    }

    pub async fn search_conversation_records(
        &self,
        params: ConversationSearchParams,
    ) -> AppResult<ConversationSearchResult> {
        self.search_conversation_records_with_recent_deltas(params, None)
            .await
    }

    pub async fn replay_conversation_session_projection(
        &self,
        session_id: &str,
    ) -> AppResult<crate::model::ConversationSessionDetail> {
        let pool = self.kernel.read_pool();
        let resolved_id =
            crate::storage::resolve_conversation_session_id_prefix_sqlx(pool, session_id).await?;

        let detail = crate::storage::load_conversation_session_detail_sqlx(pool, &resolved_id)
            .await
            .map_err(AppError::external)?;

        let source = crate::storage::load_conversation_stream_sqlx(pool, &detail.session.source_id)
            .await?
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "conversation source '{}' not found",
                    detail.session.source_id
                ))
            })?;

        let adapter =
            crate::adapters::adapters::load_conversation_adapter_sqlx(pool, &source.adapter_id)
                .await?;

        let adapter_ref = adapter.as_ref().ok_or_else(|| {
            AppError::NotFound(format!(
                "conversation adapter '{}' not found for source '{}'",
                source.adapter_id, source.id
            ))
        })?;

        let settings = self.kernel.app_settings_value();
        let managed_root = self.kernel.config().conversation_adapter_dir();
        let read_result =
            crate::adapters::runner::run_external_adapter_read_session_with_shared_root(
                adapter_ref,
                &source,
                Some(&detail.session.external_id),
                &settings,
                Some(&managed_root),
            )
            .await
            .map_err(|e| AppError::External(e.to_string()))?;

        let normalized = read_result
            .sessions
            .into_iter()
            .find(|s| s.external_id == detail.session.external_id)
            .ok_or_else(|| {
                AppError::NotFound(format!(
                    "session '{}' not found in adapter source output",
                    detail.session.external_id
                ))
            })?;

        // #204：单会话重投影也要回签综合内容 Hash，否则下一轮同步会因基座
        // Hash 与水位不一致而反复整源重解析。
        let adapter_content_hash =
            crate::adapters::runner::adapter_runtime_content_hash(adapter_ref)
                .map_err(|error| AppError::External(error.to_string()))?;

        let card_contract_version = adapter_ref.card_contract_version;
        let payload_policy_version = crate::adapters::runner::CONVERSATION_PAYLOAD_POLICY_VERSION;
        let projection_version = adapter_ref.projection_version;

        let write_pool = self.kernel.write_pool().map_err(AppError::from)?;
        crate::maintenance::reproject::reproject_conversation_session_sqlx(
            write_pool,
            &source,
            &normalized,
            adapter_content_hash.as_deref(),
            card_contract_version,
            payload_policy_version,
            projection_version,
        )
        .await?;

        crate::storage::load_conversation_session_detail_sqlx(pool, &resolved_id)
            .await
            .map_err(AppError::external)
    }
}

/// 解析正文命中会话集合。
///
/// 索引就绪时用 Tantivy；缺失/过期/构建中/损坏时退回 SQLite 事实上的完整高信号扫描。
/// 两条路径共用同一份语料策略，因此命中口径一致，`None` 只在没有关键字时出现。
async fn hydrate_session_list_short_ids(
    pool: &sqlx::SqlitePool,
    record_kind: ConversationRecordKind,
    items: &mut [crate::model::ConversationSessionListItem],
) -> AppResult<()> {
    if items.is_empty() {
        return Ok(());
    }
    let (table, prefix) = match record_kind {
        ConversationRecordKind::Session => ("conversation_sessions", "conversation-session-"),
        ConversationRecordKind::Web => ("web_record_sessions", "web-record-session-"),
    };
    let ids: Vec<String> = items.iter().map(|item| item.session.id.clone()).collect();
    let short_map = crate::storage::resolve_unique_short_ids_for_table_sqlx(
        pool,
        table,
        prefix,
        &ids,
        asset_core::contracts::id_fragment::SESSION_SHORT_ID_BASE_LEN,
    )
    .await?;
    for item in items {
        item.short_id = short_map.get(&item.session.id).cloned().unwrap_or_else(|| {
            asset_core::contracts::id_fragment::conversation_id_fragment(&item.session.id)
        });
    }
    Ok(())
}

async fn hydrate_session_detail_short_id(
    pool: &sqlx::SqlitePool,
    record_kind: ConversationRecordKind,
    detail: &mut crate::model::ConversationSessionDetail,
) -> AppResult<()> {
    let (table, prefix) = match record_kind {
        ConversationRecordKind::Session => ("conversation_sessions", "conversation-session-"),
        ConversationRecordKind::Web => ("web_record_sessions", "web-record-session-"),
    };
    let ids = vec![detail.session.id.clone()];
    let short_map = crate::storage::resolve_unique_short_ids_for_table_sqlx(
        pool,
        table,
        prefix,
        &ids,
        asset_core::contracts::id_fragment::SESSION_SHORT_ID_BASE_LEN,
    )
    .await?;
    detail.short_id = short_map
        .get(&detail.session.id)
        .cloned()
        .unwrap_or_else(|| {
            asset_core::contracts::id_fragment::conversation_id_fragment(&detail.session.id)
        });
    Ok(())
}

async fn resolve_body_match_session_ids(
    service: &ConversationsService,
    record_kind: ConversationRecordKind,
    query: Option<&str>,
    adapter_id: Option<&str>,
    source_id: Option<&str>,
    aggregate_to_parent: bool,
) -> AppResult<Option<Vec<String>>> {
    let Some(query) = query.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    let index_kind = match record_kind {
        ConversationRecordKind::Session => "session",
        ConversationRecordKind::Web => "web",
    };
    // project_path 在 SQL 里是子串语义，交给外层的唯一筛选权威处理，索引侧不预先收窄。
    if let Some(session_ids) = service
        .search
        .search_session_ids(
            asset_core::contracts::conversation_search_port::ConversationSessionSearchRequest {
                query: query.to_string(),
                record_kind: index_kind.to_string(),
                adapter_id: adapter_id.map(str::to_string),
                source_id: source_id.map(str::to_string),
                project_path: None,
                aggregate_to_parent,
            },
        )
        .await?
    {
        return Ok(Some(session_ids));
    }
    Ok(Some(
        crate::search::documents::search_session_ids_by_corpus_sqlx(
            service.kernel.read_pool(),
            record_kind,
            query,
            aggregate_to_parent,
        )
        .await?,
    ))
}

#[cfg(test)]
#[path = "sessions_tests.rs"]
mod tests;
