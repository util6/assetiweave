#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Stateless protocol driver, ACP transport, and sandbox engine (ADR-0029).
//!
//! All internal modules stay private; external callers consume only the curated
//! root re-exports declared below.

// These internal driver/protocol modules retain unit-tested and staged contract
// APIs; keep `dead_code` scoped here (never crate-wide) so `process_exec` stays strict.
#[allow(dead_code)]
mod acp;
#[allow(dead_code)]
mod drivers;
#[allow(dead_code)]
mod primitives;
mod process_exec;
#[allow(dead_code)]
mod sandbox;

pub use drivers::antigravity::materialize_antigravity_overlay;
pub use drivers::builtin::builtin_provider_adapters;
pub use drivers::claude::{materialize_claude_overlay, resolve_claude_home};
pub use drivers::codebuddy::home::{materialize_codebuddy_overlay, resolve_codebuddy_home_layout};
pub use drivers::codex::{materialize_codex_shadow_home, resolve_codex_home_layout, CodexHomeMode};
pub use drivers::direct_http::DirectHttpDriver;
