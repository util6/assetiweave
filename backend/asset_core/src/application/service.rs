use super::prelude::*;
use crate::backend::application::accounts::AccountsService;
use crate::backend::application::catalog::SkillsService;
use crate::backend::application::conversations::ConversationsService;
use crate::backend::application::memory::MemoryService;
use crate::backend::application::system::BrandIconsService;
use crate::backend::application::web_bridge::WebBridgeService;
use crate::backend::infrastructure::runtime::{AppHost, KernelRuntime};
use std::sync::Arc;

#[derive(Clone)]
pub struct AppService {
    /// 请求绑定的进程级宿主运行时。生产与测试都必须通过同一运行时边界创建。
    pub(super) runtime: Arc<AppHost>,
    pub(super) db: crate::backend::store::Database,
    pub(super) db_path: PathBuf,
    pub(super) agent_execution_port: Arc<dyn agent_contracts::AgentExecutionPort>,
    pub(super) brand_icons: BrandIconsService,
    pub(super) skills: SkillsService,
    pub(super) accounts: AccountsService,
    pub(super) conversations: ConversationsService,
    pub(super) memory: MemoryService,
    pub(super) web_bridge: WebBridgeService,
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
        crate::backend::application::memory::session_coordinator::start_session_memory_coordinator(
            self.memory.clone(),
        );
    }

    pub async fn start_local_web_bridge(&self) {
        crate::backend::application::web_bridge::start_local_web_bridge(Arc::new(
            self.web_bridge.clone(),
        ))
        .await;
    }

    pub async fn start_local_web_bridge_on_port(&self, port: u16) {
        crate::backend::application::web_bridge::start_local_web_bridge_on_port(
            Arc::new(self.web_bridge.clone()),
            port,
        )
        .await;
    }

    /// 记忆存储的唯一构造入口，委托至 [`MemoryService::memory_storage`]。
    pub fn memory_storage(&self) -> crate::backend::infrastructure::memory::storage::MemoryStorage {
        self.memory.memory_storage()
    }

    pub fn backend_settings(
        &self,
    ) -> AppResult<crate::backend::infrastructure::app_settings::BackendSettings> {
        Ok(
            crate::backend::infrastructure::app_settings::BackendSettings::from_value(
                &self.runtime.app_settings_value(),
            )?,
        )
    }

    pub fn get_agent_session(
        &self,
        params: crate::backend::application::agents::AgentSessionGetParams,
    ) -> AppResult<crate::backend::application::agents::AgentSessionGetResult> {
        let session_ref = params.session_ref;
        if let Some(snapshot) = self
            .runtime
            .agents()
            .session_streams()
            .get_by_ref(&session_ref.value)
        {
            Ok(
                crate::backend::application::agents::AgentSessionGetResult::Available(Box::new(
                    crate::backend::application::agents::AgentSessionView::from_entry_snapshot(
                        &snapshot,
                    ),
                )),
            )
        } else {
            Ok(
                crate::backend::application::agents::AgentSessionGetResult::Unavailable(
                    crate::backend::application::agents::AgentSessionUnavailableView::new(
                        session_ref,
                    ),
                ),
            )
        }
    }

    pub fn spawn_pipeline_task<T, F, Fut>(
        &self,
        spec: crate::backend::infrastructure::tasks::TaskSpec,
        task: F,
    ) -> AppResult<crate::backend::infrastructure::tasks::TaskHandle<T>>
    where
        T: serde::Serialize + Send + 'static,
        F: FnOnce(crate::backend::infrastructure::tasks::TaskContext) -> Fut + Send + 'static,
        Fut: std::future::Future<
                Output = crate::backend::infrastructure::tasks::InfraResult<
                    crate::backend::infrastructure::tasks::TaskOutput<T>,
                >,
            > + Send
            + 'static,
    {
        Ok(self.runtime.kernel().spawn_pipeline_task(spec, task)?)
    }

    /// 统一自适应任务执行门面 (ADR-0017 / Issue #79)。
    pub async fn execute_task<T, F, Fut>(
        &self,
        spec: crate::backend::infrastructure::tasks::TaskSpec,
        task: F,
    ) -> AppResult<crate::backend::infrastructure::tasks::TaskHandle<T>>
    where
        T: serde::Serialize + Send + 'static,
        F: FnOnce(crate::backend::infrastructure::tasks::TaskContext) -> Fut + Send + 'static,
        Fut: std::future::Future<
                Output = crate::backend::infrastructure::tasks::InfraResult<
                    crate::backend::infrastructure::tasks::TaskOutput<T>,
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
