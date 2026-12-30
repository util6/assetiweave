//! Domain-neutral external account import.

mod adapter;
mod adapters;
mod claude_api_key;
pub(crate) mod identity;
mod matching;
mod materialize;
mod service;
mod types;

pub use adapter::{
    AccountImportAdapter, AccountImportAdapterDescriptor, AccountImportCapabilities,
    AccountImportRegistry, AccountImportRoot, ExternalQuotaObservation, ExternalTotpEntry,
};
pub use adapters::default_registry;
pub(crate) use claude_api_key::plan as claude_api_key_plan;
pub use identity::{format_import_source, parse_import_source, ParsedImportSource};
pub(crate) use matching::{find_matching_existing, native_home_anchor, overlay_anchor};
pub(in crate::account_import) use matching::{
    is_safe_identifier, normalize_auth_mode, sanitize_instance_id,
};
pub(crate) use materialize::{
    ensure_materializable, materialize_native_credential, write_private_file,
};
pub use service::AccountImportService;
pub use types::{
    AccountImportDiscovery, AccountImportFailure, AccountImportItemStatus, AccountImportPreview,
    AccountImportPreviewItem, AccountImportReport, AccountImportSourceKind,
    AccountImportUnreadable, ExternalAccountCandidate,
};

#[cfg(test)]
#[path = "account_import_tests.rs"]
mod tests;
