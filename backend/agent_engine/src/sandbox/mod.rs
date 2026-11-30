//! Sandboxed instance environments.

pub mod environment;
pub mod layout;

pub use environment::{build_child_environment, is_safe_inherited, is_sensitive_name};
pub use layout::{plan_layout, SandboxPlan};
