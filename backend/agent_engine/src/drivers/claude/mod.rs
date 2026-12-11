//! First-party Claude Code native driver.
//!
//! Provides per-instance `CLAUDE_CONFIG_DIR` isolation, stream-json process runtime, normalized
//! events, static model catalog and usage-limit reader.

mod driver;
pub mod events;
pub mod home;
pub mod models;
pub mod options;
pub mod protocol;
mod session;
pub mod task_output;
pub mod usage;

pub use driver::ClaudeDriver;
pub use events::{ClaudeEventMapper, ClaudePendingRequest, ClaudeServerRequest};
pub use home::{
    claude_auth_hint, claude_environment, claude_launch_args, expand_portable_path,
    materialize_claude_overlay, resolve_claude_home, ClaudeAuthHint, ClaudeHomeError,
    ClaudeHomeLayout, ClaudeHomeMode, ClaudeRoutePreset,
};
pub use models::{default_models, models_for_instance, resolve_model_id, with_default};
pub use options::{
    compact_args, compact_env, compact_settings, ClaudeCompactSettings, ClaudeLaunchOptions,
    CompactIdleStrategy, AUTO_COMPACT_MAX, AUTO_COMPACT_MIN,
};
pub use protocol::{ClaudeIncoming, ClaudeProtocol};
pub use session::ClaudeSession;
pub use task_output::{locate_task_output, read_task_output_delta, task_output_root};
pub use usage::{
    classify_claude_usage_limit, turn_usage_from_result, usage_snapshot_from_control,
    usage_snapshot_from_rate_limit,
};
