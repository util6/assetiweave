use super::shutdown::ShutdownState;
use crate::backend::{
    infrastructure::app_settings::BackendSettings,
    infrastructure::error::{InfraError, InfraResult},
    infrastructure::events::{DomainEventConsumer, EventDispatcher, EventDispatcherHandle},
    infrastructure::tasks::{TaskAdmission, TaskHandle, TaskRuntime, TaskSpec},
    store::{Database, IdleMaintenanceReport, StoreResult},
};
use agent_contracts::AgentExecutionPort;
use arc_swap::ArcSwap;
use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// 零业务内核运行时：仅持有数据库池、执行端口契约、任务运行时、事件分发器、
/// 停机门闸、运行期配置与设置快照，严禁引用任何业务切片类型。
pub struct KernelRuntime {
    db_path: PathBuf,
    db: Database,
    agent_execution_port: ArcSwap<Arc<dyn AgentExecutionPort>>,
    task_runtime: TaskRuntime,
    shutdown: ShutdownState,
    shutdown_gate: tokio::sync::Mutex<()>,
    dispatcher: Mutex<Option<EventDispatcherHandle>>,
    config: Arc<super::config::RuntimeConfig>,
    settings: ArcSwap<serde_json::Value>,
}

impl KernelRuntime {
    pub fn new(
        db_path: PathBuf,
        db: Database,
        agent_execution_port: Arc<dyn AgentExecutionPort>,
        task_runtime: TaskRuntime,
        config: Arc<super::config::RuntimeConfig>,
        initial_settings: serde_json::Value,
    ) -> Arc<Self> {
        Arc::new(Self {
            db_path,
            db,
            agent_execution_port: ArcSwap::from_pointee(agent_execution_port),
            task_runtime,
            shutdown: ShutdownState::new(),
            shutdown_gate: tokio::sync::Mutex::new(()),
            dispatcher: Mutex::new(None),
            config,
            settings: ArcSwap::from_pointee(initial_settings),
        })
    }

    pub fn config(&self) -> Arc<super::config::RuntimeConfig> {
        Arc::clone(&self.config)
    }

    pub fn db(&self) -> &Database {
        &self.db
    }

    pub fn pool(&self) -> &sqlx::SqlitePool {
        self.db.pool()
    }

    pub fn read_pool(&self) -> &sqlx::SqlitePool {
        self.db.read_pool()
    }

    pub fn write_pool(&self) -> StoreResult<&sqlx::SqlitePool> {
        self.db.write_pool()
    }

    pub fn db_path(&self) -> &Path {
        &self.db_path
    }

    pub fn app_settings_value(&self) -> serde_json::Value {
        (**self.settings.load()).clone()
    }

    pub fn update_app_settings_value(&self, new_settings: serde_json::Value) {
        self.settings.store(Arc::new(new_settings));
    }

    pub fn backend_settings(&self) -> InfraResult<BackendSettings> {
        BackendSettings::from_value(&self.app_settings_value())
    }

    pub fn agent_execution_port(&self) -> Arc<dyn AgentExecutionPort> {
        (**self.agent_execution_port.load()).clone()
    }

    /// Replaces the execution port bound in the kernel runtime.
    pub fn replace_execution_port(&self, port: Arc<dyn AgentExecutionPort>) {
        self.agent_execution_port.store(Arc::new(port));
    }

    pub fn task_runtime(&self) -> &TaskRuntime {
        &self.task_runtime
    }

    pub fn spawn_pipeline_task<T, F, Fut>(
        &self,
        spec: TaskSpec,
        task: F,
    ) -> InfraResult<TaskHandle<T>>
    where
        T: serde::Serialize + Send + 'static,
        F: FnOnce(crate::backend::infrastructure::tasks::TaskContext) -> Fut + Send + 'static,
        Fut: Future<Output = InfraResult<crate::backend::infrastructure::tasks::TaskOutput<T>>>
            + Send
            + 'static,
    {
        self.task_runtime.run(spec, task)
    }

