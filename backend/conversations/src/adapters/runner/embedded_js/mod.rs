mod cleaning_exec;
pub mod cleaning_runtime;
mod host_fs;
mod host_proto;
mod host_sqlite;
mod host_util;
pub mod read_roots;
mod request;
mod runtime;
mod sandbox_loader;
pub mod self_test;
pub mod sync_session;
mod value_bridge;
pub mod wrapper_orchestrator;
pub mod wrappers_runtime;

#[cfg(test)]
#[path = "embedded_js_tests.rs"]
mod tests;

pub(in crate::adapters::runner::embedded_js) use cleaning_exec::{
    chain_cleaning_pipeline, maybe_append_descriptor_policy_fingerprints,
};
pub use cleaning_exec::{
    run_embedded_clean_sessions_at, run_embedded_command_projection,
    run_embedded_command_projection_at, run_embedded_reproject, run_embedded_reproject_at,
};
#[allow(unused_imports)]
pub use cleaning_runtime::{
    bundled_cleaning_core_content_digest, cleaning_core_content_digest, cleaning_runtime_dir,
    compute_tree_sha256_digest, ensure_cleaning_runtime_scripts,
    materialize_cleaning_runtime_scripts_at, CLEANING_PIPELINE_ENTRY, CLEANING_PROJECTOR_ENTRY,
    CLEANING_REPROJECT_ENTRY, CLEANING_RUNTIME_DIR_NAME,
};
pub(in crate::adapters::runner::embedded_js) use request::{
    canonicalize_roots, load_driver_protocol_profile, resolve_cleaning_root,
    resolve_cleaning_root_for_driver, CLEANING_CONTINUATION_POLICY_REL,
};
pub use request::{
    EmbeddedJsRequest, DEFAULT_CLEANING_TIMEOUT, DEFAULT_MAX_STACK_SIZE_BYTES,
    DEFAULT_MEMORY_LIMIT_BYTES,
};
pub use runtime::run_embedded_js_driver;
pub(in crate::adapters::runner::embedded_js) use runtime::{
    build_host_object, build_run_result, drain_pending_jobs, map_runtime_error,
};
pub(in crate::adapters::runner::embedded_js) use sandbox_loader::{
    SandboxModuleLoader, SandboxModuleResolver,
};
