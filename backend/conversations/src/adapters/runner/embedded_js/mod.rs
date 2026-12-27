pub mod cleaning_runtime;
mod host_fs;
mod host_proto;
mod host_sqlite;
mod host_util;
mod sandbox_loader;
pub mod self_test;
mod value_bridge;
pub mod wrapper_orchestrator;

#[cfg(test)]
#[path = "embedded_js_tests.rs"]
mod tests;

use crate::adapters::runner::external_parser::{
    parse_adapter_session_descriptor_item, parse_adapter_skipped_session_item,
    validate_normalized_session,
};
use crate::adapters::runner::external_reader::ExternalAdapterProgressListener;
use crate::adapters::runner::types::{
    ConversationAdapterManifest, ConversationCommandProjection, ConversationCommandProjectionPart,
    ExternalAdapterRunResult,
};
use crate::maintenance::reproject::ReprojectStoredSessionPayload;
use crate::model::NormalizedConversationSession;
use asset_core::contracts::{InfraError, InfraResult};
use rquickjs::{Array, Context, Ctx, Function, Module, Object, Runtime, Value as JsValue};
use sandbox_loader::{
    discover_matching_sibling_wrapper_roots, SandboxModuleLoader, SandboxModuleResolver,
};
use serde_json::{json, Value as JsonValue};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

#[allow(unused_imports)]
pub use cleaning_runtime::{
    bundled_cleaning_core_content_digest, cleaning_core_content_digest, cleaning_runtime_dir,
    compute_tree_sha256_digest, ensure_cleaning_runtime_scripts,
    materialize_cleaning_runtime_scripts_at, CLEANING_PIPELINE_ENTRY, CLEANING_PROJECTOR_ENTRY,
    CLEANING_REPROJECT_ENTRY, CLEANING_RUNTIME_DIR_NAME,
};

pub const DEFAULT_MEMORY_LIMIT_BYTES: usize = 128 * 1024 * 1024;
pub const DEFAULT_MAX_STACK_SIZE_BYTES: usize = 4 * 1024 * 1024;
pub const DEFAULT_CLEANING_TIMEOUT: Duration = Duration::from_secs(60);
const CLEANING_CONTINUATION_POLICY_REL: &str = "shared/continuation-policy.mjs";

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
        let mut allowed_roots = vec![manifest_dir.clone()];
        let wrapper_roots = discover_matching_sibling_wrapper_roots(
            &manifest_dir,
            manifest.as_ref().map(|m| m.id.as_str()),
        );
        for wroot in &wrapper_roots {
            if !allowed_roots.contains(wroot) {
                allowed_roots.push(wroot.clone());
            }
        }
        if let Some(location) = source.get("location").and_then(JsonValue::as_str) {
            if let Ok(expanded) = asset_core::host::path_utils::expand_path(location) {
                if expanded.is_file() {
                    if let Some(parent) = expanded.parent() {
                        allowed_roots.push(parent.to_path_buf());
                    }
                } else {
                    allowed_roots.push(expanded);
                }
            }
        }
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
            cleaning_dir: None,
            continuation_rules_override: None,
        }
    }
}

pub async fn run_embedded_js_driver(
    request: EmbeddedJsRequest,
    cancellation: Option<&CancellationToken>,
    progress: Option<ExternalAdapterProgressListener>,
) -> InfraResult<ExternalAdapterRunResult> {
    let cancel_token = cancellation.cloned();
    tokio::task::spawn_blocking(move || {
        run_embedded_js_driver_blocking(request, cancel_token, progress)
    })
    .await
    .map_err(|err| InfraError::external(format!("embedded JS task join error: {err}")))?
}

/// Run `cleaning/reproject.mjs` in-process inside a pure QuickJS sandbox (zero `host` injected).
pub async fn run_embedded_reproject(
    sessions: &[ReprojectStoredSessionPayload],
    cancellation: Option<&CancellationToken>,
) -> InfraResult<Vec<ReprojectStoredSessionPayload>> {
    run_embedded_reproject_at(sessions, None, cancellation).await
}

