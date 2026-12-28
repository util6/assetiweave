pub mod adapter_bootstrap;
pub mod adapter_catalog;
pub mod adapter_catalog_fetch;
pub mod adapter_catalog_registry;
pub mod adapter_path;
#[allow(clippy::module_inception)]
pub mod adapters;
pub mod conversation_adapter_install_pipeline;
pub mod conversation_adapter_installer;
pub mod conversation_adapter_installer_fetch;
pub mod conversation_adapters;
pub mod conversation_plugin_enablement;
pub mod conversation_script_catalog;
pub mod extension_catalog_releases;
pub mod legacy_plugin_ids;
pub mod package_releases;
pub mod packages;
pub mod runner;
