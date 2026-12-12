//! 本地网页桥接（`LocalWebBridge`）的进程内状态底座（#410）。
//!
//! 分层约定：
//!   * 本模块（Infrastructure）只放**纯运行态**容器与无业务依赖的纯函数
//!     （配对码、令牌、Origin 校验、任务队列、监听器状态）；
//!   * HTTP 路由与 `AppService` 编排在 `application/web_bridge/`——
//!     Infrastructure 绝不反向依赖 Application。

mod origin;
mod pairing_code;
mod state;
mod token;

pub use origin::is_valid_extension_origin;
pub use pairing_code::{PairingCodeError, PairingCodeSlot, PAIRING_CODE_TTL};
pub use state::{
    BridgeListenerStatus, CompanionSiteReport, CompanionSyncTask, CompanionTaskSettlement,
    CompanionTaskSettlementStatus, WebBridgeState,
};
pub use token::{generate_bearer_token, sha256_hex};