/// Variant of [`run_embedded_reproject`] accepting an explicit `cleaning/` root (for hermetic tests).
pub async fn run_embedded_reproject_at(
    sessions: &[ReprojectStoredSessionPayload],
    cleaning_dir: Option<PathBuf>,
    cancellation: Option<&CancellationToken>,
) -> InfraResult<Vec<ReprojectStoredSessionPayload>> {
    if sessions.is_empty() {
        return Ok(Vec::new());
    }
    let payload = serde_json::to_value(sessions).map_err(InfraError::external)?;
    let cancel_token = cancellation.cloned();
    let result_json = tokio::task::spawn_blocking(move || {
        run_pure_cleaning_function_blocking(
            cleaning_dir.as_deref(),
            CLEANING_REPROJECT_ENTRY,
            "reprojectStoredSessions",
            vec![payload, json!({})],
            DEFAULT_CLEANING_TIMEOUT,
            cancel_token,
        )
    })
    .await
    .map_err(|err| InfraError::external(format!("embedded JS reproject join error: {err}")))??;
    serde_json::from_value(result_json)
        .map_err(|err| InfraError::external(format!("invalid embedded reproject output: {err}")))
}

/// Run `cleaning/shell-projector.mjs` in-process inside a pure QuickJS sandbox (zero `host` injected).
pub async fn run_embedded_command_projection(
    parts: &[ConversationCommandProjectionPart],
) -> InfraResult<Vec<ConversationCommandProjection>> {
    run_embedded_command_projection_at(parts, None).await
}

/// Variant of [`run_embedded_command_projection`] accepting an explicit `cleaning/` root.
pub async fn run_embedded_command_projection_at(
    parts: &[ConversationCommandProjectionPart],
    cleaning_dir: Option<PathBuf>,
) -> InfraResult<Vec<ConversationCommandProjection>> {
    if parts.is_empty() {
        return Ok(Vec::new());
    }
    let payload = serde_json::to_value(parts).map_err(InfraError::external)?;
    let result_json = tokio::task::spawn_blocking(move || {
        run_pure_cleaning_function_blocking(
            cleaning_dir.as_deref(),
            CLEANING_PROJECTOR_ENTRY,
            "projectCommandParts",
            vec![payload],
            DEFAULT_CLEANING_TIMEOUT,
            None,
        )
    })
    .await
    .map_err(|err| InfraError::external(format!("embedded JS projector join error: {err}")))??;
    serde_json::from_value(result_json)
        .map_err(|err| InfraError::external(format!("invalid embedded projector output: {err}")))
}

