use crate::accounts::AccountsService;
use crate::ai_orchestration::AiOrchestrationService;
#[cfg(feature = "desktop-slices")]
use crate::brand_icons::BrandIconsService;
use crate::conversation_search::ConversationSearchService;
use crate::conversations::ConversationsService;
use crate::memory::MemoryService;
use crate::skills::SkillsService;
#[cfg(feature = "desktop-slices")]
use crate::web_bridge::WebBridgeService;
use crate::AppHost;
use asset_core::contracts::*;
use asset_core::runtime::KernelRuntime;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct AppService {
    /// 请求绑定的进程级宿主运行时。生产与测试都必须通过同一运行时边界创建。
    pub runtime: Arc<AppHost>,
    pub db: asset_core::db::Database,
    pub db_path: PathBuf,
    pub agent_execution_port: Arc<dyn agent_contracts::AgentExecutionPort>,
    #[cfg(feature = "desktop-slices")]
    pub brand_icons: BrandIconsService,
    pub skills: SkillsService,
    pub accounts: AccountsService,
    pub conversation_search: ConversationSearchService,
    pub conversations: ConversationsService,
    pub memory: MemoryService,
    #[cfg(feature = "desktop-slices")]
    pub web_bridge: WebBridgeService,
    pub ai_orchestration: AiOrchestrationService,
}

impl AppService {
    pub fn host(&self) -> &Arc<AppHost> {
        &self.runtime
    }

    pub fn kernel(&self) -> &Arc<KernelRuntime> {
        self.runtime.kernel()
    }

    #[cfg(feature = "desktop-slices")]
    pub fn brand_icons(&self) -> &BrandIconsService {
        &self.brand_icons
    }

    pub fn skills(&self) -> &SkillsService {
        &self.skills
    }

    pub fn accounts(&self) -> &AccountsService {
        &self.accounts
    }

    pub fn conversation_search(&self) -> &ConversationSearchService {
        &self.conversation_search
    }

    pub fn conversations(&self) -> &ConversationsService {
        &self.conversations
    }

    pub fn memory(&self) -> &MemoryService {
        &self.memory
    }

    #[cfg(feature = "desktop-slices")]
    pub fn web_bridge(&self) -> &WebBridgeService {
        &self.web_bridge
    }

    pub fn ai_orchestration(&self) -> &AiOrchestrationService {
        &self.ai_orchestration
    }

    #[cfg(feature = "desktop-slices")]
    pub async fn start_local_web_bridge(&self) {
        crate::web_bridge::start_local_web_bridge(Arc::new(self.web_bridge.clone())).await;
    }

    #[cfg(feature = "desktop-slices")]
    pub async fn start_local_web_bridge_on_port(&self, port: u16) {
        crate::web_bridge::start_local_web_bridge_on_port(Arc::new(self.web_bridge.clone()), port)
            .await;
    }

    pub fn backend_settings(
        &self,
    ) -> AppResult<asset_core::runtime::app_settings::BackendSettings> {
        Ok(
            asset_core::runtime::app_settings::BackendSettings::from_value(
                &self.runtime.app_settings_value(),
            )?,
        )
    }

    pub fn get_agent_session(
        &self,
        params: crate::agents::AgentSessionGetParams,
    ) -> AppResult<crate::agents::AgentSessionGetResult> {
        let session_ref = params.session_ref;
        if let Some(snapshot) = self
            .runtime
            .agents()
            .session_streams()
            .get_by_ref(&session_ref.value)
        {
            Ok(crate::agents::AgentSessionGetResult::Available(Box::new(
                crate::agents::AgentSessionView::from_entry_snapshot(&snapshot),
            )))
        } else {
            Ok(crate::agents::AgentSessionGetResult::Unavailable(
                crate::agents::AgentSessionUnavailableView::new(session_ref),
            ))
        }
    }

    pub fn spawn_pipeline_task<T, F, Fut>(
        &self,
        spec: asset_core::tasks::TaskSpec,
        task: F,
    ) -> AppResult<asset_core::tasks::TaskHandle<T>>
    where
        T: serde::Serialize + Send + 'static,
        F: FnOnce(asset_core::tasks::TaskContext) -> Fut + Send + 'static,
        Fut: std::future::Future<
                Output = asset_core::tasks::InfraResult<asset_core::tasks::TaskOutput<T>>,
            > + Send
            + 'static,
    {
        Ok(self.runtime.kernel().spawn_pipeline_task(spec, task)?)
    }

    /// 统一自适应任务执行门面 (ADR-0017 / Issue #79)。
    pub async fn execute_task<T, F, Fut>(
        &self,
        spec: asset_core::tasks::TaskSpec,
        task: F,
    ) -> AppResult<asset_core::tasks::TaskHandle<T>>
    where
        T: serde::Serialize + Send + 'static,
        F: FnOnce(asset_core::tasks::TaskContext) -> Fut + Send + 'static,
        Fut: std::future::Future<
                Output = asset_core::tasks::InfraResult<asset_core::tasks::TaskOutput<T>>,
            > + Send
            + 'static,
    {
        Ok(self.runtime.kernel().execute_task(spec, task).await?)
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
