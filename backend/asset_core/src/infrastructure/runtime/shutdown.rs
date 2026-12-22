use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::app_runtime::AppHost;
use crate::backend::infrastructure::events::EventDispatcherShutdownReport;

#[derive(Debug, Default)]
pub struct ShutdownState {
    accepting: AtomicBool,
    shutdown_started: AtomicBool,
    finished_report: std::sync::Mutex<Option<ShutdownReport>>,
}

impl ShutdownState {
    pub fn new() -> Self {
        Self {
            accepting: AtomicBool::new(true),
            shutdown_started: AtomicBool::new(false),
            finished_report: std::sync::Mutex::new(None),
        }
    }

    pub fn begin(&self) -> bool {
        self.accepting.store(false, Ordering::Release);
        !self.shutdown_started.swap(true, Ordering::AcqRel)
    }

    pub fn is_started(&self) -> bool {
        self.shutdown_started.load(Ordering::Acquire)
    }

    pub fn get_finished_report(&self) -> Option<ShutdownReport> {
        self.finished_report
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }

    pub fn set_finished_report(&self, report: ShutdownReport) {
        if let Ok(mut guard) = self.finished_report.lock() {
            *guard = Some(report);
        }
    }
}

#[derive(Debug, Clone)]
pub struct ShutdownReport {
    pub unfinished_task_ids: Vec<String>,
    pub dispatcher_drained: bool,
    pub dispatcher_remaining_events: usize,
    pub dispatcher_timed_out: bool,
    pub unfinished_stages: Vec<String>,
}

impl Default for ShutdownReport {
    fn default() -> Self {
        Self {
            unfinished_task_ids: Vec::new(),
            dispatcher_drained: true,
            dispatcher_remaining_events: 0,
            dispatcher_timed_out: false,
            unfinished_stages: Vec::new(),
        }
    }
}

impl ShutdownReport {
    pub fn is_clean(&self) -> bool {
        self.unfinished_task_ids.is_empty()
            && self.dispatcher_drained
            && self.dispatcher_remaining_events == 0
            && !self.dispatcher_timed_out
            && self.unfinished_stages.is_empty()
    }
}

impl AppHost {
    /// Stop accepting work and wait for resident tasks before close-time
    /// persistence runs. The final dispatcher/database shutdown remains in
    /// `shutdown_with_grace` so callers can persist through this same runtime.
    #[allow(dead_code)]
    pub async fn stop_tasks_with_grace(&self, grace: Duration) -> Vec<String> {
        self.stop_tasks_until(Instant::now() + grace).await
    }

    pub async fn stop_tasks_until(&self, deadline: Instant) -> Vec<String> {
        let clean = self.memory().stop_session_coordinator_until(deadline).await;
        if !clean {
            self.memory().mark_coordinator_timed_out();
        }
        self.kernel().task_runtime().stop_accepting();
        self.kernel()
            .task_runtime()
            .shutdown_until(deadline)
            .await
            .unfinished_task_ids
    }

    pub fn register_session_memory_coordinator(
        &self,
        cancellation: CancellationToken,
        join: tokio::task::JoinHandle<()>,
    ) {
        self.memory()
            .register_session_coordinator(cancellation, join);
    }

    pub async fn shutdown_until(&self, deadline: Instant) -> ShutdownReport {
        let _gate = self.kernel().shutdown_gate().lock().await;
        let shutdown = self.kernel().shutdown_state();
        if let Some(report) = shutdown.get_finished_report() {
            return report;
        }

        shutdown.begin();
        self.kernel().task_runtime().stop_accepting();

        // 1. web_bridge listener shutdown
        self.web_bridge().state().set_resident_active(false);
        if let Some(shutdown_tx) = self.web_bridge().state().replace_listener_shutdown(None) {
            let _ = shutdown_tx.send(());
        }

        let mut unfinished_stages = Vec::new();

        // 2. Session memory coordinator
        let coordinator_clean = self.memory().stop_session_coordinator_until(deadline).await;
        if !coordinator_clean || self.memory().coordinator_timed_out() {
            unfinished_stages.push("session_memory_coordinator".to_string());
        }

        // 3. Task runtime: cancels active tasks and awaits tracked tasks until deadline
        let task_report = self.kernel().task_runtime().shutdown_until(deadline).await;
        if !task_report.unfinished_task_ids.is_empty() {
            unfinished_stages.push("tasks".to_string());
        }

        // 4. Dispatcher: drain domain events until deadline
        let mut dispatcher_handle = self.kernel().take_dispatcher();
        let dispatcher_report = match dispatcher_handle.as_mut() {
            Some(handle) => handle.stop_until(deadline).await,
            None => EventDispatcherShutdownReport::default(),
        };
        if dispatcher_report.timed_out || !dispatcher_report.drained {
            unfinished_stages.push("dispatcher".to_string());
        }

        // 5. Session streams
        self.agents().session_streams().clear();

        // 6. Database pool: close bounded by remaining deadline
        let pool = self.kernel().pool().clone();
        let remaining = deadline.saturating_duration_since(Instant::now());
        if tokio::time::timeout(remaining, pool.close()).await.is_err() {
            unfinished_stages.push("database_pool".to_string());
        }

        let report = ShutdownReport {
            unfinished_task_ids: task_report.unfinished_task_ids,
            dispatcher_drained: dispatcher_report.drained,
            dispatcher_remaining_events: dispatcher_report.remaining_events,
            dispatcher_timed_out: dispatcher_report.timed_out,
            unfinished_stages,
        };

        self.kernel()
            .shutdown_state()
            .set_finished_report(report.clone());
        report
    }

    pub async fn shutdown_with_grace(&self, grace: Duration) -> ShutdownReport {
        self.shutdown_until(Instant::now() + grace).await
    }
}
