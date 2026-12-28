//! ADR-0030 First-class ADE Wrapper orchestration inside a single embedded QuickJS sandbox.
//!
//! Lifecycle for a native driver sync:
//! 1. Discover enabled & trusted wrappers whose `wraps` list includes `driver.id` (sorted by ID).
//! 2. Ask each active wrapper for `collectClaimedNativeIds(host, targetDriverId, source)`.
//! 3. Pass the unioned claimed ID set into the native driver for deduplication.
//! 4. Run each active wrapper with a controlled `delegate.readNativeSession(nativeSessionId, options)`
//!    callback that invokes the target native driver inside the same QuickJS runtime.
//! 5. Chain the target driver's `beforeClean` -> shared `cleaning/pipeline.mjs` -> `afterClean`
//!    and validate every emitted card against the target native driver's manifest.
//! 6. Hard attribution invariant: every session emitted by a wrapper is forcibly attributed to
//!    `driver.id`; a wrapper may never register or write `adapter_id = "t3code"` (or any wrapper ID).

use super::{
    build_host_object, build_run_result, chain_cleaning_pipeline, cleaning_runtime,
    drain_pending_jobs, load_driver_protocol_profile, map_runtime_error,
    maybe_append_descriptor_policy_fingerprints, resolve_cleaning_root_for_driver, value_bridge,
    SandboxModuleLoader, SandboxModuleResolver, DEFAULT_MAX_STACK_SIZE_BYTES,
    DEFAULT_MEMORY_LIMIT_BYTES,
};
use crate::adapters::runner::external_manifest::{
    ensure_not_wrapper_stream_adapter_id, validate_manifest_shape,
};
use crate::adapters::runner::external_parser::{
    parse_adapter_session_descriptor_item, parse_adapter_skipped_session_item,
    validate_normalized_session,
};
use crate::adapters::runner::external_reader::ExternalAdapterProgressListener;
use crate::adapters::runner::types::{
    ConversationAdapterManifest, ConversationAdapterPluginKind, ExternalAdapterRunResult,
};
use crate::model::{
    ConversationAdapter, ConversationAdapterTrustState, NormalizedConversationSession,
};
use asset_core::contracts::{InfraError, InfraResult};
use rquickjs::{
    function::{Func, Opt},
    Context, Ctx, Function, Module, Object, Runtime, Value as JsValue,
};
use serde_json::{json, Value as JsonValue};
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct ActiveWrapperPackage {
    pub manifest: ConversationAdapterManifest,
    pub manifest_dir: PathBuf,
    pub entry: String,
}

#[derive(Debug, Clone)]
pub struct WrappedDriverRequest {
    pub driver_manifest: ConversationAdapterManifest,
    pub driver_dir: PathBuf,
    pub driver_entry: String,
    pub wrappers: Vec<ActiveWrapperPackage>,
    pub method: String,
    pub source: JsonValue,
    pub params: JsonValue,
    pub timeout: Duration,
    pub memory_limit_bytes: usize,
    pub max_stack_size_bytes: usize,
    pub allowed_roots: Vec<PathBuf>,
    pub cleaning_dir: Option<PathBuf>,
    pub continuation_rules_override: Option<JsonValue>,
}

#[derive(Debug, Clone)]
pub struct AttributedSession {
    pub adapter_id: String,
    pub session: NormalizedConversationSession,
}

#[derive(Debug, Clone)]
pub struct WrappedRunResult {
    pub target_driver_id: String,
    pub active_wrapper_ids: Vec<String>,
    pub claimed_native_ids: BTreeSet<String>,
    pub run_result: ExternalAdapterRunResult,
    pub attributed_sessions: Vec<AttributedSession>,
}

/// Hard anti-channel check: reject any attempt to treat a wrapper ID (or `"t3code"`) as a
/// standalone `conversation_streams.adapter_id`.
pub fn ensure_not_wrapper_stream_id(
    adapter_id: &str,
    manifest: Option<&ConversationAdapterManifest>,
) -> InfraResult<()> {
    ensure_not_wrapper_stream_adapter_id(adapter_id)?;
    if let Some(m) = manifest {
        if m.kind == Some(ConversationAdapterPluginKind::Wrapper) {
            return Err(InfraError::Validation(format!(
                "wrapper plugin {} cannot be registered or used as a standalone conversation stream",
                m.id
            )));
        }
    }
    Ok(())
}

