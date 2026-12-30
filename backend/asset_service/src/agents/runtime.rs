use super::session_streams::SessionStreamRegistry;
use std::sync::Arc;

/// Agents 业务切片运行态容器（ADR-0029 补救迁入组合根）。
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
