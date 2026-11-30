use super::prelude::*;

#[derive(Clone)]
pub struct AppService {
    /// 请求绑定的进程级运行时。生产与测试都必须通过同一运行时边界创建。
    pub(super) runtime: std::sync::Arc<crate::backend::infrastructure::runtime::AppRuntime>,
    pub(super) db: crate::backend::store::Database,
    pub(super) db_path: PathBuf,
    pub(super) context: RequestContext,
    pub(super) agent_runtime_manager:
        std::sync::Arc<crate::backend::infrastructure::agent_market::AgentRuntimeManager>,
    pub(super) agent_runtime:
        std::sync::Arc<dyn crate::backend::infrastructure::agent_execution::AgentExecutionRuntime>,
    pub(super) agent_execution_port: std::sync::Arc<dyn agent_contracts::AgentExecutionPort>,
    pub(super) conversation_adapter_catalog:
        std::sync::Arc<crate::backend::domain::conversations::ConversationAdapterCatalog>,
    pub(super) browser_runtime:
        std::sync::Arc<crate::backend::infrastructure::browser_host::BrowserSessionRuntime>,
    pub(super) system_browser_reader:
        std::sync::Arc<dyn crate::backend::infrastructure::system_browser::SystemBrowserReader>,
}

impl AppService {
    pub fn browser_runtime(
        &self,
    ) -> &std::sync::Arc<crate::backend::infrastructure::browser_host::BrowserSessionRuntime> {
        &self.browser_runtime
    }

    pub fn system_browser_reader(
        &self,
    ) -> &std::sync::Arc<dyn crate::backend::infrastructure::system_browser::SystemBrowserReader>
    {
        &self.system_browser_reader
    }

    #[cfg(test)]
    pub fn with_system_browser_reader_for_test(
        mut self,
        reader: std::sync::Arc<
            dyn crate::backend::infrastructure::system_browser::SystemBrowserReader,
        >,
    ) -> Self {
        self.system_browser_reader = reader;
        self
    }

    #[cfg(test)]
    pub fn with_browser_runtime_for_test(
        mut self,
        browser_runtime: std::sync::Arc<
            crate::backend::infrastructure::browser_host::BrowserSessionRuntime,
        >,
    ) -> Self {
        self.browser_runtime = browser_runtime;
        self
    }

    #[cfg(test)]
    pub fn with_browser_host_for_test(
        self,
        host: std::sync::Arc<dyn crate::backend::infrastructure::browser_host::BrowserHost>,
        interactive_timeout: Option<std::time::Duration>,
    ) -> Self {
        let mut runtime = crate::backend::infrastructure::browser_host::BrowserSessionRuntime::new(
            host,
            self.runtime.config().web_profiles_root.clone(),
        );
        if let Some(timeout) = interactive_timeout {
            runtime = runtime.with_interactive_timeout(timeout);
        }
        self.with_browser_runtime_for_test(std::sync::Arc::new(runtime))
    }
    /// 记忆存储的唯一构造入口。
    ///
    /// 根目录由绑定当前实例的运行时配置决定：生产环境是用户主目录下的
    /// `memories`（允许 `ASSETIWEAVE_MEMORY_ROOT` 覆盖），测试与临时库则强制落在
    /// 数据库同级的隔离目录。业务层禁止绕过本方法自建 `MemoryStorage`，
    /// 否则测试会与生产记忆目录互相污染，甚至被重建流程清空。
    pub fn memory_storage(&self) -> crate::backend::infrastructure::memory::storage::MemoryStorage {
        crate::backend::infrastructure::memory::storage::MemoryStorage::new_with_root(
            self.runtime.config().memory_root.clone(),
            self.tenant_id(),
        )
        .with_legacy_slug_prefix(crate::backend::application::memory::legacy_project_slug_prefix())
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
            .session_streams()
            .get_by_ref(&session_ref.value)
        {
            let requested_tenant = self.tenant_id();
            if let Some(meta_tenant) = &snapshot.metadata.tenant_id {
                if meta_tenant != requested_tenant {
                    return Ok(
                        crate::backend::application::agents::AgentSessionGetResult::Unavailable(
                            crate::backend::application::agents::AgentSessionUnavailableView {
                                schema_version: 1,
                                session_ref,
                                state: "unavailable".to_string(),
                                reason: "notFoundOrExpired".to_string(),
                            },
                        ),
                    );
                }
            }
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
        Ok(self.runtime.task_runtime().run(spec, task)?)
    }

    /// 统一自适应任务执行门面 (ADR-0017 / Issue #79)
    ///
    /// 依据 `spec.admission` 的策略决定实际执行模式：
    /// - `Managed`：全量托管，按资源域入队执行并广播 UI 实时事件；
    /// - `Shadow`：影子观察，后台静默执行 (强制 user_visible = false)，收集内存滑动窗口指标；
    /// - `Direct`：受控穿透直跑，使用 TaskContext::direct() 原地执行，返回已完成的 Fast-path TaskHandle。
    pub async fn execute_task<T, F, Fut>(
        &self,
        mut spec: crate::backend::infrastructure::tasks::TaskSpec,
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
        use crate::backend::infrastructure::tasks::TaskAdmission;
        match spec.admission {
            TaskAdmission::Managed => self.spawn_pipeline_task(spec, task),
            TaskAdmission::Shadow => {
                spec.user_visible = Some(false);
                self.spawn_pipeline_task(spec, task)
            }
            TaskAdmission::Direct => {
                let task_id = spec
                    .task_id
                    .clone()
                    .unwrap_or_else(|| format!("direct:{}", uuid::Uuid::new_v4()));
                let context = crate::backend::infrastructure::tasks::TaskContext::direct();
                let output = task(context)
                    .await
                    .map_err(crate::backend::application::AppError::from)?;
                Ok(
                    crate::backend::infrastructure::tasks::TaskHandle::completed(
                        task_id,
                        output.data,
                    ),
                )
            }
        }
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