/// Discover enabled & trusted wrappers whose `wraps` list targets `driver_id`,
/// returned in deterministic lexicographic order by wrapper ID.
pub fn discover_active_wrappers_for_driver(
    driver_id: &str,
    candidates: &[ConversationAdapter],
) -> InfraResult<Vec<ActiveWrapperPackage>> {
    ensure_not_wrapper_stream_adapter_id(driver_id)?;
    let mut matched: Vec<ActiveWrapperPackage> = Vec::new();
    let mut seen_ids = HashSet::new();

    for candidate in candidates {
        if !candidate.enabled {
            continue;
        }
        if !matches!(
            candidate.trust_state,
            ConversationAdapterTrustState::Trusted | ConversationAdapterTrustState::BuiltIn
        ) {
            continue;
        }
        let Some(manifest_path_str) = candidate.manifest_path.as_deref() else {
            continue;
        };
        let Ok(manifest_path) = asset_core::host::path_utils::expand_path(manifest_path_str) else {
            continue;
        };
        let Ok(text) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<ConversationAdapterManifest>(&text) else {
            continue;
        };
        if manifest.kind != Some(ConversationAdapterPluginKind::Wrapper) {
            continue;
        }
        if !manifest.wraps.iter().any(|target| target == driver_id) {
            continue;
        }
        if validate_manifest_shape(&manifest).is_err() {
            continue;
        }
        let Some(runtime) = manifest.runtime.as_ref() else {
            continue;
        };
        if runtime.kind
            != crate::adapters::runner::types::ConversationAdapterRuntimeKind::EmbeddedJs
        {
            continue;
        }
        let Some(parent) = manifest_path.parent() else {
            continue;
        };
        let Ok(manifest_dir) = fs::canonicalize(parent) else {
            continue;
        };
        if seen_ids.insert(manifest.id.clone()) {
            matched.push(ActiveWrapperPackage {
                entry: runtime.entry.clone(),
                manifest,
                manifest_dir,
            });
        }
    }

    matched.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    Ok(matched)
}

pub async fn run_wrapped_embedded_js(
    request: WrappedDriverRequest,
    cancellation: Option<&CancellationToken>,
    progress: Option<ExternalAdapterProgressListener>,
) -> InfraResult<WrappedRunResult> {
    let cancel_token = cancellation.cloned();
    tokio::task::spawn_blocking(move || {
        run_wrapped_embedded_js_blocking(request, cancel_token, progress)
    })
    .await
    .map_err(|err| InfraError::external(format!("wrapped embedded JS task join error: {err}")))?
}

pub(in crate::adapters::runner::embedded_js) fn load_es_module<'js>(
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
    root: &Path,
    entry_rel: &str,
    label: &str,
) -> InfraResult<Object<'js>> {
    let entry_path = fs::canonicalize(root.join(entry_rel)).map_err(|err| {
        InfraError::external(format!("{label} entry not found ({entry_rel}): {err}"))
    })?;
    if !entry_path.starts_with(root) {
        return Err(InfraError::external(format!(
            "{label} entry escapes its root directory: {entry_rel}"
        )));
    }
    let source = fs::read_to_string(&entry_path)
        .map_err(|err| InfraError::external(format!("failed reading {label} entry: {err}")))?;
    let name = entry_path.to_string_lossy().to_string();
    let (module, eval_promise) = Module::declare(ctx.clone(), name.as_str(), source)
        .and_then(|decl| decl.eval())
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    drain_pending_jobs(ctx, state)?;
    let _: JsValue<'_> = eval_promise
        .finish()
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    module
        .namespace()
        .map_err(|err| map_runtime_error(state, ctx, err))
}

