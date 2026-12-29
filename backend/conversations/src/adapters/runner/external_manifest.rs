use super::embedded_js::{run_embedded_js_driver, EmbeddedJsRequest};
use super::external_reader::ExternalAdapterProgressListener;
use crate::adapters::adapter_path::{
    validate_conversation_adapter_entry_path, ConversationAdapterEntryPathError,
};
use crate::adapters::runner::io_utils::{hash_bytes, hash_file, resolve_adapter_entry_path};
use crate::adapters::runner::types::{
    ConversationAdapterManifest, ConversationAdapterPluginKind, ConversationAdapterRuntimeKind,
    ConversationAdapterRuntimeStatus, ExternalAdapterRunResult, ExternalAdapterValidationResult,
    EXTERNAL_ADAPTER_PROTOCOL_VERSION,
};
use crate::model::{
    ConversationAdapter, ConversationAdapterKind, ConversationAdapterTrustState, ConversationStream,
};
use asset_core::contracts::{InfraError, InfraResult};
use serde_json::Value;
use std::fs;
use std::time::Duration;

/// Forbidden standalone stream adapter IDs reserved for ADE wrappers (ADR-0024 / ADR-0030).
pub const RESERVED_WRAPPER_ADAPTER_IDS: &[&str] = &["t3code"];

