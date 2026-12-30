//! Strict generic ACP driver.
//!
//! [`GenericAcpDriver`] serves any ACP-compliant agent — resolved from the curated ACP registry or
//! a user-provided local command — without a single vendor-specific branch.

pub mod config;
pub mod driver;
pub mod registry;
pub mod session;

#[cfg(test)]
pub use driver::generic_capabilities;
pub use driver::GenericAcpDriver;
