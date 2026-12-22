use asset_core::application::prelude::*;
use asset_core::application::accounts::AccountsService;
use asset_core::application::catalog::SkillsService;
use asset_core::application::conversations::ConversationsService;
use asset_core::application::memory::MemoryService;
use asset_core::application::system::BrandIconsService;
use asset_core::application::web_bridge::WebBridgeService;
use asset_core::infrastructure::runtime::KernelRuntime;
use crate::AppHost;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppService {
    /// 请求绑定的进程级宿主运行时。生产与测试都必须通过同一运行时边界创建。
    pub runtime: Arc<AppHost>,
    pub db: asset_core::store::Database,
    pub db_path: PathBuf,
    pub agent_execution_port: Arc<dyn agent_contracts::AgentExecutionPort>,
    pub brand_icons: BrandIconsService,
    pub skills: SkillsService,
    pub accounts: AccountsService,
    pub conversations: ConversationsService,
    pub memory: MemoryService,
    pub web_bridge: WebBridgeService,
}

impl AppService {
    pub fn host(&self) -> &Arc<AppHost> {
        &self.runtime
    }

    pub fn kernel(&self) -> &Arc<KernelRuntime> {
        self.runtime.kernel()
    }

    pub fn brand_icons(&self) -> &BrandIconsService {
        &self.brand_icons
    }

    pub fn skills(&self) -> &SkillsService {
        &self.skills
    }

    pub fn accounts(&self) -> &AccountsService {
        &self.accounts
    }

    pub fn conversations(&self) -> &ConversationsService {
        &self.conversations
    }

    pub fn memory(&self) -> &MemoryService {
        &self.memory
    }

    pub fn web_bridge(&self) -> &WebBridgeService {
        &self.web_bridge
    }

    pub fn start_session_memory_coordinator(&self) {
        asset_core::application::memory::session_coordinator::start_session_memory_coordinator(
            self.memory.clone(),
        );
    }

    pub async fn start_local_web_bridge(&self) {
        asset_core::application::web_bridge::start_local_web_bridge(Arc::new(
            self.web_bridge.clone(),
        ))
        .await;
    }

    pub async fn start_local_web_bridge_on_port(&self, port: u16) {
        asset_core::application::web_bridge::start_local_web_bridge_on_port(
            Arc::new(self.web_bridge.clone()),
            port,
        )
        .await;
    }

    /// 记忆存储的唯一构造入口，委托至 [`MemoryService::memory_storage`]。
    pub fn memory_storage(&self) -> asset_core::infrastructure::memory::storage::MemoryStorage {
        self.memory.memory_storage()
    }

    pub fn backend_settings(
        &self,
    ) -> AppResult<asset_core::infrastructure::app_settings::BackendSettings> {
        Ok(
            asset_core::infrastructure::app_settings::BackendSettings::from_value(
                &self.runtime.app_settings_value(),
            )?,
        )
    }

    pub fn get_agent_session(
        &self,
        params: asset_core::application::agents::AgentSessionGetParams,
    ) -> AppResult<asset_core::application::agents::AgentSessionGetResult> {
        let session_ref = params.session_ref;
        if let Some(snapshot) = self
            .runtime
            .agents()
            .session_streams()
            .get_by_ref(&session_ref.value)
        {
            Ok(
                asset_core::application::agents::AgentSessionGetResult::Available(Box::new(
                    asset_core::application::agents::AgentSessionView::from_entry_snapshot(
                        &snapshot,
                    ),
                )),
            )
        } else {
            Ok(
                asset_core::application::agents::AgentSessionGetResult::Unavailable(
                    asset_core::application::agents::AgentSessionUnavailableView::new(
                        session_ref,
                    ),
                ),
            )
        }
    }

    pub fn spawn_pipeline_task<T, F, Fut>(
        &self,
        spec: asset_core::infrastructure::tasks::TaskSpec,
        task: F,
    ) -> AppResult<asset_core::infrastructure::tasks::TaskHandle<T>>
    where
        T: serde::Serialize + Send + 'static,
        F: FnOnce(asset_core::infrastructure::tasks::TaskContext) -> Fut + Send + 'static,
        Fut: std::future::Future<
                Output = asset_core::infrastructure::tasks::InfraResult<
                    asset_core::infrastructure::tasks::TaskOutput<T>,
                >,
            > + Send
            + 'static,
    {
        Ok(self.runtime.kernel().spawn_pipeline_task(spec, task)?)
    }

    /// 统一自适应任务执行门面 (ADR-0017 / Issue #79)。
    pub async fn execute_task<T, F, Fut>(
        &self,
        spec: asset_core::infrastructure::tasks::TaskSpec,
        task: F,
    ) -> AppResult<asset_core::infrastructure::tasks::TaskHandle<T>>
    where
        T: serde::Serialize + Send + 'static,
        F: FnOnce(asset_core::infrastructure::tasks::TaskContext) -> Fut + Send + 'static,
        Fut: std::future::Future<
                Output = asset_core::infrastructure::tasks::InfraResult<
                    asset_core::infrastructure::tasks::TaskOutput<T>,
                >,
            > + Send
            + 'static,
    {
        Ok(self.runtime.kernel().execute_task(spec, task).await?)
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