/// Run `cleaning/pipeline.mjs:cleanSessions` directly in a pure QuickJS sandbox (zero `host` injected).
pub async fn run_embedded_clean_sessions_at(
    sessions: JsonValue,
    options: JsonValue,
    cleaning_dir: Option<PathBuf>,
) -> InfraResult<JsonValue> {
    tokio::task::spawn_blocking(move || {
        run_pure_cleaning_function_blocking(
            cleaning_dir.as_deref(),
            CLEANING_PIPELINE_ENTRY,
            "cleanSessions",
            vec![sessions, options],
            DEFAULT_CLEANING_TIMEOUT,
            None,
        )
    })
    .await
    .map_err(|err| InfraError::external(format!("embedded JS cleaning join error: {err}")))?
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
    let dir = match explicit {
        Some(path) => path.to_path_buf(),
        None => cleaning_runtime::ensure_cleaning_runtime_scripts()?,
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

fn run_pure_cleaning_function_blocking(
    cleaning_dir: Option<&Path>,
    entry_rel: &str,
    export_name: &str,
    args: Vec<JsonValue>,
    timeout: Duration,
    cancellation: Option<CancellationToken>,
) -> InfraResult<JsonValue> {
    if cancellation
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        return Err(InfraError::Cancelled(
            "embedded JS cleaning cancelled".to_string(),
        ));
    }
    let cleaning_root = resolve_cleaning_root(cleaning_dir)?;
    let entry_path = fs::canonicalize(cleaning_root.join(entry_rel)).map_err(|err| {
        InfraError::external(format!("cleaning entry not found ({entry_rel}): {err}"))
    })?;
    if !entry_path.starts_with(&cleaning_root) {
        return Err(InfraError::external(format!(
            "cleaning entry escapes cleaning directory: {entry_rel}"
        )));
    }

    let deadline = Instant::now() + timeout;
    let runtime = Runtime::new()
        .map_err(|err| InfraError::external(format!("failed to create QuickJS runtime: {err}")))?;
    runtime.set_memory_limit(DEFAULT_MEMORY_LIMIT_BYTES);
    runtime.set_max_stack_size(DEFAULT_MAX_STACK_SIZE_BYTES);

    let interrupt_cancel = cancellation.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        Instant::now() >= deadline
            || interrupt_cancel
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
    })));
    runtime.set_loader(
        SandboxModuleResolver {
            adapter_root: None,
            cleaning_root: Some(cleaning_root.clone()),
            wrapper_roots: Vec::new(),
        },
        SandboxModuleLoader {
            adapter_root: None,
            cleaning_root: Some(cleaning_root),
            wrapper_roots: Vec::new(),
        },
    );

    let state = value_bridge::SandboxHostState {
        allowed_roots: Arc::new(Vec::new()),
        warnings: Arc::new(Mutex::new(Vec::new())),
        progress: None,
        deadline,
        cancellation,
    };

    let context = Context::full(&runtime)
        .map_err(|err| InfraError::external(format!("failed to create QuickJS context: {err}")))?;
    let entry_source = fs::read_to_string(&entry_path).map_err(|err| {
        InfraError::external(format!("failed reading cleaning entry {entry_rel}: {err}"))
    })?;
    let entry_name = entry_path.to_string_lossy().to_string();

    context.with(|ctx| -> InfraResult<JsonValue> {
        let globals = ctx.globals();
        let _ = globals.remove("eval");

        let (module, eval_promise) =
            Module::declare(ctx.clone(), entry_name.as_str(), entry_source)
                .and_then(|decl| decl.eval())
                .map_err(|err| map_runtime_error(&state, &ctx, err))?;
        drain_pending_jobs(&ctx, &state)?;
        let _: JsValue<'_> = eval_promise
            .finish()
            .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        let namespace = module
            .namespace()
            .map_err(|err| map_runtime_error(&state, &ctx, err))?;
        let func: Function<'_> = namespace
            .get(export_name)
            .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        let mut js_args = Vec::with_capacity(args.len());
        for arg in &args {
            js_args.push(
                value_bridge::json_to_js(&ctx, arg)
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?,
            );
        }
        let return_val: JsValue<'_> = match js_args.len() {
            0 => func
                .call(())
                .map_err(|err| map_runtime_error(&state, &ctx, err))?,
            1 => func
                .call((js_args.remove(0),))
                .map_err(|err| map_runtime_error(&state, &ctx, err))?,
            2 => {
                let first = js_args.remove(0);
                let second = js_args.remove(0);
                func.call((first, second))
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?
            }
            _ => {
                return Err(InfraError::external(
                    "unsupported argument count for cleaning entry",
                ));
            }
        };
        drain_pending_jobs(&ctx, &state)?;
        value_bridge::js_to_json(&ctx, return_val)
            .map_err(|err| map_runtime_error(&state, &ctx, err))
    })
}