pub(in crate::adapters::runner::embedded_js) fn build_delegate_object<'js>(
    ctx: &Ctx<'js>,
    host: &Object<'js>,
    driver_ns: &Object<'js>,
    source_val: &JsValue<'js>,
    target_driver_id: &str,
) -> rquickjs::Result<Object<'js>> {
    let delegate = Object::new(ctx.clone())?;
    let host_clone = host.clone();
    let driver_ns_clone = driver_ns.clone();
    let source_clone = source_val.clone();
    let target_id = target_driver_id.to_string();

    let host_for_desc = host.clone();
    let driver_ns_for_desc = driver_ns.clone();
    let target_id_for_desc = target_driver_id.to_string();
    delegate.set(
        "readNativeDescriptor",
        Func::from(
            move |ctx: Ctx<'js>,
                  native_session_id: String,
                  options: Opt<JsValue<'js>>|
                  -> rquickjs::Result<JsValue<'js>> {
                let trimmed = native_session_id.trim();
                if trimmed.is_empty() {
                    return Ok(JsValue::new_null(ctx));
                }
                let Ok(desc_fn) =
                    driver_ns_for_desc.get::<_, Function<'js>>("readNativeDescriptor")
                else {
                    return Ok(JsValue::new_null(ctx));
                };
                let ref_obj = Object::new(ctx.clone())?;
                ref_obj.set("nativeSessionId", trimmed)?;
                ref_obj.set("driverId", target_id_for_desc.as_str())?;
                if let Some(opts) = options.0 {
                    if let Some(opts_obj) = opts.as_object() {
                        for entry in opts_obj.props::<String, JsValue<'js>>() {
                            let (k, v) = entry?;
                            ref_obj.set(k.as_str(), v)?;
                        }
                    }
                }
                desc_fn.call((host_for_desc.clone(), ref_obj))
            },
        ),
    )?;

    delegate.set(
        "readNativeSession",
        Func::from(
            move |ctx: Ctx<'js>,
                  native_session_id: String,
                  options: Opt<JsValue<'js>>|
                  -> rquickjs::Result<JsValue<'js>> {
                let trimmed = native_session_id.trim();
                if trimmed.is_empty() {
                    return Err(value_bridge::js_err(
                        &ctx,
                        "delegate.readNativeSession requires a non-empty nativeSessionId",
                    ));
                }
                if let Ok(read_native_fn) =
                    driver_ns_clone.get::<_, Function<'js>>("readNativeSession")
                {
                    let ref_obj = Object::new(ctx.clone())?;
                    ref_obj.set("nativeSessionId", trimmed)?;
                    ref_obj.set("driverId", target_id.as_str())?;
                    if let Some(opts) = options.0 {
                        if let Some(opts_obj) = opts.as_object() {
                            for entry in opts_obj.props::<String, JsValue<'js>>() {
                                let (k, v) = entry?;
                                ref_obj.set(k.as_str(), v)?;
                            }
                        }
                    }
                    return read_native_fn.call((host_clone.clone(), ref_obj));
                }

                // Fallback to driver.readSession(host, source, { session_id, ...options }, ctx)
                let read_fn: Function<'js> = driver_ns_clone.get("readSession")?;
                let params_obj = Object::new(ctx.clone())?;
                params_obj.set("session_id", trimmed)?;
                if let Some(opts) = options.0 {
                    if let Some(opts_obj) = opts.as_object() {
                        for entry in opts_obj.props::<String, JsValue<'js>>() {
                            let (k, v) = entry?;
                            params_obj.set(k.as_str(), v)?;
                        }
                    }
                }
                let driver_ctx = Object::new(ctx.clone())?;
                driver_ctx.set("method", "read_session")?;
                driver_ctx.set("adapter_id", target_id.as_str())?;
                driver_ctx.set("delegated", true)?;
                read_fn.call((
                    host_clone.clone(),
                    source_clone.clone(),
                    params_obj,
                    driver_ctx,
                ))
            },
        ),
    )?;
    Ok(delegate)
}

pub(in crate::adapters::runner::embedded_js) fn force_session_attribution(
    raw_session: &mut JsonValue,
    target_driver_id: &str,
    wrapper_id: &str,
    warnings: &mut Vec<String>,
) {
    if let Some(obj) = raw_session.as_object_mut() {
        if let Some(claimed) = obj.get("adapter_id").and_then(JsonValue::as_str) {
            if claimed != target_driver_id {
                warnings.push(format!(
                    "wrapper {wrapper_id} emitted adapter_id={claimed}; forced to target driver {target_driver_id}"
                ));
            }
        }
        obj.insert(
            "adapter_id".to_string(),
            JsonValue::String(target_driver_id.to_string()),
        );
    }
}

