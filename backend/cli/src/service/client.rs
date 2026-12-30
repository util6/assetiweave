use std::sync::Arc;

use agent_providers::ProviderService;
use anyhow::{Context, Result};
use asset_service::conversations::{MainDbManagedStreamPort, MainDbSessionBirthSink};
use asset_service::AppService;

use super::{account, account_agent, conversation, memory, provider, system};
use crate::view_models::VersionViewModel;

pub struct CliService {
    pub(super) app_service: AppService,
    /// Independent provider control-plane service (`control_plane.sqlite`).
    /// Initialized only when the command's `StartupIntent` requests it.
    pub(super) provider_service: Option<Arc<ProviderService>>,
    pub(super) birth_sink: Option<Arc<MainDbSessionBirthSink>>,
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
}
