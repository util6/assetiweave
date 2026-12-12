//! Sandboxed instance environments.

pub mod environment;
pub mod layout;
pub mod scratch;

pub use environment::{build_child_environment, is_safe_inherited, is_sensitive_name};
pub use layout::{plan_layout, sandbox_layout_for, SandboxLayout, SandboxPlan};
pub use scratch::{app_cache_root, ProbeScratchDir};
