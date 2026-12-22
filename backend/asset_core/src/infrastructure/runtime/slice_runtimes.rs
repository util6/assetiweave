use super::session_streams::SessionStreamRegistry;
use crate::backend::infrastructure::web_bridge::WebBridgeState;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub(super) struct SessionMemoryCoordinatorHandle {
    pub(super) cancellation: CancellationToken,
    pub(super) join: Option<tokio::task::JoinHandle<()>>,
}

impl SessionMemoryCoordinatorHandle {
    pub(super) async fn stop_until(&mut self, deadline: Instant) -> bool {
        self.cancellation.cancel();
        if let Some(join) = self.join.as_mut() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match tokio::time::timeout(remaining, &mut *join).await {
                Ok(res) => {
                    let _ = res;
                    true
                }
                Err(_) => {
                    join.abort();
                    false
                }
            }
        } else {
            true
        }
    }
}

/// Memory 业务切片运行态容器。
pub struct MemoryRuntime {
    session_coordinator: Mutex<Option<SessionMemoryCoordinatorHandle>>,
    coordinator_timed_out: AtomicBool,
}

impl MemoryRuntime {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            session_coordinator: Mutex::new(None),
            coordinator_timed_out: AtomicBool::new(false),
        })
    }

    pub fn register_session_coordinator(
        &self,
        cancellation: CancellationToken,
        join: tokio::task::JoinHandle<()>,
    ) {
        if let Ok(mut slot) = self.session_coordinator.lock() {
            *slot = Some(SessionMemoryCoordinatorHandle {
                cancellation,
                join: Some(join),
            });
        }
    }

    pub async fn stop_session_coordinator_until(&self, deadline: Instant) -> bool {
        let handle = self
            .session_coordinator
            .lock()
            .ok()
            .and_then(|mut slot| slot.take());
        if let Some(mut handle) = handle {
            handle.stop_until(deadline).await
        } else {
            true
        }
    }

    pub fn mark_coordinator_timed_out(&self) {
        self.coordinator_timed_out.store(true, Ordering::Release);
    }

    pub fn coordinator_timed_out(&self) -> bool {
        self.coordinator_timed_out.load(Ordering::Acquire)
    }
}

/// Web Bridge 业务切片运行态容器。
pub struct WebBridgeRuntime {
    state: Arc<WebBridgeState>,
}

impl WebBridgeRuntime {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Arc::new(WebBridgeState::new()),
        })
    }

    pub fn state(&self) -> Arc<WebBridgeState> {
        Arc::clone(&self.state)
    }
}

/// Agents 业务切片运行态容器。
pub struct AgentsRuntime {
    session_streams: SessionStreamRegistry,
}

impl AgentsRuntime {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            session_streams: SessionStreamRegistry::default(),
        })
    }

    pub fn session_streams(&self) -> &SessionStreamRegistry {
        &self.session_streams
    }
}
