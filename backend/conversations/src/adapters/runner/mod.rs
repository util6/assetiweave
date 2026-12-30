pub mod content_digest;
pub mod embedded_js;
pub mod external;
pub mod external_manifest;
pub mod external_parser;
pub mod external_reader;
pub mod external_sanitize;
pub mod external_scaffold;
pub mod io_utils;
pub mod official;
pub mod package;
pub mod package_manifest;
pub mod path_normalization;
pub mod readers;
#[cfg(any(test, feature = "test-support"))]
pub mod test_fixtures;
#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
pub mod types;

pub use content_digest::adapter_runtime_content_hash;
pub use embedded_js::self_test::{
    run_embedded_js_self_test, AdapterSelfTestDiagnostic, AdapterSelfTestParams,
    AdapterSelfTestReport, ALLOWED_ICON_HINTS,
};
pub use embedded_js::wrapper_orchestrator::{
    discover_active_wrappers_for_driver, ensure_not_wrapper_stream_id, run_wrapped_embedded_js,
    ActiveWrapperPackage, AttributedSession, WrappedDriverRequest, WrappedRunResult,
};
pub use embedded_js::{
    cleaning_core_content_digest, cleaning_runtime_dir, ensure_cleaning_runtime_scripts,
    materialize_cleaning_runtime_scripts_at, run_embedded_clean_sessions_at,
    run_embedded_command_projection, run_embedded_command_projection_at, run_embedded_js_driver,
    run_embedded_reproject, run_embedded_reproject_at, EmbeddedJsRequest,
    CLEANING_RUNTIME_DIR_NAME,
};
pub use external::{
    adapter_from_registration_preview, export_external_adapter_markdown_with_settings,
    list_conversation_adapter_runtime_statuses_with_settings,
    project_external_adapter_command_parts_with_settings, register_external_adapter_with_settings,
    run_external_adapter_read_session_with_shared_root, scaffold_external_adapter,
    try_run_external_adapter_with_shared_root, validate_external_adapter,
    ExternalAdapterProgressListener,
};
#[cfg(any(test, feature = "test-support"))]
pub use external::{register_external_adapter, try_run_external_adapter};
#[allow(unused_imports)]
pub use official::{
    discover_managed_conversation_adapters, discover_managed_conversation_adapters_at,
};
#[allow(unused_imports)]
pub use package::{
    hash_conversation_adapter_package_dir, validate_conversation_adapter_package_dir,
    ConversationAdapterPackageInstallSource, ConversationAdapterPackageInstallSourceKind,
    ConversationAdapterPackageInstallSpec, ConversationAdapterPackageManifest,
    ConversationAdapterPackageRuntimeProtocol, ConversationAdapterPackageSystem,
    ConversationAdapterPackageValidationResult,
};
#[allow(unused_imports)]
pub use package_manifest::{
    is_ignored_package_file, relative_package_path_text, snapshot_conversation_adapter_package,
    PackageFileEntry, PackageFileManifest, PackageSnapshot, IGNORED_PACKAGE_FILE_NAMES,
    PACKAGE_MANIFEST_FILE_NAME,
};
#[cfg(any(test, feature = "test-support"))]
pub use readers::{
    read_source_sessions_incrementally_with_adapter, read_source_sessions_with_adapter,
};
#[allow(unused_imports)]
pub use readers::{
    read_source_sessions_incrementally_with_adapter_with_settings, read_source_sessions_streaming,
    read_source_sessions_streaming_with_shared_root,
    read_source_sessions_with_adapter_with_settings, read_source_sessions_with_control,
    read_source_sessions_with_progress_listener, ConversationSourceReadResult,
    ConversationSourceReadSummary,
};
#[allow(unused_imports)]
pub use types::{
    ConversationAdapterManifest, ConversationAdapterPluginKind, ConversationAdapterRuntimeKind,
    ConversationAdapterRuntimeStatus, ConversationCommandProjection,
    ConversationCommandProjectionParams, ConversationCommandProjectionPart,
    ConversationSessionDescriptor, ExternalAdapterProgress, ExternalAdapterRegisterParams,
    ExternalAdapterRunResult, ExternalAdapterScaffoldParams, ExternalAdapterScaffoldResult,
    ExternalAdapterTryRunParams, ExternalAdapterValidateParams, ExternalAdapterValidationResult,
    CONVERSATION_PAYLOAD_POLICY_VERSION,
};
