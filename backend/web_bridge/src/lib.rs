#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Local loopback web bridge vertical slice (ADR-0029 / T13).
//!
//! Flat default-private modules with curated explicit re-exports only; no
//! root-level wildcard re-export is allowed. This crate is the sole consumer
//! of `axum` and `base64`: it owns the `127.0.0.1` `/v1/*` router, companion
//! pairing/authentication, long-poll scheduling and the single-transaction
//! companion ingest orchestration (`web_companion_pairings` table included).
//!
//! The `axum` router state is always `Arc<WebBridgeService>`; this crate never
//! references `AppRuntime`, `AppHost` or `AppService`.

mod accounts;
mod ingest;
mod origin;
mod pairing;
mod pairing_code;
mod poll;
mod protocol;
mod server;
mod service;
mod state;
mod store;
mod sync_task;
mod token;

#[cfg(test)]
mod test_support;

pub use origin::is_valid_extension_origin;
pub use pairing::{
    BridgeAuthError, WebBridgePairingCodeView, WebBridgeStatusView, WebCompanionInstanceView,
    COMPANION_ONLINE_WINDOW_SECONDS,
};
pub use pairing_code::{PairingCodeError, PairingCodeSlot, PAIRING_CODE_TTL};
pub use poll::POLL_WAIT_TIMEOUT;
pub use protocol::{
    CursorRef, DisabledAccountRef, DiscoveredAccount, HelloRequest, HelloResponse, IngestAccount,
    IngestRequest, IngestResponse, PairRequest, PairResponse, PollRequest, PollResponse,
    SyncConfig, TaskResultRequest, TaskResultResponse, BRIDGE_PROTOCOL_VERSION,
    BRIDGE_SERVER_VERSION,
};
pub use server::{
    build_router, configured_bridge_port, start_local_web_bridge, start_local_web_bridge_on_port,
    DEFAULT_BRIDGE_PORT,
};
pub use service::WebBridgeService;
pub use state::{
    BridgeListenerStatus, CompanionSiteReport, CompanionSyncTask, CompanionTaskSettlement,
    CompanionTaskSettlementStatus, WebBridgeRuntime, WebBridgeState,
};
pub use store::{
    delete_web_companion_pairing_sqlx, find_web_companion_pairing_by_token_sha256_sqlx,
    insert_web_companion_pairing_sqlx, list_web_companion_pairings_sqlx,
    touch_web_companion_pairing_sqlx, WebCompanionPairing,
};
pub use sync_task::{WebCompanionSyncOutcome, WebCompanionSyncParams, WebCompanionSyncResult};
pub use token::{generate_bearer_token, sha256_hex};
