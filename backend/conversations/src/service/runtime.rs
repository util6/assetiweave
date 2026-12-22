use crate::domain::{ConversationAdapter, ConversationSearchResult};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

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

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
