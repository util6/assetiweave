//! First-party Claude Code native driver.
//!
//! Provides per-instance `CLAUDE_CONFIG_DIR` isolation, stream-json process runtime, normalized
//! events, model resolution helpers and usage-limit reader.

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
pub use home::{materialize_claude_overlay, resolve_claude_home};
pub use options::ClaudeLaunchOptions;
