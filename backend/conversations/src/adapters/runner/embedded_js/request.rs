use crate::adapters::runner::types::ConversationAdapterManifest;
use asset_core::contracts::{InfraError, InfraResult};
use serde_json::Value as JsonValue;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::cleaning_runtime::{self, CLEANING_PIPELINE_ENTRY, CLEANING_RUNTIME_DIR_NAME};
use super::read_roots;
use super::sandbox_loader::discover_matching_wrapper_roots_with_override;
use super::wrappers_runtime;

pub const DEFAULT_MEMORY_LIMIT_BYTES: usize = 128 * 1024 * 1024;
pub const DEFAULT_MAX_STACK_SIZE_BYTES: usize = 4 * 1024 * 1024;
pub const DEFAULT_CLEANING_TIMEOUT: Duration = Duration::from_secs(60);
pub(in crate::adapters::runner::embedded_js) const CLEANING_CONTINUATION_POLICY_REL: &str =
    "shared/continuation-policy.mjs";

#[derive(Debug, Clone)]
pub struct EmbeddedJsRequest {
    pub manifest_dir: PathBuf,
    pub entry: String,
    pub method: String,
    pub source: JsonValue,
    pub params: JsonValue,
    pub manifest: Option<ConversationAdapterManifest>,
    pub timeout: Duration,
    pub memory_limit_bytes: usize,
    pub max_stack_size_bytes: usize,
    pub allowed_roots: Vec<PathBuf>,
    pub wrapper_roots: Vec<PathBuf>,
    pub cleaning_dir: Option<PathBuf>,
    pub wrappers_dir: Option<PathBuf>,
    pub continuation_rules_override: Option<JsonValue>,
}

impl EmbeddedJsRequest {
    pub fn for_driver(
        manifest_dir: PathBuf,
        entry: String,
        method: String,
        source: JsonValue,
        params: JsonValue,
        manifest: Option<ConversationAdapterManifest>,
        timeout: Duration,
    ) -> Self {
        Self::for_driver_with_shared_root(
            manifest_dir,
            entry,
            method,
            source,
            params,
            manifest,
            timeout,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn for_driver_with_shared_root(
        manifest_dir: PathBuf,
        entry: String,
        method: String,
        source: JsonValue,
        params: JsonValue,
        manifest: Option<ConversationAdapterManifest>,
        timeout: Duration,
        shared_runtime_root: Option<&Path>,
    ) -> Self {
        let cleaning_dir = shared_runtime_root.map(|root| root.join(CLEANING_RUNTIME_DIR_NAME));
        let wrappers_dir =
            shared_runtime_root.map(|root| root.join(wrappers_runtime::WRAPPERS_RUNTIME_DIR_NAME));
        let wrapper_roots = discover_matching_wrapper_roots_with_override(
            &manifest_dir,
            manifest.as_ref().map(|m| m.id.as_str()),
            wrappers_dir.as_deref(),
        );
        let wrapper_manifests: Vec<(PathBuf, Option<ConversationAdapterManifest>)> = wrapper_roots
            .iter()
            .map(|dir| {
                let loaded = fs::read_to_string(dir.join("conversation-adapter.json"))
                    .ok()
                    .and_then(|raw| serde_json::from_str::<ConversationAdapterManifest>(&raw).ok());
                (dir.clone(), loaded)
            })
            .collect();
        let wrapper_refs: Vec<(PathBuf, Option<&ConversationAdapterManifest>)> = wrapper_manifests
            .iter()
            .map(|(dir, m)| (dir.clone(), m.as_ref()))
            .collect();
        let allowed_roots = read_roots::resolve_allowed_read_roots(
            &manifest_dir,
            manifest.as_ref(),
            &wrapper_refs,
            &source,
            &[],
        );
        Self {
            manifest_dir,
            entry,
            method,
            source,
            params,
            manifest,
            timeout,
            memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
            max_stack_size_bytes: DEFAULT_MAX_STACK_SIZE_BYTES,
            allowed_roots,
            wrapper_roots,
            cleaning_dir,
            wrappers_dir,
            continuation_rules_override: None,
        }
    }
}

pub(in crate::adapters::runner::embedded_js) fn canonicalize_roots(
    roots: &[PathBuf],
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in roots {
        if let Ok(canonical) = fs::canonicalize(root) {
            if !out.contains(&canonical) {
                out.push(canonical);
            }
        }
    }
    out
}

pub(in crate::adapters::runner::embedded_js) fn resolve_cleaning_root(
    explicit: Option<&Path>,
) -> InfraResult<PathBuf> {
    resolve_cleaning_root_for_driver(explicit, None)
}

pub(in crate::adapters::runner::embedded_js) fn resolve_cleaning_root_for_driver(
    explicit: Option<&Path>,
    driver_root: Option<&Path>,
) -> InfraResult<PathBuf> {
    let dir = match explicit {
        Some(path) => path.to_path_buf(),
        None => match cleaning_runtime::ensure_cleaning_runtime_scripts() {
            Ok(path) => path,
            Err(err @ InfraError::Validation(_)) => {
                let sibling_cleaning = driver_root.and_then(|root| {
                    let parent = root.parent()?;
                    if parent.file_name().and_then(|n| n.to_str()) != Some("drivers") {
                        return None;
                    }
                    let candidate = parent.parent()?.join(CLEANING_RUNTIME_DIR_NAME);
                    candidate
                        .join(CLEANING_PIPELINE_ENTRY)
                        .is_file()
                        .then_some(candidate)
                });
                match sibling_cleaning {
                    Some(candidate) => candidate,
                    None => return Err(err),
                }
            }
            Err(err) => return Err(err),
        },
    };
    fs::canonicalize(&dir).map_err(|err| {
        InfraError::external(format!(
            "invalid cleaning core directory {}: {err}",
            dir.display()
        ))
    })
}

pub(in crate::adapters::runner::embedded_js) fn load_driver_protocol_profile(
    manifest_root: &Path,
) -> Option<JsonValue> {
    let candidate = manifest_root.join("protocol-profile.json");
    let canonical = fs::canonicalize(&candidate).ok()?;
    if !canonical.starts_with(manifest_root) || !canonical.is_file() {
        return None;
    }
    let raw = fs::read_to_string(&canonical).ok()?;
    match serde_json::from_str::<JsonValue>(&raw) {
        Ok(val) if val.is_object() => Some(val),
        _ => None,
    }
}
