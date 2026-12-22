//! 本地网页桥接（`LocalWebBridge`）的 Application 编排层（#410）。
//!
//! 所有 `/v1/*` 路由 100% 经 `WebBridgeService` 收口；Infrastructure 侧的
//! `infrastructure/web_bridge` 只提供无业务依赖的运行态容器。

pub mod accounts;
pub mod ingest;
pub mod pairing;
pub mod poll;
pub mod protocol;
pub mod server;
pub mod service;
pub mod sync_task;

pub use pairing::{
    BridgeAuthError, WebBridgePairingCodeView, WebBridgeStatusView, WebCompanionInstanceView,
};
pub use protocol::{
    HelloRequest, HelloResponse, IngestRequest, IngestResponse, PairRequest, PairResponse,
    PollRequest, PollResponse, SyncConfig, TaskResultRequest, TaskResultResponse,
};
pub use server::{
    build_router, configured_bridge_port, start_local_web_bridge, start_local_web_bridge_on_port,
    DEFAULT_BRIDGE_PORT,
};
pub use service::WebBridgeService;
pub use sync_task::{WebCompanionSyncParams, WebCompanionSyncResult};
