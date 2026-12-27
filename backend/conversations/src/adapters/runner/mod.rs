/// 会话载荷解析策略版本。
///
/// **仅用于宿主侧结构变更**（Rust 侧解析 / 落库结构演进）；脚本内容的周转由
/// `conversation_sync_cursors.synced_adapter_hash` 承载的「综合内容 Hash」驱动
/// （#204：清单 + 主脚本 + 生效的公共策略脚本），改 JS 不再需要改这里。
///
/// 该值参与增量同步的水位身份判定：`conversation_streams` 上记录的
/// `synced_payload_policy_version` 与它不一致时，该数据源的全部会话水位会被清空，
/// 下一轮同步重新读取并解析存量会话；同时 `conversation_payload_policy_state`
/// 里记录的已应用版本落后时，启动阶段会主动请求一次全量重解析。
///
/// - v10：子代理 Turn 建模（Issue #148）之前的载荷策略。
/// - v11：新增子代理 Turn 树、真实角色与派发提示词，存量会话必须重解析补齐结构。
/// - v16：Prompt Skill 调用联系表（#534/#535/#536）与旧 Codex `codex.skill` 卡片清理/抢救，对齐 JS `PAYLOAD_POLICY_VERSION = 16`。
pub const CONVERSATION_PAYLOAD_POLICY_VERSION: u32 = 16;
pub mod content_digest;
pub mod embedded_js;
pub mod external;
pub mod external_manifest;
pub mod external_parser;
pub mod external_process;
pub mod external_reader;
pub mod external_sanitize;
pub mod external_scaffold;
pub mod io_utils;
pub mod official;
pub mod official_runtime;
pub mod package;
pub mod package_manifest;
pub mod path_normalization;
pub mod readers;
pub mod runtime_probe;
pub mod runtime_requirements;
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
    cleaning_core_content_digest, materialize_cleaning_runtime_scripts_at,
    run_embedded_clean_sessions_at, run_embedded_command_projection,
    run_embedded_command_projection_at, run_embedded_js_driver, run_embedded_reproject,
    run_embedded_reproject_at, EmbeddedJsRequest,
};
pub use external::{
    adapter_from_registration_preview, export_external_adapter_markdown_with_settings,
    list_conversation_adapter_runtime_statuses_with_settings,
    project_external_adapter_command_parts_with_settings, register_external_adapter_with_settings,
    run_external_adapter_read_session, scaffold_external_adapter,
    try_run_external_adapter_with_settings, validate_external_adapter,
    ExternalAdapterProgressListener,
};
#[cfg(any(test, feature = "test-support"))]
pub use external::{register_external_adapter, try_run_external_adapter};
#[allow(unused_imports)]
pub use official::{
    discover_managed_conversation_adapters, discover_managed_conversation_adapters_at,
};
#[allow(unused_imports)]
pub use official_runtime::{
    common_runtime_dir, ensure_common_runtime_scripts, ensure_common_runtime_scripts_at,
    ensure_reproject_runner_scripts, ensure_shell_command_projector,
    ensure_shell_command_projector_at, materialize_common_runtime_scripts_at,
    payload_policy_submodule_files, run_reproject_runner, COMMON_RUNTIME_DIR_NAME,
    COMMON_RUNTIME_FILES, PAYLOAD_POLICY_DIR_NAME,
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
    read_source_sessions_incrementally_with_adapter_with_settings,
    read_source_sessions_with_adapter_with_settings, read_source_sessions_with_control,
    read_source_sessions_with_progress_listener, ConversationSourceReadResult,
};
#[allow(unused_imports)]
pub use types::{
    ConversationAdapterManifest, ConversationAdapterPluginKind, ConversationAdapterRuntimeKind,
    ConversationAdapterRuntimeStatus, ConversationCommandProjection,
    ConversationCommandProjectionParams, ConversationCommandProjectionPart,
    ConversationSessionDescriptor, ExternalAdapterProgress, ExternalAdapterRegisterParams,
    ExternalAdapterRunResult, ExternalAdapterScaffoldParams, ExternalAdapterScaffoldResult,
    ExternalAdapterTryRunParams, ExternalAdapterValidateParams, ExternalAdapterValidationResult,
};
