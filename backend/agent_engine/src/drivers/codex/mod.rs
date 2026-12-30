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

pub use driver::CodexDriver;
pub use home::{materialize_codex_shadow_home, resolve_codex_home_layout, CodexHomeMode};