pub(in crate::adapters::runner::embedded_js) fn build_host_object<'js>(
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
) -> InfraResult<Object<'js>> {
    let host = Object::new(ctx.clone())
        .map_err(|err| InfraError::external(value_bridge::js_exception_message(ctx, err)))?;
    host.set(
        "sqlite",
        host_sqlite::build_host_sqlite(ctx, state)
            .map_err(|err| InfraError::external(value_bridge::js_exception_message(ctx, err)))?,
    )
    .map_err(|err| InfraError::external(value_bridge::js_exception_message(ctx, err)))?;
    host.set(
        "fs",
        host_fs::build_host_fs(ctx, state)
            .map_err(|err| InfraError::external(value_bridge::js_exception_message(ctx, err)))?,
    )
    .map_err(|err| InfraError::external(value_bridge::js_exception_message(ctx, err)))?;
    host.set(
        "proto",
        host_proto::build_host_proto(ctx)
            .map_err(|err| InfraError::external(value_bridge::js_exception_message(ctx, err)))?,
    )
    .map_err(|err| InfraError::external(value_bridge::js_exception_message(ctx, err)))?;
    host_util::attach_host_utils(ctx, &host, state)
        .map_err(|err| InfraError::external(value_bridge::js_exception_message(ctx, err)))?;
    Ok(host)
}