    /// 统一自适应任务执行门面（ADR-0017 / Issue #79）。
    pub async fn execute_task<T, F, Fut>(
        &self,
        mut spec: TaskSpec,
        task: F,
    ) -> InfraResult<TaskHandle<T>>
    where
        T: serde::Serialize + Send + 'static,
        F: FnOnce(crate::backend::infrastructure::tasks::TaskContext) -> Fut + Send + 'static,
        Fut: Future<Output = InfraResult<crate::backend::infrastructure::tasks::TaskOutput<T>>>
            + Send
            + 'static,
    {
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
                let output = task(context).await?;
                Ok(TaskHandle::completed(task_id, output.data))
            }
        }
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shutdown.is_started()
    }

    pub fn has_event_dispatcher(&self) -> bool {
        self.dispatcher
            .lock()
            .ok()
            .is_some_and(|slot| slot.is_some())
    }

    pub fn notify_domain_events(&self) {
        if let Ok(slot) = self.dispatcher.lock() {
            if let Some(handle) = slot.as_ref() {
                handle.notify();
            }
        }
    }

    pub async fn start_resident_services(self: &Arc<Self>) {
        let dispatcher = Arc::new(EventDispatcher::with_consumers(
            self.db.pool().clone(),
            self.db_path.clone(),
            Vec::new(),
        ));
        if let Err(error) = dispatcher.initialize().await {
            tracing::warn!(
                action = "app.startup.event_dispatcher",
                error = %error,
                "domain event dispatcher initialization deferred"
            );
            return;
        }
        if let Some(runtime_handle) = self.task_runtime.runtime_handle() {
            let handle = dispatcher.start(&runtime_handle);
            if let Ok(mut slot) = self.dispatcher.lock() {
                *slot = Some(handle);
            }
        }
    }

    pub async fn start_event_dispatcher(
        &self,
        consumers: Vec<Arc<dyn DomainEventConsumer>>,
    ) -> Result<(), InfraError> {
        let existing = self.dispatcher.lock().ok().and_then(|mut slot| slot.take());
        if let Some(mut existing) = existing {
            existing.stop().await;
        }
        let dispatcher = Arc::new(EventDispatcher::with_consumers(
            self.db.pool().clone(),
            self.db_path.clone(),
            consumers,
        ));
        dispatcher.initialize().await?;
        if let Some(runtime_handle) = self.task_runtime.runtime_handle() {
            let handle = dispatcher.start(&runtime_handle);
            if let Ok(mut slot) = self.dispatcher.lock() {
                *slot = Some(handle);
            }
        }
        Ok(())
    }

    /// 温和空闲数据库维护：由调用方传入可选互斥门闸以避免内核反向依赖业务切片。
    pub async fn run_idle_database_maintenance(
        &self,
        busy_gate: Option<&tokio::sync::Mutex<()>>,
    ) -> InfraResult<IdleMaintenanceReport> {
        let Ok(write_pool) = self.db.write_pool() else {
            return Ok(IdleMaintenanceReport {
                skipped_busy: true,
                ..Default::default()
            });
        };
        let _busy_guard = match busy_gate {
            Some(gate) => match gate.try_lock() {
                Ok(guard) => Some(guard),
                Err(_) => {
                    return Ok(IdleMaintenanceReport {
                        skipped_busy: true,
                        ..Default::default()
                    });
                }
            },
            None => None,
        };
        crate::backend::store::run_idle_maintenance_on_write_pool(write_pool)
            .await
            .map_err(InfraError::from)
    }

    pub(super) fn shutdown_state(&self) -> &ShutdownState {
        &self.shutdown
    }

    pub(super) fn shutdown_gate(&self) -> &tokio::sync::Mutex<()> {
        &self.shutdown_gate
    }

    pub(super) fn take_dispatcher(&self) -> Option<EventDispatcherHandle> {
        self.dispatcher.lock().ok().and_then(|mut slot| slot.take())
    }
}