pub(in crate::adapters::runner::embedded_js) fn merge_driver_and_wrapper_outputs(
    method: &str,
    target_driver_id: &str,
    driver_manifest: &ConversationAdapterManifest,
    driver_output: JsonValue,
    wrapper_outputs: Vec<(String, JsonValue)>,
    mut warnings: Vec<String>,
) -> InfraResult<(ExternalAdapterRunResult, Vec<AttributedSession>)> {
    let mut base = build_run_result(method, driver_output, Some(driver_manifest), Vec::new())?;
    let mut seen_descriptor_ids: HashSet<String> = base
        .session_descriptors
        .iter()
        .map(|d| d.external_id.clone())
        .collect();
    let mut seen_session_ids: HashSet<String> = base
        .sessions
        .iter()
        .map(|s| s.external_id.clone())
        .collect();
    let mut attributed_sessions: Vec<AttributedSession> = base
        .sessions
        .iter()
        .cloned()
        .map(|session| AttributedSession {
            adapter_id: target_driver_id.to_string(),
            session,
        })
        .collect();

    for (wrapper_id, output) in wrapper_outputs {
        match method {
            "list_sessions" => {
                if let Some(descriptors) = output.get("descriptors").and_then(JsonValue::as_array) {
                    for descriptor in descriptors {
                        let parsed = parse_adapter_session_descriptor_item(descriptor.clone())?;
                        if !seen_descriptor_ids.insert(parsed.external_id.clone()) {
                            continue;
                        }
                        base.item_count += 1;
                        base.session_descriptors.push(parsed);
                    }
                }
                if output
                    .get("snapshot_complete")
                    .and_then(JsonValue::as_bool)
                    .unwrap_or(false)
                {
                    base.snapshot_complete = true;
                }
            }
            "read_session" => {
                if let Some(raw_sessions) = output.get("sessions").and_then(JsonValue::as_array) {
                    for raw_session in raw_sessions {
                        let mut patched = raw_session.clone();
                        force_session_attribution(
                            &mut patched,
                            target_driver_id,
                            &wrapper_id,
                            &mut warnings,
                        );
                        let mut session: NormalizedConversationSession =
                            serde_json::from_value(patched).map_err(InfraError::external)?;
                        if !seen_session_ids.insert(session.external_id.clone()) {
                            continue;
                        }
                        base.item_count += 1;
                        base.legacy_cards_upgraded +=
                            validate_normalized_session(&mut session, Some(driver_manifest))?;
                        attributed_sessions.push(AttributedSession {
                            adapter_id: target_driver_id.to_string(),
                            session: session.clone(),
                        });
                        base.sessions.push(session);
                    }
                }
                if let Some(raw_skipped) =
                    output.get("skipped_sessions").and_then(JsonValue::as_array)
                {
                    for raw in raw_skipped {
                        base.item_count += 1;
                        base.skipped_sessions
                            .push(parse_adapter_skipped_session_item(raw.clone())?);
                    }
                }
            }
            _ => {}
        }
    }

    base.warning_count = warnings.len();
    base.warnings = warnings;
    Ok((base, attributed_sessions))
}

