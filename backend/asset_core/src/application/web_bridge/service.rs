use crate::backend::application::accounts::AccountsService;
use crate::backend::application::conversations::ConversationsService;
use crate::backend::infrastructure::runtime::{KernelRuntime, WebBridgeRuntime};
use std::sync::Arc;

#[derive(Clone)]
pub struct WebBridgeService {
    pub(crate) kernel: Arc<KernelRuntime>,
    pub(crate) web_bridge: Arc<WebBridgeRuntime>,
    pub(crate) accounts: AccountsService,
    pub(crate) conversations: ConversationsService,
}

impl WebBridgeService {
    pub fn new(
        kernel: Arc<KernelRuntime>,
        web_bridge: Arc<WebBridgeRuntime>,
        accounts: AccountsService,
        conversations: ConversationsService,
    ) -> Self {
        Self {
            kernel,
            web_bridge,
            accounts,
            conversations,
        }
    }
}