fn run_embedded_js_driver_blocking(
    request: EmbeddedJsRequest,
    cancellation: Option<CancellationToken>,
    progress: Option<ExternalAdapterProgressListener>,
) -> InfraResult<ExternalAdapterRunResult> {
    if cancellation
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        return Err(InfraError::Cancelled(
            "conversation sync cancelled".to_string(),
        ));
    }

    let manifest_root = fs::canonicalize(&request.manifest_dir).map_err(|err| {
        InfraError::external(format!(
            "invalid embedded JS adapter directory {}: {err}",
            request.manifest_dir.display()
        ))
    })?;
    let entry_path = fs::canonicalize(manifest_root.join(&request.entry)).map_err(|err| {
        InfraError::external(format!(
            "embedded JS entry not found ({}): {err}",
            request.entry
        ))
    })?;
    if !entry_path.starts_with(&manifest_root) {
        return Err(InfraError::external(format!(
            "embedded JS entry escapes adapter directory: {}",
            request.entry
        )));
    }

    let cleaning_root = if matches!(request.method.as_str(), "read_session" | "list_sessions") {
        Some(resolve_cleaning_root(request.cleaning_dir.as_deref())?)
    } else {
        None
    };
    let protocol_profile = if request.method == "read_session" {
        load_driver_protocol_profile(&manifest_root)
    } else {
        None
    };
    let continuation_override =
        if matches!(request.method.as_str(), "read_session" | "list_sessions") {
            request
                .continuation_rules_override
                .clone()
                .or_else(cleaning_runtime::load_continuation_rules_override)
        } else {
            None
        };

    let allowed_roots = canonicalize_roots(&request.allowed_roots);
    let wrapper_roots = canonicalize_roots(&request.wrapper_roots);
    let warnings = Arc::new(Mutex::new(Vec::<String>::new()));
    let deadline = Instant::now() + request.timeout;

    let runtime = Runtime::new()
        .map_err(|err| InfraError::external(format!("failed to create QuickJS runtime: {err}")))?;
    runtime.set_memory_limit(request.memory_limit_bytes);
    runtime.set_max_stack_size(request.max_stack_size_bytes);

    let interrupt_cancel = cancellation.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        Instant::now() >= deadline
            || interrupt_cancel
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
    })));
    runtime.set_loader(
        SandboxModuleResolver {
            adapter_root: Some(manifest_root.clone()),
            cleaning_root: cleaning_root.clone(),
            wrapper_roots: wrapper_roots.clone(),
        },
        SandboxModuleLoader {
            adapter_root: Some(manifest_root.clone()),
            cleaning_root: cleaning_root.clone(),
            wrapper_roots,
        },
    );

    let state = value_bridge::SandboxHostState {
        allowed_roots: Arc::new(allowed_roots),
        warnings: warnings.clone(),
        progress,
        deadline,
        cancellation: cancellation.clone(),
    };

    let context = Context::full(&runtime)
        .map_err(|err| InfraError::external(format!("failed to create QuickJS context: {err}")))?;

    let entry_source = fs::read_to_string(&entry_path)
        .map_err(|err| InfraError::external(format!("failed reading embedded JS entry: {err}")))?;
    let entry_name = entry_path.to_string_lossy().to_string();

    let raw_output = context.with(|ctx| -> InfraResult<JsonValue> {
        let globals = ctx.globals();
        let _ = globals.remove("eval");

        let host = build_host_object(&ctx, &state)?;

        let (module, eval_promise) =
            Module::declare(ctx.clone(), entry_name.as_str(), entry_source)
                .and_then(|decl| decl.eval())
                .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        drain_pending_jobs(&ctx, &state)?;
        let _: JsValue<'_> = eval_promise
            .finish()
            .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        let namespace = module
            .namespace()
            .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        let adapter_id = request.manifest.as_ref().map(|m| m.id.as_str());
        let js_context = value_bridge::json_to_js(
            &ctx,
            &json!({
                "method": request.method,
                "adapter_id": adapter_id,
                "manifest_dir": manifest_root.to_string_lossy(),
            }),
        )
        .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        let return_val: JsValue<'_> = match request.method.as_str() {
            "probe" => {
                let func: Function<'_> = namespace
                    .get("probe")
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                func.call((host, js_context))
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?
            }
            "list_sessions" => {
                let func: Function<'_> = namespace
                    .get("listSessions")
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                let js_source = value_bridge::json_to_js(&ctx, &request.source)
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                let result: JsValue<'_> = func
                    .call((host, js_source, js_context))
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                if let (Some(cleaning_root), Some(result_obj)) =
                    (cleaning_root.as_deref(), result.as_object())
                {
                    maybe_append_descriptor_policy_fingerprints(
                        &ctx,
                        &state,
                        result_obj,
                        cleaning_root,
                        continuation_override.as_ref(),
                    )?;
                }
                result
            }
            "read_session" => {
                let func: Function<'_> = namespace
                    .get("readSession")
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                let js_source = value_bridge::json_to_js(&ctx, &request.source)
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                let js_params = value_bridge::json_to_js(&ctx, &request.params)
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                let result: JsValue<'_> = func
                    .call((host, js_source, js_params, js_context))
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;

                if let (Some(cleaning_root), Some(result_obj)) =
                    (cleaning_root.as_deref(), result.as_object())
                {
                    let append_fp = result_obj
                        .get::<_, Option<bool>>("append_policy_fingerprint")
                        .ok()
                        .flatten()
                        .unwrap_or(false);
                    chain_cleaning_pipeline(
                        &ctx,
                        &state,
                        &namespace,
                        result_obj,
                        cleaning_root,
                        adapter_id.unwrap_or("agent"),
                        protocol_profile.as_ref(),
                        continuation_override.as_ref(),
                        append_fp,
                    )?;
                }
                result
            }
            "export_markdown" => {
                let func: Function<'_> = namespace
                    .get("exportMarkdown")
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                let js_source = value_bridge::json_to_js(&ctx, &request.source)
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                let js_params = value_bridge::json_to_js(&ctx, &request.params)
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                func.call((host, js_source, js_params, js_context))
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?
            }
            other => {
                return Err(InfraError::external(format!(
                    "unsupported embedded JS adapter method: {other}"
                )));
            }
        };

        drain_pending_jobs(&ctx, &state)?;
        value_bridge::js_to_json(&ctx, return_val)
            .map_err(|err| map_runtime_error(&state, &ctx, err))
    })?;

    let collected_warnings = warnings.lock().map(|g| g.clone()).unwrap_or_default();
    build_run_result(
        &request.method,
        raw_output,
        request.manifest.as_ref(),
        collected_warnings,
    )
}

