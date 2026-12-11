use crate::view_models::{OverviewViewModel, VersionViewModel};
use agent_providers::ProviderService;
use anyhow::{Context, Result};
use asset_core::application::{
    mounting::SourceInput, AppService, AssetRefParams, ConversationSyncMode,
    ConversationSyncParams, ImportSkillParams, ListAssetsParams, SourceAddParams,
    SourceRemoveParams, SourceScanParams,
};
use asset_core::domain::{
    AssetGroupDetail, AssetKind, CatalogAsset, Source, SourceKind, TargetProfileDescriptor, Tenant,
};
use std::sync::Arc;

pub mod account;
pub mod conversation;
pub mod conversation_presync;
pub mod harvester;
pub mod memory;
pub mod provider;
pub mod provider_plan;
pub mod system;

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

pub struct CliService {
    app_service: AppService,
    /// Independent provider control-plane service (`control_plane.sqlite`).
    /// Held for the `aiwc provider` command tree (#381), which builds on #378.
    provider_service: Arc<ProviderService>,
}

impl CliService {
    pub async fn bootstrap() -> Result<Self> {
        match AppService::open_for_engine().await {
            Ok(app_service) => {
                // #378: boot the provider control plane and make its execution
                // bridge this process's single AgentExecutionPort so AI work no
                // longer reads the legacy agent-market tables.
                let providers = crate::provider_control_plane::bootstrap().await?;
                if let Some(runtime) =
                    asset_core::infrastructure::runtime::current_process_runtime()
                {
                    runtime.replace_execution_port(providers.execution_bridge.clone());
                }
                let app_service =
                    app_service.with_execution_port(providers.execution_bridge.clone());
                Ok(Self {
                    app_service,
                    provider_service: providers.service,
                })
            }
            Err(err) => {
                let err_detail = format!("{:#}", err);
                if err_detail.contains("missing in the resolved migrations") {
                    anyhow::bail!(
                        "failed to bootstrap AppService in In-Process CLI mode: detected outdated aiwc binary against database migrations.\n\
                         Caused by:\n    {}\n\n\
                         Hint: If developing in assetiweave workspace, set ASSETIWEAVE_ENV=development to use target/debug/aiwc, or run:\n    \
                         cargo build -p cli --bin aiwc\n\
                         or update the global CLI with:\n    \
                         pnpm cli:install",
                        err_detail
                    );
                }
                Err(err).context("failed to bootstrap AppService in In-Process CLI mode")
            }
        }
    }

    pub fn get_version_static() -> VersionViewModel {
        VersionViewModel {
            cli_version: env!("CARGO_PKG_VERSION").to_string(),
            engine_version: env!("CARGO_PKG_VERSION").to_string(),
            compatible: true,
            capabilities: vec![
                "skill_mounting".to_string(),
                "conversation_search".to_string(),
                "in_process_runtime".to_string(),
            ],
        }
    }

    /// 批量会话水位索引，供列表渲染与未处理判定共用（一次遍历全部项目状态）。
    pub async fn memory_session_watermark_index(
        &self,
    ) -> Result<std::collections::HashMap<String, u32>> {
        self.app_service
            .memory_session_watermark_index()
            .await
            .context("failed to build memory watermark index")
    }

    #[allow(dead_code)]
    pub fn app_service(&self) -> &AppService {
        &self.app_service
    }