pub fn is_valid_driver_id(id: &str) -> bool {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed != id {
        return false;
    }
    let mut chars = trimmed.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_lowercase() && !first.is_ascii_digit() {
        return false;
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

pub fn ensure_not_wrapper_stream_adapter_id(adapter_id: &str) -> InfraResult<()> {
    let normalized = adapter_id.trim().to_ascii_lowercase();
    if RESERVED_WRAPPER_ADAPTER_IDS.contains(&normalized.as_str()) {
        return Err(InfraError::Validation(format!(
            "wrapper {adapter_id} must not be registered or executed as an independent conversation stream adapter"
        )));
    }
    Ok(())
}

pub fn validate_external_adapter_for_method(
    adapter: &ConversationAdapter,
    source: &ConversationStream,
    method: &str,
) -> InfraResult<()> {
    ensure_not_wrapper_stream_adapter_id(&adapter.id)?;
    ensure_not_wrapper_stream_adapter_id(&source.adapter_id)?;
    if adapter.kind != ConversationAdapterKind::External {
        return Err(InfraError::external(format!(
            "conversation adapter {} is not a built-in or external adapter",
            adapter.id
        )));
    }
    if !adapter.enabled {
        return Err(InfraError::external(format!(
            "conversation adapter is disabled: {}",
            adapter.id
        )));
    }
    if !matches!(
        adapter.trust_state,
        ConversationAdapterTrustState::Trusted | ConversationAdapterTrustState::BuiltIn
    ) {
        return Err(InfraError::external(format!(
            "external conversation adapter is not trusted: {}",
            adapter.id
        )));
    }
    if !adapter.input_kinds.contains(&source.kind) {
        return Err(InfraError::external(format!(
            "external conversation adapter {} does not support source kind {:?}",
            adapter.id, source.kind
        )));
    }
    if !adapter
        .capabilities
        .iter()
        .any(|capability| capability == method)
    {
        return Err(InfraError::external(format!(
            "external conversation adapter {} does not declare {method}",
            adapter.id
        )));
    }
    Ok(())
}

pub fn validate_external_adapter_manifest_for_method(
    adapter: &ConversationAdapter,
    validation: &ExternalAdapterValidationResult,
    method: &str,
) -> InfraResult<()> {
    if validation.manifest.id != adapter.id {
        return Err(InfraError::external(format!(
            "external conversation adapter manifest id {} does not match registered adapter {}",
            validation.manifest.id, adapter.id
        )));
    }
    if validation.manifest.kind == Some(ConversationAdapterPluginKind::Wrapper) {
        return Err(InfraError::Validation(format!(
            "wrapper plugin {} cannot be executed as a standalone driver stream",
            validation.manifest.id
        )));
    }
    if !validation
        .manifest
        .capabilities
        .iter()
        .any(|capability| capability == method)
    {
        return Err(InfraError::external(format!(
            "external conversation adapter {} does not declare {method}",
            adapter.id
        )));
    }
    if let Some(trusted_hash) = adapter.trusted_hash.as_deref() {
        if validation.content_hash != trusted_hash {
            return Err(InfraError::external(format!(
                "external conversation adapter trusted hash mismatch: {}",
                adapter.id
            )));
        }
    }
    Ok(())
}

pub fn source_config_value(source: &ConversationStream) -> InfraResult<Option<Value>> {
    match source.config_json.as_deref() {
        Some(text) if !text.trim().is_empty() => Ok(Some(
            serde_json::from_str::<Value>(text).map_err(InfraError::external)?,
        )),
        _ => Ok(None),
    }
}

pub fn adapter_from_registration_preview(value: Value) -> InfraResult<ConversationAdapter> {
    let adapter = value
        .get("adapter")
        .cloned()
        .ok_or_else(|| InfraError::external("registration preview did not include adapter"))?;
    serde_json::from_value(adapter).map_err(InfraError::external)
}

pub async fn list_conversation_adapter_runtime_statuses_with_settings(
    _adapters: &[ConversationAdapter],
    _sources: &[ConversationStream],
    _settings: &Value,
) -> InfraResult<Vec<ConversationAdapterRuntimeStatus>> {
    Ok(vec![ConversationAdapterRuntimeStatus {
        kind: ConversationAdapterRuntimeKind::EmbeddedJs,
        program: "rquickjs".to_string(),
        available: true,
        version: Some(env!("CARGO_PKG_VERSION").to_string()),
        required_version: None,
        error: None,
        hint: None,
    }])
}

fn reject_retired_adapter_runtime_json(raw: &str, path: &std::path::Path) -> InfraResult<()> {
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return Ok(());
    };
    if let Some(runtime_type) = value
        .get("runtime")
        .and_then(|runtime| runtime.get("type"))
        .and_then(Value::as_str)
    {
        if matches!(runtime_type, "node" | "python" | "bash" | "executable") {
            return Err(InfraError::Validation(format!(
                "adapter manifest {} declares retired runtime type '{runtime_type}' (ADR-0030); only 'embedded_js' is supported — upgrade via the marketplace or `aiwc conversation adapter upgrade`",
                path.display()
            )));
        }
    } else if value
        .get("command")
        .and_then(Value::as_array)
        .is_some_and(|command| !command.is_empty())
    {
        return Err(InfraError::Validation(format!(
            "adapter manifest {} uses retired external command execution (ADR-0030); only 'embedded_js' is supported — upgrade via the marketplace or `aiwc conversation adapter upgrade`",
            path.display()
        )));
    }
    Ok(())
}

pub fn validate_external_adapter_manifest(
    manifest_path: &str,
) -> InfraResult<ExternalAdapterValidationResult> {
    let path = asset_core::host::path_utils::expand_path(manifest_path)?;
    if !path.is_file() {
        return Err(InfraError::external(format!(
            "adapter manifest not found: {}",
            path.display()
        )));
    }
    let manifest_text = fs::read_to_string(&path).map_err(InfraError::external)?;
    reject_retired_adapter_runtime_json(&manifest_text, &path)?;
    let manifest: ConversationAdapterManifest =
        serde_json::from_str(&manifest_text).map_err(InfraError::external)?;
    validate_manifest_shape(&manifest)?;
    let manifest_dir = path
        .parent()
        .ok_or_else(|| InfraError::external("adapter manifest path has no parent directory"))?;
    let executable_path = resolve_adapter_entry_path(manifest_dir, &manifest)?;
    let executable_hash = if executable_path.is_file() {
        Some(hash_file(&executable_path)?)
    } else {
        None
    };
    let manifest_hash = hash_bytes(manifest_text.as_bytes());
    let content_hash = adapter_content_hash(&manifest_hash, executable_hash.as_deref());
    let mut warnings = Vec::new();
    if executable_hash.is_none() {
        warnings.push(format!(
            "executable does not exist locally or cannot be hashed: {}",
            executable_path.display()
        ));
    }
    Ok(ExternalAdapterValidationResult {
        valid: true,
        manifest_path: path.to_string_lossy().to_string(),
        content_hash,
        manifest_hash,
        executable_path: executable_path.to_string_lossy().to_string(),
        executable_hash,
        manifest,
        warnings,
    })
}

pub fn adapter_content_hash(manifest_hash: &str, executable_hash: Option<&str>) -> String {
    let executable_hash = executable_hash.unwrap_or("");
    hash_bytes(format!("manifest:{manifest_hash}\nexecutable:{executable_hash}").as_bytes())
}

pub fn validate_manifest_shape(manifest: &ConversationAdapterManifest) -> InfraResult<()> {
    if manifest.schema_version != 1 {
        return Err(InfraError::external(
            "adapter schema_version must be 1".to_string(),
        ));
    }
    if manifest.protocol_version != EXTERNAL_ADAPTER_PROTOCOL_VERSION {
        return Err(InfraError::external(format!(
            "adapter protocol_version must be {EXTERNAL_ADAPTER_PROTOCOL_VERSION}"
        )));
    }
    if manifest.id.trim().is_empty() {
        return Err(InfraError::external("adapter id is required".to_string()));
    }
    if manifest.name.trim().is_empty() {
        return Err(InfraError::external("adapter name is required".to_string()));
    }
    crate::model::projection::validate_manifest_card_kinds(
        &manifest.id,
        manifest.card_contract_version,
        &manifest.card_kinds,
    )
    .map_err(InfraError::external)?;
    if manifest.runtime.is_some() && !manifest.command.is_empty() {
        return Err(InfraError::external(
            "adapter manifest must not declare both runtime and command".to_string(),
        ));
    }
    match manifest.runtime.as_ref() {
        Some(runtime) => {
            if runtime.kind != ConversationAdapterRuntimeKind::EmbeddedJs {
                return Err(InfraError::Validation(
                    "only embedded_js adapter runtime is supported (ADR-0030)".to_string(),
                ));
            }
            if runtime.entry.trim().is_empty() {
                return Err(InfraError::external(
                    "adapter runtime entry is required".to_string(),
                ));
            }
            validate_adapter_entry_path("adapter runtime entry", &runtime.entry)?;
            if runtime
                .version
                .as_deref()
                .is_some_and(|version| version.trim().is_empty())
            {
                return Err(InfraError::external(
                    "adapter runtime version must not be empty".to_string(),
                ));
            }
        }
        None => {
            return Err(InfraError::Validation(
                "adapter manifest must declare runtime.type = \"embedded_js\" (legacy external command execution is retired per ADR-0030)".to_string(),
            ));
        }
    }
    validate_manifest_wraps(manifest)?;
    validate_manifest_read_roots(manifest)?;
    for capability in &manifest.capabilities {
        let supported = matches!(
            capability.as_str(),
            "probe"
                | "list_sessions"
                | "read_session"
                | "export_markdown"
                | "web_records"
                | "project_command_parts"
                // legacy capability, declared by third-party adapters; ignored since #239
                | "read_usage"
        );
        if !supported {
            return Err(InfraError::external(format!(
                "unsupported adapter capability: {capability}"
            )));
        }
    }
    Ok(())
}

fn validate_manifest_wraps(manifest: &ConversationAdapterManifest) -> InfraResult<()> {
    let is_wrapper = manifest.kind == Some(ConversationAdapterPluginKind::Wrapper);
    if !is_wrapper {
        if !manifest.wraps.is_empty() {
            return Err(InfraError::Validation(format!(
                "adapter {} declares wraps but kind is not wrapper",
                manifest.id
            )));
        }
        return Ok(());
    }
    if manifest.wraps.is_empty() {
        return Err(InfraError::Validation(format!(
            "wrapper plugin {} must declare a non-empty wraps list",
            manifest.id
        )));
    }
    let mut seen = std::collections::BTreeSet::new();
    for target in &manifest.wraps {
        let trimmed = target.trim();
        if !is_valid_driver_id(target) {
            return Err(InfraError::Validation(format!(
                "wrapper plugin {} declares invalid driver id in wraps: {target:?}",
                manifest.id
            )));
        }
        if trimmed == manifest.id.trim() {
            return Err(InfraError::Validation(format!(
                "wrapper plugin {} must not wrap itself",
                manifest.id
            )));
        }
        if RESERVED_WRAPPER_ADAPTER_IDS.contains(&trimmed.to_ascii_lowercase().as_str()) {
            return Err(InfraError::Validation(format!(
                "wrapper plugin {} must not target reserved wrapper id in wraps: {trimmed}",
                manifest.id
            )));
        }
        if !seen.insert(trimmed.to_string()) {
            return Err(InfraError::Validation(format!(
                "wrapper plugin {} declares duplicate target in wraps: {trimmed}",
                manifest.id
            )));
        }
    }
    Ok(())
}

fn validate_manifest_read_roots(manifest: &ConversationAdapterManifest) -> InfraResult<()> {
    for raw in &manifest.read_roots {
        let trimmed = raw.trim();
        super::embedded_js::read_roots::validate_declared_read_root(trimmed).map_err(|reason| {
            InfraError::Validation(format!(
                "adapter {} declares invalid read_roots entry {raw:?}: {reason}",
                manifest.id
            ))
        })?;
    }
    Ok(())
}

pub fn validate_adapter_entry_path(field: &str, raw: &str) -> InfraResult<()> {
    validate_conversation_adapter_entry_path(raw).map_err(|error| match error {
        ConversationAdapterEntryPathError::Rooted => InfraError::external(format!(
            "{field} must be a relative path inside the adapter directory"
        )),
        ConversationAdapterEntryPathError::ParentTraversal => {
            InfraError::external(format!("{field} must not escape the adapter directory"))
        }
    })
}

pub(super) async fn run_embedded_js_from_validation(
    validation: &ExternalAdapterValidationResult,
    method: &str,
    request: Value,
    timeout: Duration,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
    progress_listener: Option<ExternalAdapterProgressListener>,
) -> InfraResult<ExternalAdapterRunResult> {
    run_embedded_js_from_validation_with_shared_root(
        validation,
        method,
        request,
        timeout,
        cancellation,
        progress_listener,
        None,
    )
    .await
}

pub(super) async fn run_embedded_js_from_validation_with_shared_root(
    validation: &ExternalAdapterValidationResult,
    method: &str,
    request: Value,
    timeout: Duration,
    cancellation: Option<&tokio_util::sync::CancellationToken>,
    progress_listener: Option<ExternalAdapterProgressListener>,
    shared_runtime_root: Option<&std::path::Path>,
) -> InfraResult<ExternalAdapterRunResult> {
    let manifest_dir = std::path::Path::new(&validation.manifest_path)
        .parent()
        .ok_or_else(|| InfraError::external("adapter manifest path has no parent directory"))?
        .to_path_buf();
    let entry = validation
        .manifest
        .runtime
        .as_ref()
        .map(|runtime| runtime.entry.clone())
        .ok_or_else(|| InfraError::external("embedded_js manifest missing runtime entry"))?;
    let source = request.get("source").cloned().unwrap_or(Value::Null);
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    if let Some(root) = shared_runtime_root {
        let cleaning_dir = root.join(super::embedded_js::CLEANING_RUNTIME_DIR_NAME);
        super::embedded_js::cleaning_runtime::ensure_cleaning_runtime_scripts_at(&cleaning_dir)?;
    }
    let js_request = EmbeddedJsRequest::for_driver_with_shared_root(
        manifest_dir,
        entry,
        method.to_string(),
        source,
        params,
        Some(validation.manifest.clone()),
        timeout,
        shared_runtime_root,
    );
    run_embedded_js_driver(js_request, cancellation, progress_listener).await
}

pub async fn run_external_adapter_with_settings(
    validation: &ExternalAdapterValidationResult,
    method: &str,
    request: Value,
    timeout: Duration,
    _settings: &Value,
) -> InfraResult<ExternalAdapterRunResult> {
    run_embedded_js_from_validation(validation, method, request, timeout, None, None).await
}
