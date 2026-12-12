//! Strict generic ACP driver.
//!
//! [`GenericAcpDriver`] serves any ACP-compliant agent — resolved from the curated ACP registry or
//! a user-provided local command — without a single vendor-specific branch.

pub mod config;
pub mod driver;
pub mod registry;
pub mod session;

pub use config::{
    parse_instance_config, parse_instance_config_for, resolve_launch, GenericAcpConfig,
};
pub use driver::{generic_capabilities, DriverEnvironmentPolicy, GenericAcpDriver};
pub use registry::{
    platform_key, AcpBinary, AcpDistribution, AcpPackage, AcpRegistry, AcpRegistryAgent, LaunchSpec,
};
pub use session::GenericAcpSession;
