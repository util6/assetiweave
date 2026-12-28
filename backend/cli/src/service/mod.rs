use crate::view_models::{OverviewViewModel, VersionViewModel};
use agent_providers::ProviderService;
use anyhow::{Context, Result};
use asset_service::conversations::{MainDbManagedStreamPort, MainDbSessionBirthSink};
use asset_service::skills::{AssetKind, CatalogAsset, Source, SourceKind, TargetProfile};
use asset_service::skills::{
    ImportSkillParams, ListAssetsParams, SourceAddParams, SourceInput, SourceRemoveParams,
    SourceScanParams,
};
use asset_service::AppService;
use std::sync::Arc;

pub mod account;
pub mod account_agent;
pub mod conversation;
pub mod conversation_presync;
pub mod memory;
pub mod provider;
pub mod provider_plan;
pub mod resolve;
pub mod self_update;
pub mod skill;
pub mod skill_actions;
pub mod skill_backup_delete;
pub mod skill_group;
mod skill_group_support;
pub mod skill_mounts;
pub mod skill_ops;
pub mod skill_switch;
pub mod system;

/// 会话搜索的 CLI 入参（定义在 [`conversation`] 子模块，这里保留原路径的再导出）。
pub use conversation::ConversationSearchCliRequest;

pub struct CliService {
    app_service: AppService,
    /// Independent provider control-plane service (`control_plane.sqlite`).
    /// Initialized only when the command's `StartupIntent` requests it.
    provider_service: Option<Arc<ProviderService>>,
    birth_sink: Option<Arc<MainDbSessionBirthSink>>,
}

impl CliService {
    #[allow(dead_code)]
    pub async fn bootstrap() -> Result<Self> {
        Self::bootstrap_with_intent(
            crate::commands::startup::StartupIntent::WRITABLE_WITH_CONTROL_PLANE,
        )
        .await
    }

    pub async fn bootstrap_with_intent(
        intent: crate::commands::startup::StartupIntent,
    ) -> Result<Self> {
        use crate::commands::startup::{ControlPlaneMode, DbAccess};

        let open_res = match intent.db {
            DbAccess::ReadOnly => AppService::open_readonly_for_engine().await,
            DbAccess::Writable => AppService::open_for_engine().await,
            DbAccess::None => anyhow::bail!("internal error: bootstrap called for static command"),
        };

        match open_res {
            Ok(mut app_service) => {
                let (provider_service, birth_sink) = match intent.control_plane {
                    ControlPlaneMode::Skip => (None, None),
                    ControlPlaneMode::Eager => {
                        let sink =
                            Arc::new(MainDbSessionBirthSink::new(app_service.pool().clone()));
                        let providers = crate::provider_control_plane::bootstrap(
                            MainDbManagedStreamPort::new(app_service.pool().clone()),
                            sink.clone(),
                        )
                        .await?;
                        if let Some(runtime) = asset_service::current_process_runtime() {
                            runtime.replace_execution_port(providers.execution_bridge.clone());
                        }
                        app_service =
                            app_service.with_execution_port(providers.execution_bridge.clone());
                        (Some(providers.service), Some(sink))
                    }
                };
                Ok(Self {
                    app_service,
                    provider_service,
                    birth_sink,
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
            .memory()
            .memory_session_watermark_index()
            .await
            .context("failed to build memory watermark index")
    }

    #[allow(dead_code)]
    pub fn app_service(&self) -> &AppService {
        &self.app_service
    }

    pub async fn flush_birth_certificates(&self) {
        if let Some(sink) = self.birth_sink.as_ref() {
            sink.flush().await;
        }
    }

    /// `aiwc provider` 操作门面（#381）。
    pub fn provider(&self) -> provider::ProviderOperations<'_> {
        provider::ProviderOperations::new(
            self.provider_service
                .as_ref()
                .expect("provider control plane must be bootstrapped for provider commands"),
        )
    }

    /// `aiwc account` 控制面 Agent 账号资产门面（#420）。
    pub fn agent_account(&self) -> account_agent::AgentAccountOperations<'_> {
        account_agent::AgentAccountOperations::new(
            self.provider_service
                .as_ref()
                .expect("provider control plane must be bootstrapped for agent account commands"),
        )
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
            .skills()
            .import_skill(params)
            .await
            .context("failed to import skill")?;
        Ok(serde_json::to_value(result)?)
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
            .skills()
            .list_assets(ListAssetsParams { kind: kind_enum })
            .await
            .context("failed to list assets")
    }

    // --- Sources ---

    pub async fn list_sources(&self) -> Result<Vec<Source>> {
        self.app_service
            .skills()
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
            .skills()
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
            .skills()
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
            .skills()
            .scan_sources(params)
            .await
            .context("failed to scan sources")?;
        Ok(serde_json::to_value(result)?)
    }

    // --- Profiles ---

    pub async fn list_profiles(&self) -> Result<Vec<TargetProfile>> {
        self.app_service
            .skills()
            .list_profiles()
            .await
            .context("failed to list target profiles")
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

    // --- Skills Acquisition & Remote ---

    pub async fn search_skills(
        &self,
        query: String,
        provider: String,
        limit: usize,
    ) -> Result<serde_json::Value> {
        let params = asset_service::skills::SkillSearchParams {
            query,
            provider: Some(provider),
            limit: Some(limit),
        };
        let result = self
            .app_service
            .skills()
            .search_skills(params)
            .context("failed to search skills")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn acquire_skill(
        &self,
        params: asset_service::skills::SkillAcquireParams,
    ) -> Result<serde_json::Value> {
        let result = self
            .app_service
            .skills()
            .acquire_skill(params)
            .await
            .context("failed to acquire skill")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn list_skill_remote_sources(&self) -> Result<serde_json::Value> {
        let result = self
            .app_service
            .skills()
            .list_skill_remote_sources()
            .await
            .context("failed to list skill remote sources")?;
        Ok(serde_json::to_value(result)?)
    }

    pub async fn check_skill_remote_sources(
        &self,
        asset_id: Option<String>,
    ) -> Result<serde_json::Value> {
        let params = asset_service::skills::SkillRemoteCheckParams { asset_id };
        let result = self
            .app_service
            .skills()
            .check_skill_remote_sources(params)
            .await
            .context("failed to check skill remote sources")?;
        Ok(serde_json::to_value(result)?)
    }
}
