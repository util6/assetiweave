use asset_service::AppService;
use std::io::{IsTerminal, Write};

use anyhow::{Context, Result};
use asset_service::conversations::ConversationCardDetail;
use asset_service::conversations::{
    ConversationAdapterPackageInspectParams, ConversationAdapterWorkspaceUpgradeParams,
    ConversationCardGetParams, ConversationCleanupCandidateParams, ConversationDataAuditParams,
    ConversationDataRepairParams, ConversationDataRollbackParams, ConversationOutlineParams,
    ConversationSyncMode, ConversationSyncParams,
};
use serde_json::Value;

use crate::args::conversation::{
    ConversationDataCandidatesArgs, ConversationDataCleanupArgs, ConversationSyncArgs,
};
use crate::service::conversation_presync::{self, PresyncOutcome};
use crate::service::CliService;

pub struct ConversationOperations<'a> {
    app_service: &'a AppService,
}

impl<'a> ConversationOperations<'a> {
    pub fn new(app_service: &'a AppService) -> Self {
        Self { app_service }
    }

    pub async fn inspect_adapter(&self, adapter_id: String) -> Result<Value> {
        let params = ConversationAdapterPackageInspectParams {
            adapter_id: Some(adapter_id),
            package_id: None,
        };
        let result = self
            .app_service
            .conversations()
            .inspect_conversation_adapter_package(params)
            .await
            .context("failed to inspect conversation adapter")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn sync_conversations(&self, args: &ConversationSyncArgs) -> Result<Value> {
        let mode = if args.full {
            ConversationSyncMode::Full
        } else {
            ConversationSyncMode::Incremental
        };
        let params = ConversationSyncParams {
            source_id: args.source.clone(),
            adapter_id: args.adapter.clone(),
            record_kind: args.kind.clone(),
            mode,
            dry_run: args.dry_run,
        };
        let is_tty = std::io::stderr().is_terminal();
        let result = self
            .app_service
            .conversations()
            .sync_conversations_with_progress(
                params,
                move |completed, total, current_detail, _completed_adapters| {
                    if is_tty {
                        if let Some(ref detail) = current_detail {
                            eprint!("\r\x1b[2K⠋ [{completed}/{total}] {detail}");
                        } else {
                            eprint!("\r\x1b[2K⠋ [{completed}/{total}] 同步中...");
                        }
                        let _ = std::io::stderr().flush();
                    }
                },
            )
            .await;

        if std::io::stderr().is_terminal() {
            eprint!("\r\x1b[2K");
            let _ = std::io::stderr().flush();
        }

        let result = result.context("failed to synchronize conversations")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn audit_data(
        &self,
        source: Option<String>,
        record_kind: Option<String>,
    ) -> Result<Value> {
        let params = ConversationDataAuditParams {
            source_id: source,
            record_kind,
            include_resolved: false,
        };
        let result = self
            .app_service
            .conversations()
            .audit_conversation_data(params)
            .await
            .context("failed to audit conversation data")?;
        let mut payload = serde_json::to_value(result)?;
        // 索引磁盘实占与孤儿代是"派生索引"健康的一半：审计输出必须同时给出
        // 活跃代体积与索引根目录实占，否则空间泄漏在 CLI 侧完全不可见。
        if let Ok(status) = self
            .app_service
            .conversation_search()
            .get_conversation_search_index_status()
            .await
        {
            if let Some(object) = payload.as_object_mut() {
                object.insert(
                    "search_index_storage".to_string(),
                    serde_json::json!({
                        "health": status.health,
                        "active_generation": status.active_generation,
                        "document_count": status.document_count,
                        "size_bytes": status.size_bytes,
                        "active_size_bytes": status.active_size_bytes,
                        "total_disk_bytes": status.total_disk_bytes,
                        "orphan_generation_count": status.orphan_generation_count,
                    }),
                );
            }
        }
        Ok(payload)
    }

    /// 主库空间体检或紧实。
    ///
    /// 这是 #218 契约里唯一允许触发"全量 VACUUM 引导"的显式维护入口：
    /// 启动、同步、搜索都不会走到这里，必须由用户显式执行。
    pub async fn compact_database_space(&self, health_only: bool, yes: bool) -> Result<Value> {
        let health = self
            .app_service
            .database_space_health()
            .await
            .context("failed to read database space health")?;
        if health_only {
            return Ok(serde_json::to_value(health)?);
        }
        if !yes {
            return Err(anyhow::anyhow!(
                "conversation data compact requires yes=true (it rewrites the main database)"
            ));
        }
        let report = self
            .app_service
            .reclaim_database_space_now()
            .await
            .context("failed to reclaim database space")?;
        Ok(serde_json::json!({
            "health_before": serde_json::to_value(&health)?,
            "report": serde_json::to_value(&report)?,
        }))
    }

    /// 只读盘点清理候选（三类分类 + 记忆锚点保护标记）。
    ///
    /// 命令不写数据库：不写墓碑、不删行、不 bump 检索修订号。
    pub async fn list_cleanup_candidates(
        &self,
        args: &ConversationDataCandidatesArgs,
    ) -> Result<asset_service::conversations::ConversationCleanupCandidateReport> {
        let params = ConversationCleanupCandidateParams {
            source_id: args.source.clone(),
            categories: args.category.clone(),
            noise: args.noise.to_params(),
            limit: Some(args.limit),
            offset: Some(args.offset),
        };
        self.app_service
            .conversations()
            .list_conversation_cleanup_candidates(params)
            .await
            .context("failed to list conversation cleanup candidates")
    }

    /// 受控级联清理（默认干跑：不带 `--yes` 时零写入）。
    pub async fn cleanup_conversations(
        &self,
        args: &ConversationDataCleanupArgs,
    ) -> Result<asset_service::conversations::ConversationCleanupReport> {
        let params = asset_service::conversations::ConversationCleanupParams {
            session_ids: args.session.clone(),
            categories: args.category.clone(),
            source_id: args.source.clone(),
            noise: args.noise.to_params(),
            dry_run: args.dry_run,
            confirm: args.yes,
            force_referenced: args.force_referenced,
        };
        self.app_service
            .conversations()
            .cleanup_conversations(params)
            .await
            .context("failed to clean up conversation data")
    }

    /// 跨设备本地库无冲突 `ATTACH DATABASE` 合并（默认干跑：不带 `--yes` 时零写入）。
    pub async fn merge_conversation_database(
        &self,
        args: &crate::args::conversation::ConversationDataMergeArgs,
    ) -> Result<asset_service::conversations::ConversationDatabaseMergeReport> {
        let params = asset_service::conversations::ConversationDatabaseMergeParams {
            peer_db_path: args.peer_db.clone(),
            dry_run: args.dry_run,
            yes: args.yes,
        };
        let handle = self
            .app_service
            .conversations()
            .start_conversation_database_merge_task(params)
            .context("failed to start conversation database merge task")?;
        self.app_service
            .conversations()
            .wait_conversation_database_merge_task(&handle)
            .await
            .context("failed to merge conversation database")
    }

    pub async fn repair_data(
        &self,
        source: Option<String>,
        record_kind: Option<String>,
        dry_run: bool,
        resync: bool,
        yes: bool,
    ) -> Result<Value> {
        let params = ConversationDataRepairParams {
            source_id: source,
            record_kind,
            dry_run,
            yes,
            resync,
        };
        let result = self
            .app_service
            .conversations()
            .repair_conversation_data(params)
            .await
            .context("failed to repair conversation data")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn rollback_data(
        &self,
        backup_path: String,
        dry_run: bool,
        yes: bool,
    ) -> Result<Value> {
        let params = ConversationDataRollbackParams {
            backup_path,
            dry_run,
            yes,
        };
        let result = self
            .app_service
            .conversations()
            .rollback_conversation_data(params)
            .await
            .context("failed to rollback conversation data")?;
        Ok(serde_json::to_value(result)?)
    }

    #[allow(dead_code)]
    pub async fn get_outline(
        &self,
        id: String,
        detail_level: asset_service::conversations::ConversationOutlineDetailLevel,
        layer: Option<String>,
    ) -> Result<Value> {
        let params = ConversationOutlineParams {
            id,
            detail_level,
            layer,
        };
        let outline = self
            .app_service
            .conversations()
            .get_conversation_outline(params)
            .await
            .context("failed to get conversation outline")?;
        Ok(serde_json::to_value(outline)?)
    }

    pub async fn get_outlines(
        &self,
        ids: Vec<String>,
        detail_level: asset_service::conversations::ConversationOutlineDetailLevel,
        layer: Option<String>,
    ) -> Result<Value> {
        let outline = self
            .app_service
            .conversations()
            .get_conversation_outlines_with_layer(&ids, detail_level, layer)
            .await
            .context("failed to get conversation outline")?;
        Ok(serde_json::to_value(outline)?)
    }

    pub async fn get_card(&self, card_id: String) -> Result<ConversationCardDetail> {
        let params = ConversationCardGetParams { card_id };
        let card = self
            .app_service
            .conversations()
            .get_conversation_card(params)
            .await
            .context("failed to get conversation card")?;
        Ok(card)
    }

    pub async fn upgrade_adapter_workspace(
        &self,
        params: ConversationAdapterWorkspaceUpgradeParams,
    ) -> Result<Value> {
        let result = self
            .app_service
            .conversations()
            .upgrade_conversation_adapter_workspace(params)
            .await
            .context("failed to upgrade conversation adapter workspace")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn unregister_adapter(
        &self,
        adapter_id: String,
        dry_run: bool,
        yes: bool,
    ) -> Result<Value> {
        self.app_service
            .conversations()
            .unregister_conversation_adapter(
                asset_service::conversations::ConversationAdapterUnregisterParams {
                    adapter_id,
                    dry_run,
                    yes,
                },
            )
            .await
            .context("failed to unregister conversation adapter")
    }

    /// Flip one adapter's `plugin_enablements` declaration (#348).
    ///
    /// Returns the backend's typed effective state so the command layer can
    /// render it without guessing; errors keep the underlying `AppError`
    /// reachable so `CliError::from_anyhow` can map validation failures.
    pub async fn set_adapter_enabled(
        &self,
        adapter_id: String,
        enabled: bool,
    ) -> Result<asset_service::conversations::ConversationAdapterEnablement> {
        self.app_service
            .conversations()
            .set_conversation_adapter_enabled(&adapter_id, enabled)
            .await
            .context("failed to update conversation adapter enablement")
    }
}

/// 会话搜索的 CLI 入参。
pub struct ConversationSearchCliRequest {
    pub query: String,
    pub kinds: Vec<String>,
    pub semantic_roles: Vec<String>,
    pub include_answers: Option<bool>,
    pub limit: usize,
    pub offset: usize,
    pub since: Option<String>,
    pub until: Option<String>,
    pub timeline: bool,
}

/// 会话列举与前置同步的编排（#422）。
///
/// 从 `service/mod.rs` 搬出来（#422 review B4）：`mod.rs` 是通用门面，会话侧的
/// 编排细节不属于它。这里只做**转发与折叠**，绝不直接读 SQLite。
impl CliService {
    pub async fn search_conversations(
        &self,
        request: ConversationSearchCliRequest,
    ) -> Result<asset_service::conversations::ConversationSearchResult> {
        let params = asset_service::conversations::ConversationSearchParams {
            record_kind: None,
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: request.query,
            content_types: vec![],
            card_kinds: request.kinds,
            semantic_roles: request.semantic_roles,
            include_prompts: None,
            include_cards: None,
            include_answers: request.include_answers,
            since: request.since,
            until: request.until,
            timeline: request.timeline,
            limit: Some(request.limit),
            offset: Some(request.offset),
            search_options: None,
        };
        self.app_service
            .conversations()
            .search_conversation_records(params)
            .await
            .context("failed to search conversation records")
    }

    pub async fn list_conversation_sessions(
        &self,
        args: &crate::args::conversation::ConversationListArgs,
        since: Option<String>,
    ) -> Result<Vec<asset_service::conversations::ConversationSessionListItem>> {
        let project_path = if args.current_project {
            std::env::current_dir()
                .ok()
                .map(|p| p.to_string_lossy().to_string())
        } else {
            args.project.clone()
        };
        let base_params = asset_service::conversations::ConversationSessionListParams {
            adapter_id: args.adapter.clone(),
            source_id: None,
            query: args.query.clone(),
            limit: Some(args.limit),
            offset: Some(args.offset),
            project_path,
            since,
            until: None,
            window: None,
            range: None,
            parent_session_id: args.parent.clone(),
            order_asc: false,
            model_tag_ids: None,
            skill_ids: None,
        };

        if !args.unprocessed {
            return self
                .app_service
                .conversations()
                .list_conversation_sessions(base_params)
                .await
                .context("failed to list conversation sessions");
        }

        // 未处理过滤与分页顺序由后端统一收口（过滤在分页之前完成）。
        self.app_service
            .memory()
            .list_unprocessed_conversation_sessions(
                asset_service::memory::UnprocessedSessionScanParams {
                    list: base_params,
                    limit: args.limit,
                    offset: args.offset,
                },
            )
            .await
            .context("failed to list unprocessed conversation sessions")
    }

    pub async fn list_conversation_adapters(
        &self,
    ) -> Result<Vec<asset_service::conversations::ConversationAdapter>> {
        self.app_service
            .conversations()
            .list_conversation_adapters()
            .await
            .context("failed to list conversation adapters")
    }

    /// `aiwc conversation list` 的前置轻量增量同步编排（#422）。
    ///
    /// 在列举之前把本地新增会话拉进库；与显式 `conversation sync` 同源，
    /// 但跳过 8 秒按需查价并带预算超时保护。
    ///
    /// **任何失败都不会向上传播**：结果折叠成 5 态 + 单行告警，命令层照常列举、
    /// 退出码保持 0。预算来自窄作用域环境变量
    /// `ASSETIWEAVE_CONVERSATION_LIST_SYNC_TIMEOUT_MS`（默认 10s）。
    pub async fn presync_conversations_for_list(
        &self,
        skip: bool,
        adapter: Option<&str>,
    ) -> PresyncOutcome {
        if skip {
            return PresyncOutcome::skipped();
        }
        // web 适配器的记录不走 session 同步流水线：按作用域直接判为「无可同步对象」，
        // 不要让它落到 `no matching conversation sources` 的 failed 告警里。
        if let Some(adapter_id) = adapter {
            match self.list_conversation_adapters().await {
                Ok(adapters) => {
                    if conversation_presync::adapter_is_web_scope(&adapters, adapter_id) {
                        return PresyncOutcome::empty();
                    }
                }
                Err(error) => {
                    // 读适配器表失败（SQLITE_BUSY / 锁竞争）：**无法判定** web 作用域，
                    // 于是按「非 web」继续前置同步——宁可多同步一次，也不能让 list
                    // 失败退出（A1/B7）。痕迹留在进程日志里，stderr 只保留同步告警。
                    tracing::warn!(
                        error = %format!("{error:#}"),
                        adapter_id,
                        "conversation presync: failed to list adapters; assuming a non-web scope"
                    );
                }
            }
        }
        let params = ConversationSyncParams {
            source_id: None,
            adapter_id: adapter.map(str::to_string),
            record_kind: Some("session".to_string()),
            mode: ConversationSyncMode::Incremental,
            dry_run: false,
        };
        let budget = conversation_presync::sync_budget();
        let budget_ms = budget.as_millis() as u64;
        match self
            .app_service
            .conversations()
            .sync_conversations_for_presync_with_budget(params, budget)
            .await
        {
            Ok(value) => conversation_presync::classify_sync_result(&value, budget_ms),
            Err(error) => conversation_presync::classify_sync_error(&error, budget_ms),
        }
    }

    /// 当前作用域内最近一次**成功**的会话同步时间（`RFC3339` 文本，无记录为 `None`）。
    ///
    /// 作用域口径完全由 `AppService` 收口（已启用 + 非 web 的本地 session 适配器），
    /// CLI 只做转发，绝不直接读 SQLite。
    pub async fn conversation_last_sync_at(&self, adapter: Option<&str>) -> Result<Option<String>> {
        self.app_service
            .conversations()
            .conversation_last_sync_at(adapter)
            .await
            .context("failed to read the last conversation sync time")
    }
}