pub(in crate::adapters::runner::embedded_js) fn maybe_append_descriptor_policy_fingerprints<'js>(
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
    result_obj: &Object<'js>,
    cleaning_root: &Path,
    continuation_rules_override: Option<&JsonValue>,
) -> InfraResult<()> {
    let should_append = result_obj
        .get::<_, Option<bool>>("append_policy_fingerprint")
        .ok()
        .flatten()
        .unwrap_or(false);
    if !should_append {
        return Ok(());
    }
    let descriptors_val: JsValue<'_> = result_obj
        .get("descriptors")
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    let Some(descriptors) = descriptors_val.as_array() else {
        return Ok(());
    };
    if descriptors.is_empty() {
        return Ok(());
    }

    let policy_path = fs::canonicalize(cleaning_root.join(CLEANING_CONTINUATION_POLICY_REL))
        .map_err(|err| InfraError::external(format!("continuation policy not found: {err}")))?;
    if !policy_path.starts_with(cleaning_root) {
        return Err(InfraError::external(
            "continuation policy escapes cleaning root",
        ));
    }
    let source = fs::read_to_string(&policy_path).map_err(|err| {
        InfraError::external(format!("failed reading continuation policy: {err}"))
    })?;
    let name = policy_path.to_string_lossy().to_string();
    let (policy_mod, eval_promise) = Module::declare(ctx.clone(), name.as_str(), source)
        .and_then(|decl| decl.eval())
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    drain_pending_jobs(ctx, state)?;
    let _: JsValue<'_> = eval_promise
        .finish()
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    let policy_ns = policy_mod
        .namespace()
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    let append_fn: Function<'_> = policy_ns
        .get("appendPolicyFingerprint")
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    let policy_opts = value_bridge::json_to_js(
        ctx,
        &json!({ "continuationRulesOverride": continuation_rules_override }),
    )
    .map_err(|err| map_runtime_error(state, ctx, err))?;

    for idx in 0..descriptors.len() {
        let desc_val: JsValue<'_> = descriptors
            .get(idx)
            .map_err(|err| map_runtime_error(state, ctx, err))?;
        let Some(desc_obj) = desc_val.as_object() else {
            continue;
        };
        let token: JsValue<'_> = desc_obj
            .get("version_token")
            .map_err(|err| map_runtime_error(state, ctx, err))?;
        if !token.is_string() {
            continue;
        }
        let next_token: JsValue<'_> = append_fn
            .call((token, policy_opts.clone()))
            .map_err(|err| map_runtime_error(state, ctx, err))?;
        desc_obj
            .set("version_token", next_token)
            .map_err(|err| map_runtime_error(state, ctx, err))?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(in crate::adapters::runner::embedded_js) fn chain_cleaning_pipeline<'js>(
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
    driver_namespace: &rquickjs::Object<'js>,
    result_obj: &Object<'js>,
    cleaning_root: &Path,
    adapter_prefix: &str,
    protocol_profile: Option<&JsonValue>,
    continuation_rules_override: Option<&JsonValue>,
    append_policy_fingerprint: bool,
) -> InfraResult<()> {
    let sessions_val: JsValue<'_> = result_obj
        .get("sessions")
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    let Some(sessions_arr) = sessions_val.as_array() else {
        return Ok(());
    };
    if sessions_arr.is_empty() {
        return Ok(());
    }

    let hook_ctx = value_bridge::json_to_js(
        ctx,
        &json!({
            "adapterPrefix": adapter_prefix,
        }),
    )
    .map_err(|err| map_runtime_error(state, ctx, err))?;

    // Optional driver.beforeClean(session, ctx)
    let before_hook: Option<Function<'_>> = driver_namespace.get("beforeClean").ok();
    let sessions_after_before = if let Some(before_fn) = before_hook {
        apply_session_hook(ctx, state, &before_fn, sessions_arr, &hook_ctx)?
    } else {
        sessions_arr.clone()
    };

    // Host-mounted cleaning/pipeline.mjs:cleanSessions(sessions, options)
    let pipeline_path = fs::canonicalize(cleaning_root.join(CLEANING_PIPELINE_ENTRY))
        .map_err(|err| InfraError::external(format!("cleaning pipeline not found: {err}")))?;
    if !pipeline_path.starts_with(cleaning_root) {
        return Err(InfraError::external(
            "cleaning pipeline escapes cleaning root",
        ));
    }
    let pipeline_source = fs::read_to_string(&pipeline_path)
        .map_err(|err| InfraError::external(format!("failed reading cleaning pipeline: {err}")))?;
    let pipeline_name = pipeline_path.to_string_lossy().to_string();
    let (pipeline_mod, eval_promise) =
        Module::declare(ctx.clone(), pipeline_name.as_str(), pipeline_source)
            .and_then(|decl| decl.eval())
            .map_err(|err| map_runtime_error(state, ctx, err))?;
    drain_pending_jobs(ctx, state)?;
    let _: JsValue<'_> = eval_promise
        .finish()
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    let pipeline_ns = pipeline_mod
        .namespace()
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    let clean_fn: Function<'_> = pipeline_ns
        .get("cleanSessions")
        .map_err(|err| map_runtime_error(state, ctx, err))?;

    let clean_options = value_bridge::json_to_js(
        ctx,
        &json!({
            "adapterPrefix": adapter_prefix,
            "protocolProfile": protocol_profile,
            "continuationRulesOverride": continuation_rules_override,
            "appendPolicyFingerprint": append_policy_fingerprint,
        }),
    )
    .map_err(|err| map_runtime_error(state, ctx, err))?;

    let cleaned_val: JsValue<'_> = clean_fn
        .call((sessions_after_before, clean_options))
        .map_err(|err| map_runtime_error(state, ctx, err))?;

    // Optional driver.afterClean(session, ctx)
    let after_hook: Option<Function<'_>> = driver_namespace.get("afterClean").ok();
    let final_sessions: JsValue<'_> = match (after_hook, cleaned_val.as_array()) {
        (Some(after_fn), Some(cleaned_arr)) => {
            apply_session_hook(ctx, state, &after_fn, cleaned_arr, &hook_ctx)?.into_value()
        }
        _ => cleaned_val,
    };

    result_obj
        .set("sessions", final_sessions)
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    Ok(())
}

