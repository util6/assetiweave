use crate::backend::application::system::TaskView;
use crate::backend::application::web_bridge::{
    BridgeAuthError, IngestRequest, IngestResponse, PairRequest, PairResponse, PollRequest,
    PollResponse, SyncConfig, TaskResultRequest, TaskResultResponse, WebBridgePairingCodeView,
    WebBridgeStatusView, WebCompanionInstanceView, WebCompanionSyncParams, WebCompanionSyncResult,
};
use crate::backend::application::{AppResult, AppService};
use crate::backend::infrastructure::tasks::TaskHandle;
use crate::backend::store::WebCompanionPairing;

impl AppService {
    pub fn local_web_bridge_server_id(&self) -> String {
        self.web_bridge.local_web_bridge_server_id()
    }

    pub async fn local_web_bridge_status(&self) -> AppResult<WebBridgeStatusView> {
        self.web_bridge.local_web_bridge_status().await
    }

    pub fn generate_local_web_bridge_pairing_code(&self) -> WebBridgePairingCodeView {
        self.web_bridge.generate_local_web_bridge_pairing_code()
    }

    pub async fn list_web_companion_instances(&self) -> AppResult<Vec<WebCompanionInstanceView>> {
        self.web_bridge.list_web_companion_instances().await
    }

    pub async fn revoke_web_companion_instance(&self, instance_id: &str) -> AppResult<bool> {
        self.web_bridge
            .revoke_web_companion_instance(instance_id)
            .await
    }

    pub async fn pair_web_companion(
        &self,
        request: &PairRequest,
        origin: &str,
    ) -> Result<PairResponse, BridgeAuthError> {
        self.web_bridge.pair_web_companion(request, origin).await
    }

    pub async fn authenticate_web_companion(
        &self,
        token: Option<&str>,
        origin: Option<&str>,
    ) -> Result<WebCompanionPairing, BridgeAuthError> {
        self.web_bridge
            .authenticate_web_companion(token, origin)
            .await
    }

    pub async fn has_online_web_companion(&self) -> AppResult<bool> {
        self.web_bridge.has_online_web_companion().await
    }

    pub async fn web_companion_sync_config(&self) -> AppResult<SyncConfig> {
        self.web_bridge.web_companion_sync_config().await
    }

    pub async fn web_companion_sync_config_for_sites(
        &self,
        supported_sites: Option<&[String]>,
    ) -> AppResult<SyncConfig> {
        self.web_bridge
            .web_companion_sync_config_for_sites(supported_sites)
            .await
    }

    pub async fn poll_web_companion(
        &self,
        request: &PollRequest,
    ) -> AppResult<Option<PollResponse>> {
        self.web_bridge.poll_web_companion(request).await
    }

    pub async fn ingest_web_companion_sessions(
        &self,
        request: &IngestRequest,
    ) -> AppResult<IngestResponse> {
        self.web_bridge.ingest_web_companion_sessions(request).await
    }

    pub fn settle_web_companion_task(
        &self,
        task_id: &str,
        request: TaskResultRequest,
    ) -> AppResult<TaskResultResponse> {
        self.web_bridge.settle_web_companion_task(task_id, request)
    }

    pub fn start_web_companion_sync_task_view(
        &self,
        params: WebCompanionSyncParams,
    ) -> AppResult<TaskView> {
        self.web_bridge.start_web_companion_sync_task_view(params)
    }

    pub fn start_web_companion_sync_task(
        &self,
        params: WebCompanionSyncParams,
    ) -> AppResult<TaskHandle<WebCompanionSyncResult>> {
        self.web_bridge.start_web_companion_sync_task(params)
    }

    pub async fn set_local_web_bridge_port(&self, port: u16) -> AppResult<WebBridgeStatusView> {
        self.web_bridge.set_local_web_bridge_port(port).await
    }
}
