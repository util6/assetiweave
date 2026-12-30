//! First-party Antigravity ACP flavor driver.
//!
//! Owns per-instance SHA-256 isolation, profile and credential lifecycle, managed runtime leases,
//! OAuth sign-in, subagent observation, quota classification, and the live session adapter. The
//! module is database-free and depends only on `agent_contracts` plus a thin ACP transport seam.

pub mod acp_flavor;
pub mod auth;
pub mod auth_url;
pub mod config;
pub mod driver;
pub mod ephemeral_sandbox;
pub mod installation;
pub mod live;
pub mod overlay;
pub mod platform;
pub mod profile;
pub mod projection;
pub mod session;
pub mod spawn;
pub mod storage;
pub mod subagent;
pub mod usage;
pub mod usage_limit;

pub use self::{
    driver::AntigravityDriver, installation::AntigravityInstallation, live::AgyAcpTransportFactory,
    overlay::materialize_antigravity_overlay, platform::AntigravityPlatform,
};