    /// `aiwc provider` 操作门面（#381）。
    pub fn provider(&self) -> provider::ProviderOperations<'_> {
        provider::ProviderOperations::new(&self.provider_service)
    }

    pub async fn get_overview(&self) -> Result<OverviewViewModel> {
        let overview = self
            .app_service
            .overview()
            .await
            .context("failed to load catalog overview from AppService")?;

        Ok(OverviewViewModel {
            source_count: overview.source_count,
            asset_count: overview.asset_count,
            profile_count: overview.profile_count,
            last_scan_status: overview.last_scan_status,
        })
    }

    // --- Skills ---

    pub async fn list_skills(&self) -> Result<Vec<CatalogAsset>> {
        self.app_service
            .list_skills()
            .await
            .context("failed to list skills")
    }

    pub async fn mount_skill(
        &self,
        asset_ref: String,
        profile_id: String,
        dry_run: bool,
    ) -> Result<serde_json::Value> {
        let params = AssetRefParams {
            asset_ref,
            profile_id: Some(profile_id),
            dry_run,
            yes: false,
            unmount: false,
        };
        let result = self
            .app_service
            .mount_skill(params, true)
            .await
            .context("failed to mount skill")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn unmount_skill(
        &self,
        asset_ref: String,
        profile_id: String,
        dry_run: bool,
    ) -> Result<serde_json::Value> {
        let params = AssetRefParams {
            asset_ref,
            profile_id: Some(profile_id),
            dry_run,
            yes: false,
            unmount: false,
        };
        let result = self
            .app_service
            .mount_skill(params, false)
            .await
            .context("failed to unmount skill")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn backup_skill(&self, asset_id: String) -> Result<serde_json::Value> {
        let result = self
            .app_service
            .backup_skill(asset_id)
            .await
            .context("failed to backup skill")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn import_skill(
        &self,
        from: String,
        name: Option<String>,
        dry_run: bool,
    ) -> Result<serde_json::Value> {
        let params = ImportSkillParams {
            from,
            name,
            dry_run,
        };
        let result = self
            .app_service
            .import_skill(params)
            .await
            .context("failed to import skill")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn delete_skill(
        &self,
        asset_ref: String,
        profile_id: Option<String>,
        dry_run: bool,
    ) -> Result<serde_json::Value> {
        let params = AssetRefParams {
            asset_ref,
            profile_id,
            dry_run,
            yes: true,
            unmount: true,
        };
        let result = self
            .app_service
            .delete_skill(params)
            .await
            .context("failed to delete skill")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn list_skill_groups(&self) -> Result<Vec<AssetGroupDetail>> {
        self.app_service
            .list_skill_groups()
            .await
            .context("failed to list skill groups")
    }

    pub async fn get_skill_group(&self, group_id: String) -> Result<AssetGroupDetail> {
        self.app_service
            .get_skill_group(group_id)
            .await
            .context("failed to get skill group")
    }

    // --- Assets ---

    pub async fn list_assets(&self, kind: Option<String>) -> Result<Vec<CatalogAsset>> {
        let kind_enum = kind.and_then(|k| match k.to_lowercase().as_str() {
            "skill" => Some(AssetKind::Skill),
            "mcp" => Some(AssetKind::Mcp),
            "prompt" => Some(AssetKind::Prompt),
            "rule" => Some(AssetKind::Rule),
            _ => None,
        });

        self.app_service
            .list_assets(ListAssetsParams { kind: kind_enum })
            .await
            .context("failed to list assets")
    }

    // --- Sources ---

    pub async fn list_sources(&self) -> Result<Vec<Source>> {
        self.app_service
            .list_sources()
            .await
            .context("failed to list sources")
    }

    pub async fn add_source(
        &self,
        root_path: String,
        name: Option<String>,
        kind: Option<String>,
        dry_run: bool,
    ) -> Result<serde_json::Value> {
        let default_kind = kind.and_then(|k| match k.to_lowercase().as_str() {
            "skill" => Some(AssetKind::Skill),
            "mcp" => Some(AssetKind::Mcp),
            "prompt" => Some(AssetKind::Prompt),
            "rule" => Some(AssetKind::Rule),
            _ => None,
        });

        let source_name = name.unwrap_or_else(|| {
            std::path::Path::new(&root_path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Custom Source")
                .to_string()
        });

        let source = SourceInput {
            id: None,
            name: source_name,
            kind: SourceKind::Local,
            root_path,
            scanner_kind: None,
            source_origin: None,
            repo_root: None,
            scan_root: None,
            origin_app_kind: None,
            origin_provider_id: None,
            include_globs: vec![],
            exclude_globs: vec![],
            default_kind,
            enabled: true,
            priority: 0,
        };

        let params = SourceAddParams { source, dry_run };

        let result = self
            .app_service
            .add_source_with_options(params)
            .await
            .context("failed to add source")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn remove_source(
        &self,
        id: String,
        yes: bool,
        dry_run: bool,
    ) -> Result<serde_json::Value> {
        let params = SourceRemoveParams { id, dry_run, yes };
        let result = self
            .app_service
            .remove_source(params)
            .await
            .context("failed to remove source")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn scan_sources(
        &self,
        kind: Option<String>,
        dry_run: bool,
    ) -> Result<serde_json::Value> {
        let kind_enum = kind.and_then(|k| match k.to_lowercase().as_str() {
            "skill" => Some(AssetKind::Skill),
            "mcp" => Some(AssetKind::Mcp),
            "prompt" => Some(AssetKind::Prompt),
            "rule" => Some(AssetKind::Rule),
            _ => None,
        });

        let params = SourceScanParams {
            kind: kind_enum,
            dry_run,
        };
        let result = self
            .app_service
            .scan_sources(params)
            .await
            .context("failed to scan sources")?;
        Ok(serde_json::to_value(result)?)
    }

    // --- Tenants ---

    pub async fn list_tenants(&self) -> Result<Vec<Tenant>> {
        self.app_service
            .list_tenants()
            .await
            .context("failed to list tenants")
    }

    pub async fn active_tenant(&self) -> Result<Tenant> {
        self.app_service
            .active_tenant()
            .await
            .context("failed to get active tenant")
    }

    pub async fn switch_tenant(&self, tenant_id: String) -> Result<Tenant> {
        self.app_service
            .switch_tenant(tenant_id)
            .await
            .context("failed to switch tenant")
    }

    // --- Profiles ---

    pub fn list_profiles(&self) -> Result<Vec<TargetProfileDescriptor>> {
        self.app_service
            .list_target_profile_descriptors()
            .context("failed to list target profile descriptors")
    }

    // --- Conversations ---

    pub async fn search_conversations(
        &self,
        request: ConversationSearchCliRequest,
    ) -> Result<asset_core::application::ConversationSearchResult> {
        let params = asset_core::application::ConversationSearchParams {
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
            .search_conversation_records(params)
            .await
            .context("failed to search conversation records")
    }

    pub async fn list_conversation_sessions(
        &self,
        args: &crate::args::conversation::ConversationListArgs,
        since: Option<String>,
    ) -> Result<Vec<asset_core::domain::conversations::ConversationSessionListItem>> {
        let project_path = if args.current_project {
            std::env::current_dir()
                .ok()
                .map(|p| p.to_string_lossy().to_string())
        } else {
            args.project.clone()
        };
        let base_params = asset_core::application::ConversationSessionListParams {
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
        };

        if !args.unprocessed {
            return self
                .app_service
                .list_conversation_sessions(base_params)
                .await
                .context("failed to list conversation sessions");
        }

        // 未处理过滤与分页顺序由后端统一收口（过滤在分页之前完成）。
        self.app_service
            .list_unprocessed_conversation_sessions(
                asset_core::application::memory::UnprocessedSessionScanParams {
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
    ) -> Result<Vec<asset_core::domain::conversations::ConversationAdapter>> {
        self.app_service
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
    ) -> conversation_presync::PresyncOutcome {
        if skip {
            return conversation_presync::PresyncOutcome::skipped();
        }
        // web 适配器的记录不走 session 同步流水线：按作用域直接判为「无可同步对象」，
        // 不要让它落到 `no matching conversation sources` 的 failed 告警里。
        if let Some(adapter_id) = adapter {
            let adapters = self.list_conversation_adapters().await.unwrap_or_default();
            if conversation_presync::is_web_scope_adapter(&adapters, adapter_id) {
                return conversation_presync::PresyncOutcome::empty();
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
        match self
            .app_service
            .sync_conversations_for_presync_with_budget(params, budget)
            .await
        {
            Ok(value) => {
                conversation_presync::classify_sync_result(&value, budget.as_millis() as u64)
            }
            Err(err) => conversation_presync::classify_sync_error(
                &format!("{err:#}"),
                budget.as_millis() as u64,
            ),
        }
    }

    /// 当前作用域内最近一次**成功**的会话同步时间（`RFC3339` 文本，无记录为 `None`）。
    ///
    /// 作用域口径完全由 `AppService` 收口（已启用 + 非 web 的本地 session 适配器），
    /// CLI 只做转发，绝不直接读 SQLite。
    pub async fn conversation_last_sync_at(&self, adapter: Option<&str>) -> Result<Option<String>> {
        self.app_service
            .conversation_last_sync_at(adapter)
            .await
            .context("failed to read the last conversation sync time")
    }

    // --- Sub-operations Accessors ---

    pub fn system(&self) -> system::SystemOperations<'_> {
        system::SystemOperations::new(&self.app_service)
    }

    pub fn memory(&self) -> memory::MemoryOperations<'_> {
        memory::MemoryOperations::new(&self.app_service)
    }

    pub fn account(&self) -> account::AccountOperations<'_> {
        account::AccountOperations::new(&self.app_service)
    }

    pub fn conversation(&self) -> conversation::ConversationOperations<'_> {
        conversation::ConversationOperations::new(&self.app_service)
    }

    #[allow(dead_code)]
    pub fn harvester(&self) -> harvester::HarvesterOperations {
        harvester::HarvesterOperations
    }

    // --- Skills Acquisition & Remote ---

    pub async fn search_skills(
        &self,
        query: String,
        provider: String,
        limit: usize,
    ) -> Result<serde_json::Value> {
        let params = asset_core::application::SkillSearchParams {
            query,
            provider: Some(provider),
            limit: Some(limit),
        };
        let result = self
            .app_service
            .search_skills(params)
            .context("failed to search skills")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn acquire_skill(
        &self,
        params: asset_core::application::SkillAcquireParams,
    ) -> Result<serde_json::Value> {
        let result = self
            .app_service
            .acquire_skill(params)
            .await
            .context("failed to acquire skill")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn list_skill_remote_sources(&self) -> Result<serde_json::Value> {
        let result = self
            .app_service
            .list_skill_remote_sources()
            .await
            .context("failed to list skill remote sources")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn check_skill_remote_sources(
        &self,
        asset_id: Option<String>,
    ) -> Result<serde_json::Value> {
        let params = asset_core::application::SkillRemoteCheckParams { asset_id };
        let result = self
            .app_service
            .check_skill_remote_sources(params)
            .await
            .context("failed to check skill remote sources")?;
        Ok(serde_json::to_value(result)?)
    }
}