fn apply_session_hook<'js>(
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
    hook: &Function<'js>,
    sessions: &Array<'js>,
    hook_ctx: &JsValue<'js>,
) -> InfraResult<Array<'js>> {
    let out = Array::new(ctx.clone()).map_err(|err| map_runtime_error(state, ctx, err))?;
    for idx in 0..sessions.len() {
        let session: JsValue<'_> = sessions
            .get(idx)
            .map_err(|err| map_runtime_error(state, ctx, err))?;
        let ret: JsValue<'_> = hook
            .call((session.clone(), hook_ctx.clone()))
            .map_err(|err| map_runtime_error(state, ctx, err))?;
        let chosen = if ret.is_undefined() { session } else { ret };
        out.set(idx, chosen)
            .map_err(|err| map_runtime_error(state, ctx, err))?;
    }
    Ok(out)
}

pub(in crate::adapters::runner::embedded_js) fn drain_pending_jobs<'js>(
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
) -> InfraResult<()> {
    if let Some(reason) = state.interrupt_reason() {
        return Err(if reason.contains("cancelled") {
            InfraError::Cancelled(reason.to_string())
        } else {
            InfraError::external(reason.to_string())
        });
    }
    ctx.drain_jobs()
        .map_err(|err| InfraError::external(format!("embedded JS pending job failed: {err}")))
}