fn run_wrapped_embedded_js_blocking(
    request: WrappedDriverRequest,
    cancellation: Option<CancellationToken>,
    progress: Option<ExternalAdapterProgressListener>,
) -> InfraResult<WrappedRunResult> {
    if cancellation
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        return Err(InfraError::Cancelled(
            "conversation sync cancelled".to_string(),
        ));
    }
    ensure_not_wrapper_stream_id(&request.driver_manifest.id, Some(&request.driver_manifest))?;
    let target_driver_id = request.driver_manifest.id.clone();

    let driver_root = fs::canonicalize(&request.driver_dir).map_err(|err| {
        InfraError::external(format!(
            "invalid driver directory {}: {err}",
            request.driver_dir.display()
        ))
    })?;

    // Sort wrappers deterministically by ID so claim & output order never fluctuates.
    let mut sorted_wrappers = request.wrappers;
    sorted_wrappers.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    let mut wrapper_roots = Vec::with_capacity(sorted_wrappers.len());
    let mut active_wrapper_ids = Vec::with_capacity(sorted_wrappers.len());
    for wrapper in &mut sorted_wrappers {
        validate_manifest_shape(&wrapper.manifest)?;
        let canonical = fs::canonicalize(&wrapper.manifest_dir).map_err(|err| {
            InfraError::external(format!(
                "invalid wrapper directory {}: {err}",
                wrapper.manifest_dir.display()
            ))
        })?;
        wrapper.manifest_dir = canonical.clone();
        wrapper_roots.push(canonical);
        active_wrapper_ids.push(wrapper.manifest.id.clone());
    }

    let cleaning_root = if matches!(request.method.as_str(), "read_session" | "list_sessions") {
        Some(resolve_cleaning_root_for_driver(
            request.cleaning_dir.as_deref(),
            Some(&driver_root),
        )?)
    } else {
        None
    };
    let protocol_profile = if request.method == "read_session" {
        load_driver_protocol_profile(&driver_root)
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

    let wrapper_refs: Vec<(PathBuf, Option<&ConversationAdapterManifest>)> = sorted_wrappers
        .iter()
        .map(|w| (w.manifest_dir.clone(), Some(&w.manifest)))
        .collect();
    let allowed_roots = super::read_roots::resolve_allowed_read_roots(
        &driver_root,
        Some(&request.driver_manifest),
        &wrapper_refs,
        &request.source,
        &request.allowed_roots,
    );

    let warnings = Arc::new(Mutex::new(Vec::<String>::new()));
    let deadline = Instant::now() + request.timeout;

    let runtime = Runtime::new()
        .map_err(|err| InfraError::external(format!("failed to create QuickJS runtime: {err}")))?;
    runtime.set_memory_limit(if request.memory_limit_bytes == 0 {
        DEFAULT_MEMORY_LIMIT_BYTES
    } else {
        request.memory_limit_bytes
    });
    runtime.set_max_stack_size(if request.max_stack_size_bytes == 0 {
        DEFAULT_MAX_STACK_SIZE_BYTES
    } else {
        request.max_stack_size_bytes
    });

    let deadline_state = Arc::new(Mutex::new(deadline));
    let interrupt_cancel = cancellation.clone();
    let interrupt_deadline = deadline_state.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        let now_past = interrupt_deadline
            .lock()
            .map(|d| Instant::now() >= *d)
            .unwrap_or(true);
        now_past
            || interrupt_cancel
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
    })));
    runtime.set_loader(
        SandboxModuleResolver {
            adapter_root: Some(driver_root.clone()),
            cleaning_root: cleaning_root.clone(),
            wrapper_roots: wrapper_roots.clone(),
        },
        SandboxModuleLoader {
            adapter_root: Some(driver_root.clone()),
            cleaning_root: cleaning_root.clone(),
            wrapper_roots: wrapper_roots.clone(),
        },
    );

    let state = value_bridge::SandboxHostState::new(
        Arc::new(allowed_roots),
        warnings.clone(),
        progress,
        deadline_state,
        cancellation.clone(),
    );

    let context = Context::full(&runtime)
        .map_err(|err| InfraError::external(format!("failed to create QuickJS context: {err}")))?;

    let (claimed_native_ids, driver_output, wrapper_outputs) = context.with(|ctx| {
        let _ = ctx.globals().remove("eval");
        let host = build_host_object(&ctx, &state)?;
        let driver_ns =
            load_es_module(&ctx, &state, &driver_root, &request.driver_entry, "driver")?;
        let js_source = value_bridge::json_to_js(&ctx, &request.source)
            .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        let mut wrapper_namespaces = Vec::with_capacity(sorted_wrappers.len());
        for wrapper in &sorted_wrappers {
            let w_ns = load_es_module(
                &ctx,
                &state,
                &wrapper.manifest_dir,
                &wrapper.entry,
                &format!("wrapper {}", wrapper.manifest.id),
            )?;
            wrapper_namespaces.push((wrapper, w_ns));
        }

        // Phase 1: Collect claimed native IDs from every active wrapper.
        let mut claimed = BTreeSet::new();
        let mut claims_by_wrapper: Vec<BTreeSet<String>> =
            Vec::with_capacity(wrapper_namespaces.len());
        for (wrapper, w_ns) in &wrapper_namespaces {
            let mut own = BTreeSet::new();
            if let Ok(collect_fn) = w_ns.get::<_, Function<'_>>("collectClaimedNativeIds") {
                let raw_claimed: JsValue<'_> = collect_fn
                    .call((host.clone(), target_driver_id.as_str(), js_source.clone()))
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                drain_pending_jobs(&ctx, &state)?;
                let json_claimed = value_bridge::js_to_json(&ctx, raw_claimed)
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                if let Some(arr) = json_claimed.as_array() {
                    for item in arr {
                        if let Some(id) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            own.insert(id.to_string());
                            claimed.insert(id.to_string());
                        }
                    }
                } else if !json_claimed.is_null() {
                    return Err(InfraError::external(format!(
                        "wrapper {} collectClaimedNativeIds must return an array of strings",
                        wrapper.manifest.id
                    )));
                }
            }
            claims_by_wrapper.push(own);
        }

        // Phase 2: Invoke the native driver with claimed native IDs for deduplication.
        let claimed_vec: Vec<String> = claimed.iter().cloned().collect();
        let mut driver_params = request.params.clone();
        if let Some(obj) = driver_params.as_object_mut() {
            obj.insert("claimed_native_ids".to_string(), json!(claimed_vec));
        } else {
            driver_params = json!({ "claimed_native_ids": claimed_vec });
        }
        let driver_ctx = value_bridge::json_to_js(
            &ctx,
            &json!({
                "method": request.method,
                "adapter_id": target_driver_id,
                "manifest_dir": driver_root.to_string_lossy(),
                "claimed_native_ids": claimed_vec,
            }),
        )
        .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        let driver_json = match request.method.as_str() {
            "list_sessions" => {
                let func: Function<'_> = driver_ns
                    .get("listSessions")
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                let res: JsValue<'_> = func
                    .call((host.clone(), js_source.clone(), driver_ctx))
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                if let (Some(cr), Some(obj)) = (cleaning_root.as_deref(), res.as_object()) {
                    maybe_append_descriptor_policy_fingerprints(
                        &ctx,
                        &state,
                        obj,
                        cr,
                        continuation_override.as_ref(),
                    )?;
                }
                drain_pending_jobs(&ctx, &state)?;
                value_bridge::js_to_json(&ctx, res)
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?
            }
            "read_session" => {
                let func: Function<'_> = driver_ns
                    .get("readSession")
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                let js_params = value_bridge::json_to_js(&ctx, &driver_params)
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                let res: JsValue<'_> = func
                    .call((host.clone(), js_source.clone(), js_params, driver_ctx))
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                if let (Some(cr), Some(obj)) = (cleaning_root.as_deref(), res.as_object()) {
                    let append_fp = obj
                        .get::<_, Option<bool>>("append_policy_fingerprint")
                        .ok()
                        .flatten()
                        .unwrap_or(false);
                    chain_cleaning_pipeline(
                        &ctx,
                        &state,
                        &driver_ns,
                        obj,
                        cr,
                        &target_driver_id,
                        protocol_profile.as_ref(),
                        continuation_override.as_ref(),
                        append_fp,
                    )?;
                }
                drain_pending_jobs(&ctx, &state)?;
                value_bridge::js_to_json(&ctx, res)
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?
            }
            other => {
                return Err(InfraError::external(format!(
                    "unsupported wrapped embedded JS method: {other}"
                )));
            }
        };

        // Phase 3: Invoke each active wrapper with controlled delegate.readNativeSession.
        let mut wrapper_results = Vec::with_capacity(wrapper_namespaces.len());
        let delegate =
            build_delegate_object(&ctx, &host, &driver_ns, &js_source, &target_driver_id)
                .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        for (wrapper_idx, (wrapper, w_ns)) in wrapper_namespaces.iter().enumerate() {
            let own_claimed_vec: Vec<String> =
                claims_by_wrapper[wrapper_idx].iter().cloned().collect();
            let mut other_claimed = BTreeSet::new();
            for (other_idx, other_set) in claims_by_wrapper.iter().enumerate() {
                if other_idx != wrapper_idx {
                    other_claimed.extend(other_set.iter().cloned());
                }
            }
            let other_claimed_vec: Vec<String> = other_claimed.into_iter().collect();
            let mut wrapper_ctx_json = json!({
                "method": request.method,
                "adapter_id": target_driver_id,
                "target_driver_id": target_driver_id,
                "wrapper_id": wrapper.manifest.id,
                "manifest_dir": wrapper.manifest_dir.to_string_lossy(),
                "claimed_native_ids": claimed_vec,
                "own_claimed_native_ids": own_claimed_vec,
                "other_claimed_native_ids": other_claimed_vec,
            });
            if let Ok(bindings_val) = driver_ns.get::<_, JsValue<'_>>("bindings") {
                if let Some(bindings_obj) = bindings_val.as_object() {
                    if let Ok(entry) =
                        bindings_obj.get::<_, JsValue<'_>>(wrapper.manifest.id.as_str())
                    {
                        if !entry.is_undefined() && !entry.is_null() {
                            if let Ok(b_json) = value_bridge::js_to_json(&ctx, entry) {
                                wrapper_ctx_json["binding"] = b_json.clone();
                                if wrapper.manifest.id == "t3code" {
                                    wrapper_ctx_json["t3codeBinding"] = b_json;
                                }
                            }
                        }
                    }
                }
            }
            if wrapper_ctx_json.get("binding").is_none() && wrapper.manifest.id == "t3code" {
                if let Ok(entry) = driver_ns.get::<_, JsValue<'_>>("t3codeBinding") {
                    if !entry.is_undefined() && !entry.is_null() {
                        if let Ok(b_json) = value_bridge::js_to_json(&ctx, entry) {
                            wrapper_ctx_json["binding"] = b_json.clone();
                            wrapper_ctx_json["t3codeBinding"] = b_json;
                        }
                    }
                }
            }
            let wrapper_ctx = value_bridge::json_to_js(&ctx, &wrapper_ctx_json)
                .map_err(|err| map_runtime_error(&state, &ctx, err))?;

            let w_val: JsValue<'_> = match request.method.as_str() {
                "list_sessions" => {
                    let Ok(func) = w_ns.get::<_, Function<'_>>("listSessions") else {
                        continue;
                    };
                    let res: JsValue<'_> = func
                        .call((
                            host.clone(),
                            js_source.clone(),
                            delegate.clone(),
                            wrapper_ctx,
                        ))
                        .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                    if let (Some(cr), Some(obj)) = (cleaning_root.as_deref(), res.as_object()) {
                        maybe_append_descriptor_policy_fingerprints(
                            &ctx,
                            &state,
                            obj,
                            cr,
                            continuation_override.as_ref(),
                        )?;
                    }
                    res
                }
                "read_session" => {
                    let Ok(func) = w_ns.get::<_, Function<'_>>("readSession") else {
                        continue;
                    };
                    let js_params = value_bridge::json_to_js(&ctx, &request.params)
                        .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                    let res: JsValue<'_> = func
                        .call((
                            host.clone(),
                            js_source.clone(),
                            js_params,
                            delegate.clone(),
                            wrapper_ctx,
                        ))
                        .map_err(|err| map_runtime_error(&state, &ctx, err))?;
                    if let (Some(cr), Some(obj)) = (cleaning_root.as_deref(), res.as_object()) {
                        let append_fp = obj
                            .get::<_, Option<bool>>("append_policy_fingerprint")
                            .ok()
                            .flatten()
                            .unwrap_or(false);
                        chain_cleaning_pipeline(
                            &ctx,
                            &state,
                            &driver_ns,
                            obj,
                            cr,
                            &target_driver_id,
                            protocol_profile.as_ref(),
                            continuation_override.as_ref(),
                            append_fp,
                        )?;
                    }
                    res
                }
                _ => continue,
            };
            drain_pending_jobs(&ctx, &state)?;
            let w_json = value_bridge::js_to_json(&ctx, w_val)
                .map_err(|err| map_runtime_error(&state, &ctx, err))?;
            wrapper_results.push((wrapper.manifest.id.clone(), w_json));
        }

        Ok::<_, InfraError>((claimed, driver_json, wrapper_results))
    })?;

    let collected_warnings = warnings.lock().map(|g| g.clone()).unwrap_or_default();
    let (run_result, attributed_sessions) = merge_driver_and_wrapper_outputs(
        &request.method,
        &target_driver_id,
        &request.driver_manifest,
        driver_output,
        wrapper_outputs,
        collected_warnings,
    )?;

    Ok(WrappedRunResult {
        target_driver_id,
        active_wrapper_ids,
        claimed_native_ids,
        run_result,
        attributed_sessions,
    })
}

#[cfg(test)]
#[path = "wrapper_orchestrator_tests.rs"]
mod tests;
