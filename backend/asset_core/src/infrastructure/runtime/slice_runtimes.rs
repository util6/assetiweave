use super::session_streams::SessionStreamRegistry;
use crate::backend::infrastructure::web_bridge::WebBridgeState;
use std::sync::Arc;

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