pub(in crate::adapters::runner::embedded_js) fn map_runtime_error<'js>(
    state: &value_bridge::SandboxHostState,
    ctx: &Ctx<'js>,
    err: rquickjs::Error,
) -> InfraError {
    if state
        .cancellation
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        return InfraError::Cancelled("conversation sync cancelled".to_string());
    }
    if Instant::now() >= state.deadline {
        return InfraError::external("embedded JS adapter execution timed out".to_string());
    }
    let message = value_bridge::js_exception_message(ctx, err);
    if message.contains("interrupted") && state.should_interrupt() {
        return InfraError::external("embedded JS adapter execution interrupted".to_string());
    }
    InfraError::external(format!("embedded JS adapter error: {message}"))
}

pub(in crate::adapters::runner::embedded_js) fn build_run_result(
    method: &str,
    output: JsonValue,
    manifest: Option<&ConversationAdapterManifest>,
    warnings: Vec<String>,
) -> InfraResult<ExternalAdapterRunResult> {
    let mut session_descriptors = Vec::new();
    let mut snapshot_complete = false;
    let mut sessions = Vec::new();
    let mut skipped_sessions = Vec::new();
    let mut legacy_cards_upgraded = 0usize;
    let mut markdown_export = None;
    let mut item_count = 0usize;

    match method {
        "probe" => {
            if !output.is_object() {
                return Err(InfraError::external(
                    "embedded JS probe must return an object".to_string(),
                ));
            }
        }
        "list_sessions" => {
            snapshot_complete = output
                .get("snapshot_complete")
                .and_then(JsonValue::as_bool)
                .unwrap_or(false);
            if let Some(descriptors) = output.get("descriptors").and_then(JsonValue::as_array) {
                for descriptor in descriptors {
                    item_count += 1;
                    session_descriptors
                        .push(parse_adapter_session_descriptor_item(descriptor.clone())?);
                }
            }
        }
        "read_session" => {
            if let Some(raw_sessions) = output.get("sessions").and_then(JsonValue::as_array) {
                for raw_session in raw_sessions {
                    item_count += 1;
                    let mut session: NormalizedConversationSession =
                        serde_json::from_value(raw_session.clone())
                            .map_err(InfraError::external)?;
                    legacy_cards_upgraded += validate_normalized_session(&mut session, manifest)?;
                    sessions.push(session);
                }
            }
            if let Some(raw_skipped) = output.get("skipped_sessions").and_then(JsonValue::as_array)
            {
                for raw in raw_skipped {
                    item_count += 1;
                    skipped_sessions.push(parse_adapter_skipped_session_item(raw.clone())?);
                }
            }
        }
        "export_markdown" => {
            if let Some(raw_export) = output
                .get("markdown_export")
                .or_else(|| output.get("export"))
                .cloned()
            {
                let export: crate::adapters::runner::types::ExternalMarkdownExport =
                    serde_json::from_value(raw_export).map_err(InfraError::external)?;
                if export.content.is_empty() {
                    return Err(InfraError::external(
                        "markdown_export content is required".to_string(),
                    ));
                }
                if export.relative_path.trim().is_empty() {
                    return Err(InfraError::external(
                        "markdown_export relative_path is required".to_string(),
                    ));
                }
                item_count += 1;
                markdown_export = Some(export);
            }
        }
        other => {
            return Err(InfraError::external(format!(
                "unsupported embedded JS adapter method: {other}"
            )));
        }
    }

    Ok(ExternalAdapterRunResult {
        method: method.to_string(),
        item_count,
        warning_count: warnings.len(),
        legacy_cards_upgraded,
        session_descriptors,
        snapshot_complete,
        sessions,
        skipped_sessions,
        command_projections: Vec::new(),
        markdown_export,
        diagnostics: Vec::new(),
        warnings,
        stderr: String::new(),
    })
}
