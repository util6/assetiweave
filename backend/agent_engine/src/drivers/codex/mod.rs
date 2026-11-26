//! First-party Codex App Server native driver.
//!
//! Provides the Shadow Home multi-account layout, JSON-RPC session runtime, normalized event
//! stream, model discovery and usage-limit reader for Codex.

mod driver;
pub mod events;
pub mod home;
pub mod protocol;
mod session;
pub mod usage;

pub use driver::{fallback_models, resolved_model, CodexDriver};
pub use events::{CodexEventMapper, CodexPendingRequest, CodexServerRequest};
pub use home::{
    codex_home_launch_args, expand_portable_path, materialize_codex_shadow_home,
    resolve_codex_home_layout, CodexHomeError, CodexHomeLayout, CodexHomeMode,
};
pub use protocol::{CodexIncoming, CodexProtocol};
pub use session::CodexSession;
pub use usage::{
    classify_codex_turn_error, codex_usage_limits, pooled_weekly_used_percent,
    CodexRateLimitWindow, CodexRateLimits, CodexTokenUsage, CodexTurnUsageAccumulator,
};
