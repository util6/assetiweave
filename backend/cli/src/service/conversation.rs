use std::io::{IsTerminal, Write};

use anyhow::{Context, Result};
use asset_core::application::{
    AppService, ConversationAdapterPackageInspectParams, ConversationAdapterWorkspaceUpgradeParams,
    ConversationCardGetParams, ConversationCleanupCandidateParams, ConversationDataAuditParams,
    ConversationDataRepairParams, ConversationDataRollbackParams, ConversationOutlineParams,
    ConversationSyncMode, ConversationSyncParams,
};
use asset_core::domain::conversations::ConversationCardDetail;
use serde_json::Value;

use crate::args::conversation::{
    ConversationDataCandidatesArgs, ConversationDataCleanupArgs, ConversationSyncArgs,
};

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
            .inspect_conversation_adapter_package(params)
            .await
            .context("failed to inspect conversation adapter")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn list_sources(&self) -> Result<Value> {
        let sources = self
            .app_service
            .list_sources()
            .await
            .context("failed to list sources")?;
        Ok(serde_json::to_value(sources)?)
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

    pub async fn sync_source(&self, source_id: String, full: bool) -> Result<Value> {
        let params = ConversationSyncParams {
            source_id: Some(source_id),
            adapter_id: None,
            record_kind: None,
            mode: if full {
                ConversationSyncMode::Full
            } else {
                ConversationSyncMode::Incremental
            },
            dry_run: false,
        };
        let result = self
            .app_service
            .sync_conversations(params)
            .await
            .context("failed to sync conversation source")?;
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
            .audit_conversation_data(params)
            .await
            .context("failed to audit conversation data")?;
        let mut payload = serde_json::to_value(result)?;
        // 索引磁盘实占与孤儿代是"派生索引"健康的一半：审计输出必须同时给出
        // 活跃代体积与索引根目录实占，否则空间泄漏在 CLI 侧完全不可见。
        if let Ok(status) = self
            .app_service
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
    ) -> Result<asset_core::application::ConversationCleanupCandidateReport> {
        let params = ConversationCleanupCandidateParams {
            source_id: args.source.clone(),
            categories: args.category.clone(),
            claimed_native_ids: args.claimed_native_id.clone(),
            stale_grace_days: args.stale_grace_days,
            low_value_max_turns: args.low_value_max_turns,
            low_value_max_chars: args.low_value_max_chars,
            low_value_max_bytes: args.low_value_max_bytes,
            low_value_keywords: args.low_value_keyword.clone(),
            limit: Some(args.limit),
            offset: Some(args.offset),
        };
        self.app_service
            .list_conversation_cleanup_candidates(params)
            .await
            .context("failed to list conversation cleanup candidates")
    }

    /// 受控级联清理（默认干跑：不带 `--yes` 时零写入）。
    pub async fn cleanup_conversations(
        &self,
        args: &ConversationDataCleanupArgs,
    ) -> Result<asset_core::application::ConversationCleanupReport> {
        let params = asset_core::application::ConversationCleanupParams {
            session_ids: args.session.clone(),
            categories: args.category.clone(),
            source_id: args.source.clone(),
            claimed_native_ids: args.claimed_native_id.clone(),
            stale_grace_days: args.stale_grace_days,
            low_value_max_turns: args.low_value_max_turns,
            low_value_max_chars: args.low_value_max_chars,
            low_value_keywords: args.low_value_keyword.clone(),
            dry_run: args.dry_run,
            confirm: args.yes,
            force_referenced: args.force_referenced,
        };
        self.app_service
            .cleanup_conversations(params)
            .await
            .context("failed to clean up conversation data")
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
            .rollback_conversation_data(params)
            .await
            .context("failed to rollback conversation data")?;
        Ok(serde_json::to_value(result)?)
    }

    #[allow(dead_code)]
    pub async fn get_outline(
        &self,
        id: String,
        detail_level: asset_core::backend::domain::conversations::outline::ConversationOutlineDetailLevel,
        layer: Option<String>,
    ) -> Result<Value> {
        let params = ConversationOutlineParams {
            id,
            detail_level,
            layer,
        };
        let outline = self
            .app_service
            .get_conversation_outline(params)
            .await
            .context("failed to get conversation outline")?;
        Ok(serde_json::to_value(outline)?)
    }

    pub async fn get_outlines(
        &self,
        ids: Vec<String>,
        detail_level: asset_core::backend::domain::conversations::outline::ConversationOutlineDetailLevel,
        layer: Option<String>,
    ) -> Result<Value> {
        let outline = self
            .app_service
            .get_conversation_outlines_with_layer(&ids, detail_level, layer)
            .await
            .context("failed to get conversation outline")?;
        Ok(serde_json::to_value(outline)?)
    }

    pub async fn get_card(&self, card_id: String) -> Result<ConversationCardDetail> {
        let params = ConversationCardGetParams { card_id };
        let card = self
            .app_service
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
            .upgrade_conversation_adapter_workspace(params)
            .await
            .context("failed to upgrade conversation adapter workspace")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn register_adapter(
        &self,
        manifest_path: String,
        dry_run: bool,
        yes: bool,
    ) -> Result<Value> {
        let result = self
            .app_service
            .register_conversation_adapter(
                asset_core::infrastructure::conversations::ExternalAdapterRegisterParams {
                    manifest_path,
                    dry_run,
                    yes,
                },
            )
            .await
            .context("failed to register conversation adapter")?;
        Ok(result)
    }

    pub async fn register_adapter_dev(
        &self,
        package_dir: Option<String>,
        developer: bool,
        dry_run: bool,
        yes: bool,
    ) -> Result<Value> {
        self.app_service
            .register_conversation_adapter_dev(package_dir, developer, dry_run, yes)
            .await
            .context("failed to register developer conversation adapter")
    }

    pub async fn unregister_adapter(
        &self,
        adapter_id: String,
        dry_run: bool,
        yes: bool,
    ) -> Result<Value> {
        self.app_service
            .unregister_conversation_adapter(
                asset_core::application::ConversationAdapterUnregisterParams {
                    adapter_id,
                    dry_run,
                    yes,
                },
            )
            .await
            .context("failed to unregister conversation adapter")
    }
}
