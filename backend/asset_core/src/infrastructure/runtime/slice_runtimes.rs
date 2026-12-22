use super::session_streams::SessionStreamRegistry;
use crate::backend::{
    domain::conversations::ConversationSearchResult, domain::ConversationAdapter,
    infrastructure::extensions::RegistrySnapshot, infrastructure::target_catalog::TargetCatalog,
    infrastructure::web_bridge::WebBridgeState,
};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    sync::{Arc, Mutex},
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub(super) const CONVERSATION_SEARCH_CACHE_LIMIT: usize = 4;

#[derive(Default)]
pub(super) struct ConversationSearchResultCache {
    pub(super) entries: VecDeque<(String, ConversationSearchResult)>,
}

impl ConversationSearchResultCache {
    pub(super) fn insert(&mut self, task_id: String, result: ConversationSearchResult) {
        self.entries.retain(|(id, _)| id != &task_id);
        if self.entries.len() >= CONVERSATION_SEARCH_CACHE_LIMIT {
            self.entries.pop_front();
        }
        self.entries.push_back((task_id, result));
    }

    pub(super) fn get(&self, task_id: &str) -> Option<ConversationSearchResult> {
        self.entries
            .iter()
            .rev()
            .find(|(id, _)| id == task_id)
            .map(|(_, result)| result.clone())
    }
}

/// Conversations 业务切片运行态容器。
pub struct ConversationsRuntime {
    import_gate: Arc<tokio::sync::Mutex<()>>,
    builtin_adapters: Arc<Vec<ConversationAdapter>>,
    search_results: Mutex<ConversationSearchResultCache>,
}

impl ConversationsRuntime {
    pub fn new(builtin_adapters: Vec<ConversationAdapter>) -> Arc<Self> {
        Arc::new(Self {
            import_gate: Arc::new(tokio::sync::Mutex::new(())),
            builtin_adapters: Arc::new(builtin_adapters),
            search_results: Mutex::new(ConversationSearchResultCache::default()),
        })
    }

    pub fn import_gate(&self) -> &tokio::sync::Mutex<()> {
        &self.import_gate
    }

    pub fn import_gate_arc(&self) -> Arc<tokio::sync::Mutex<()>> {
        Arc::clone(&self.import_gate)
    }

    pub fn builtin_adapters(&self) -> Arc<Vec<ConversationAdapter>> {
        Arc::clone(&self.builtin_adapters)
    }

    pub fn store_search_result(
        &self,
        task_id: impl Into<String>,
        result: ConversationSearchResult,
    ) {
        if let Ok(mut cache) = self.search_results.lock() {
            cache.insert(task_id.into(), result);
        }
    }

    pub fn get_search_result(&self, task_id: &str) -> Option<ConversationSearchResult> {
        self.search_results
            .lock()
            .ok()
            .and_then(|cache| cache.get(task_id))
    }
}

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

    pub(super) async fn stop_session_coordinator_until(&self, deadline: Instant) -> bool {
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

    pub(super) fn mark_coordinator_timed_out(&self) {
        self.coordinator_timed_out.store(true, Ordering::Release);
    }

    pub(super) fn coordinator_timed_out(&self) -> bool {
        self.coordinator_timed_out.load(Ordering::Acquire)
    }
}

/// Skills 业务切片运行态容器。
pub struct SkillsRuntime {
    target_catalog_dir: PathBuf,
    target_catalog: RegistrySnapshot<TargetCatalog>,
}

impl SkillsRuntime {
    pub fn new(target_catalog_dir: PathBuf, target_catalog: TargetCatalog) -> Arc<Self> {
        Arc::new(Self {
            target_catalog_dir,
            target_catalog: RegistrySnapshot::new(target_catalog),
        })
    }

    pub fn target_catalog(&self) -> Arc<TargetCatalog> {
        self.target_catalog.load()
    }

    pub fn target_catalog_dir(&self) -> &Path {
        &self.target_catalog_dir
    }

    pub fn publish_target_catalog(&self, catalog: TargetCatalog) -> Arc<TargetCatalog> {
        self.target_catalog.replace(catalog);
        self.target_catalog.load()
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
