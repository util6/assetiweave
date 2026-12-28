//! Single-source warm QuickJS sync session (ADR-0030).
//!
//! Keeps one QuickJS `Runtime` + `Context` + pooled read-only SQLite connections alive
//! on a dedicated worker thread across `list_sessions` and all `read_session` calls of
//! one source sync, while isolating per-session failures by rebuilding the runtime on error.

use super::wrapper_orchestrator::{
    build_delegate_object, force_session_attribution, load_es_module,
    merge_driver_and_wrapper_outputs, ActiveWrapperPackage,
};
use super::{
    build_host_object, cleaning_runtime, drain_pending_jobs, load_driver_protocol_profile,
    map_runtime_error, read_roots, resolve_cleaning_root_for_driver, value_bridge,
    wrappers_runtime, SandboxModuleLoader, SandboxModuleResolver, CLEANING_CONTINUATION_POLICY_REL,
    CLEANING_PIPELINE_ENTRY, DEFAULT_MAX_STACK_SIZE_BYTES, DEFAULT_MEMORY_LIMIT_BYTES,
};
use crate::adapters::runner::external_manifest::ensure_not_wrapper_stream_adapter_id;
use crate::adapters::runner::external_reader::ExternalAdapterProgressListener;
use crate::adapters::runner::types::{ConversationAdapterManifest, ExternalAdapterRunResult};
use asset_core::contracts::{InfraError, InfraResult};
use rquickjs::{
    Array, Context, Ctx, Function, Module, Object, Persistent, Runtime, Value as JsValue,
};
use serde_json::{json, Value as JsonValue};
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct SyncSessionConfig {
    pub manifest_dir: PathBuf,
    pub entry: String,
    pub manifest: ConversationAdapterManifest,
    pub source: JsonValue,
    pub cleaning_dir: Option<PathBuf>,
    pub wrappers_dir: Option<PathBuf>,
    pub continuation_rules_override: Option<JsonValue>,
    pub memory_limit_bytes: usize,
    pub max_stack_size_bytes: usize,
    pub cancellation: Option<CancellationToken>,
    pub progress: Option<ExternalAdapterProgressListener>,
}

struct SessionCall {
    method: String,
    params: JsonValue,
    timeout: Duration,
    reply: oneshot::Sender<InfraResult<ExternalAdapterRunResult>>,
}

pub struct EmbeddedJsSyncSession {
    tx: mpsc::SyncSender<SessionCall>,
}

impl EmbeddedJsSyncSession {
    pub fn spawn(config: SyncSessionConfig) -> InfraResult<Self> {
        ensure_not_wrapper_stream_adapter_id(&config.manifest.id)?;
        let (tx, rx) = mpsc::sync_channel::<SessionCall>(1);
        thread::Builder::new()
            .name(format!("aiw-js-{}", config.manifest.id))
            .spawn(move || worker_loop(config, rx))
            .map_err(|err| {
                InfraError::external(format!("failed to spawn JS sync worker: {err}"))
            })?;
        Ok(Self { tx })
    }

    pub async fn call(
        &self,
        method: String,
        params: JsonValue,
        timeout: Duration,
    ) -> InfraResult<ExternalAdapterRunResult> {
        let (reply_tx, reply_rx) = oneshot::channel();
        let msg = SessionCall {
            method,
            params,
            timeout,
            reply: reply_tx,
        };
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || tx.send(msg))
            .await
            .map_err(|err| InfraError::external(format!("JS sync send join error: {err}")))?
            .map_err(|_| InfraError::external("JS sync worker exited unexpectedly".to_string()))?;
        reply_rx
            .await
            .map_err(|_| InfraError::external("JS sync worker dropped response".to_string()))?
    }
}

struct CachedClaims {
    collected: bool,
    all_claimed: BTreeSet<String>,
    by_wrapper: Vec<(String, BTreeSet<String>)>,
    wrapper_descriptor_ids: std::collections::HashMap<String, usize>,
}

/// Drop order invariant: `rquickjs::Value::drop` calls `JS_FreeValue` on the owning
/// context/runtime, so every `Persistent<...>` handle (including `overlay_wrappers`)
/// MUST be declared before `context: Context`, and `context` MUST be declared before
/// `_runtime: Runtime` (strictly last).
struct WarmRuntime {
    driver_ns: Persistent<Object<'static>>,
    host_obj: Persistent<Object<'static>>,
    source_js: Persistent<JsValue<'static>>,
    delegate_js: Persistent<Object<'static>>,
    clean_fn: Option<Persistent<Function<'static>>>,
    append_fp_fn: Option<Persistent<Function<'static>>>,
    before_clean_fn: Option<Persistent<Function<'static>>>,
    after_clean_fn: Option<Persistent<Function<'static>>>,
    overlay_wrappers: Vec<LoadedOverlayWrapper>,
    state: value_bridge::SandboxHostState,
    warnings: Arc<Mutex<Vec<String>>>,
    driver_root: PathBuf,
    protocol_profile: Option<JsonValue>,
    continuation_override: Option<JsonValue>,
    target_driver_id: String,
    context: Context,
    _runtime: Runtime,
}

struct LoadedOverlayWrapper {
    id: String,
    manifest_dir: PathBuf,
    ns: Persistent<Object<'static>>,
    binding_json: Option<JsonValue>,
}

fn load_module_export_fn<'js>(
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
    root: &Path,
    entry_rel: &str,
    export_name: &str,
    label: &str,
) -> InfraResult<Function<'js>> {
    let entry_path = fs::canonicalize(root.join(entry_rel))
        .map_err(|err| InfraError::external(format!("{label} not found ({entry_rel}): {err}")))?;
    if !entry_path.starts_with(root) {
        return Err(InfraError::external(format!(
            "{label} escapes root directory: {entry_rel}"
        )));
    }
    let source = fs::read_to_string(&entry_path)
        .map_err(|err| InfraError::external(format!("failed reading {label}: {err}")))?;
    let name = entry_path.to_string_lossy().to_string();
    let (module, eval_promise) = Module::declare(ctx.clone(), name.as_str(), source)
        .and_then(|decl| decl.eval())
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    drain_pending_jobs(ctx, state)?;
    let _: JsValue<'_> = eval_promise
        .finish()
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    let ns = module
        .namespace()
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    ns.get(export_name)
        .map_err(|err| map_runtime_error(state, ctx, err))
}

fn extract_wrapper_binding_json<'js>(
    ctx: &Ctx<'js>,
    driver_ns: &Object<'js>,
    wrapper_id: &str,
) -> Option<JsonValue> {
    if let Ok(bindings_val) = driver_ns.get::<_, JsValue<'_>>("bindings") {
        if let Some(bindings_obj) = bindings_val.as_object() {
            if let Ok(entry) = bindings_obj.get::<_, JsValue<'_>>(wrapper_id) {
                if !entry.is_undefined() && !entry.is_null() {
                    if let Ok(json) = value_bridge::js_to_json(ctx, entry) {
                        return Some(json);
                    }
                }
            }
        }
    }
    if wrapper_id == "t3code" {
        if let Ok(entry) = driver_ns.get::<_, JsValue<'_>>("t3codeBinding") {
            if !entry.is_undefined() && !entry.is_null() {
                if let Ok(json) = value_bridge::js_to_json(ctx, entry) {
                    return Some(json);
                }
            }
        }
    }
    None
}

fn build_warm_runtime(
    config: &SyncSessionConfig,
    initial_timeout: Duration,
) -> InfraResult<WarmRuntime> {
    let target_driver_id = config.manifest.id.clone();
    let driver_root = fs::canonicalize(&config.manifest_dir).map_err(|err| {
        InfraError::external(format!(
            "invalid embedded JS adapter directory {}: {err}",
            config.manifest_dir.display()
        ))
    })?;
    let search_dirs =
        wrappers_runtime::default_wrapper_search_dirs(&driver_root, config.wrappers_dir.as_deref());
    let active_wrappers: Vec<ActiveWrapperPackage> =
        wrappers_runtime::discover_active_wrappers_for_driver_in_dirs(
            &target_driver_id,
            &search_dirs,
        )?;
    let wrapper_roots: Vec<PathBuf> = active_wrappers
        .iter()
        .map(|w| w.manifest_dir.clone())
        .collect();
    let wrapper_refs: Vec<(PathBuf, Option<&ConversationAdapterManifest>)> = active_wrappers
        .iter()
        .map(|w| (w.manifest_dir.clone(), Some(&w.manifest)))
        .collect();
    let allowed_roots = read_roots::resolve_allowed_read_roots(
        &driver_root,
        Some(&config.manifest),
        &wrapper_refs,
        &config.source,
        &[],
    );
    let cleaning_root =
        resolve_cleaning_root_for_driver(config.cleaning_dir.as_deref(), Some(&driver_root))?;
    let protocol_profile = load_driver_protocol_profile(&driver_root);
    let continuation_override = config
        .continuation_rules_override
        .clone()
        .or_else(cleaning_runtime::load_continuation_rules_override);

    let warnings = Arc::new(Mutex::new(Vec::<String>::new()));
    let deadline_state = Arc::new(Mutex::new(Instant::now() + initial_timeout));

    let runtime = Runtime::new()
        .map_err(|err| InfraError::external(format!("failed to create QuickJS runtime: {err}")))?;
    runtime.set_memory_limit(if config.memory_limit_bytes == 0 {
        DEFAULT_MEMORY_LIMIT_BYTES
    } else {
        config.memory_limit_bytes
    });
    runtime.set_max_stack_size(if config.max_stack_size_bytes == 0 {
        DEFAULT_MAX_STACK_SIZE_BYTES
    } else {
        config.max_stack_size_bytes
    });

    let interrupt_cancel = config.cancellation.clone();
    let interrupt_deadline = deadline_state.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        let past_deadline = interrupt_deadline
            .lock()
            .map(|d| Instant::now() >= *d)
            .unwrap_or(true);
        past_deadline
            || interrupt_cancel
                .as_ref()
                .is_some_and(CancellationToken::is_cancelled)
    })));
    runtime.set_loader(
        SandboxModuleResolver {
            adapter_root: Some(driver_root.clone()),
            cleaning_root: Some(cleaning_root.clone()),
            wrapper_roots: wrapper_roots.clone(),
        },
        SandboxModuleLoader {
            adapter_root: Some(driver_root.clone()),
            cleaning_root: Some(cleaning_root.clone()),
            wrapper_roots,
        },
    );

    let state = value_bridge::SandboxHostState::new(
        Arc::new(allowed_roots),
        warnings.clone(),
        config.progress.clone(),
        deadline_state,
        config.cancellation.clone(),
    );

    let context = Context::full(&runtime)
        .map_err(|err| InfraError::external(format!("failed to create QuickJS context: {err}")))?;

    let (
        driver_ns,
        host_obj,
        source_js,
        delegate_js,
        clean_fn,
        append_fp_fn,
        before_clean_fn,
        after_clean_fn,
        overlay_wrappers,
    ) = context.with(|ctx| -> InfraResult<_> {
        let _ = ctx.globals().remove("eval");
        let host = build_host_object(&ctx, &state)?;
        let driver_ns = load_es_module(&ctx, &state, &driver_root, &config.entry, "driver")?;
        let js_source = value_bridge::json_to_js(&ctx, &config.source)
            .map_err(|err| map_runtime_error(&state, &ctx, err))?;
        let delegate =
            build_delegate_object(&ctx, &host, &driver_ns, &js_source, &target_driver_id)
                .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        let clean_fn = load_module_export_fn(
            &ctx,
            &state,
            &cleaning_root,
            CLEANING_PIPELINE_ENTRY,
            "cleanSessions",
            "cleaning pipeline",
        )?;
        let append_fp_fn = load_module_export_fn(
            &ctx,
            &state,
            &cleaning_root,
            CLEANING_CONTINUATION_POLICY_REL,
            "appendPolicyFingerprint",
            "continuation policy",
        )?;
        let before_clean_fn: Option<Function<'_>> = driver_ns.get("beforeClean").ok();
        let after_clean_fn: Option<Function<'_>> = driver_ns.get("afterClean").ok();

        let mut overlay_wrappers = Vec::new();
        for wrapper in &active_wrappers {
            let w_ns = load_es_module(
                &ctx,
                &state,
                &wrapper.manifest_dir,
                &wrapper.entry,
                &format!("wrapper {}", wrapper.manifest.id),
            )?;
            // Distinguish ADE overlay wrappers from library-only wrappers (like `wrappers/web`)
            // by checking module exports — zero hardcoded wrapper IDs.
            let is_overlay = w_ns
                .get::<_, Function<'_>>("collectClaimedNativeIds")
                .is_ok()
                || w_ns.get::<_, Function<'_>>("listSessions").is_ok()
                || w_ns.get::<_, Function<'_>>("readSession").is_ok();
            if !is_overlay {
                continue;
            }
            let binding_json = extract_wrapper_binding_json(&ctx, &driver_ns, &wrapper.manifest.id);
            overlay_wrappers.push(LoadedOverlayWrapper {
                id: wrapper.manifest.id.clone(),
                manifest_dir: wrapper.manifest_dir.clone(),
                ns: Persistent::save(&ctx, w_ns),
                binding_json,
            });
        }

        Ok((
            Persistent::save(&ctx, driver_ns),
            Persistent::save(&ctx, host),
            Persistent::save(&ctx, js_source),
            Persistent::save(&ctx, delegate),
            Some(Persistent::save(&ctx, clean_fn)),
            Some(Persistent::save(&ctx, append_fp_fn)),
            before_clean_fn.map(|f| Persistent::save(&ctx, f)),
            after_clean_fn.map(|f| Persistent::save(&ctx, f)),
            overlay_wrappers,
        ))
    })?;

    Ok(WarmRuntime {
        _runtime: runtime,
        context,
        state,
        warnings,
        driver_root,
        driver_ns,
        host_obj,
        source_js,
        delegate_js,
        clean_fn,
        append_fp_fn,
        before_clean_fn,
        after_clean_fn,
        overlay_wrappers,
        protocol_profile,
        continuation_override,
        target_driver_id,
    })
}

fn build_wrapper_ctx_json(
    method: &str,
    target_driver_id: &str,
    wrapper: &LoadedOverlayWrapper,
    claimed_all: &[String],
    own_claimed: &[String],
    other_claimed: &[String],
) -> JsonValue {
    let mut obj = json!({
        "method": method,
        "adapter_id": target_driver_id,
        "target_driver_id": target_driver_id,
        "wrapper_id": wrapper.id,
        "manifest_dir": wrapper.manifest_dir.to_string_lossy(),
        "claimed_native_ids": claimed_all,
        "own_claimed_native_ids": own_claimed,
        "other_claimed_native_ids": other_claimed,
    });
    if let Some(binding) = &wrapper.binding_json {
        obj["binding"] = binding.clone();
        if wrapper.id == "t3code" {
            obj["t3codeBinding"] = binding.clone();
        }
    }
    obj
}

fn apply_policy_fp_with_fn<'js>(
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
    append_fn: &Function<'js>,
    result_obj: &Object<'js>,
    continuation_override: Option<&JsonValue>,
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
    let policy_opts = value_bridge::json_to_js(
        ctx,
        &json!({ "continuationRulesOverride": continuation_override }),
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

fn apply_hook<'js>(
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

#[allow(clippy::too_many_arguments)]
fn chain_precompiled_cleaning<'js>(
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
    clean_fn: &Function<'js>,
    before_fn: Option<&Function<'js>>,
    after_fn: Option<&Function<'js>>,
    result_obj: &Object<'js>,
    adapter_prefix: &str,
    protocol_profile: Option<&JsonValue>,
    continuation_override: Option<&JsonValue>,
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
    let append_fp = result_obj
        .get::<_, Option<bool>>("append_policy_fingerprint")
        .ok()
        .flatten()
        .unwrap_or(false);
    let hook_ctx = value_bridge::json_to_js(ctx, &json!({ "adapterPrefix": adapter_prefix }))
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    let after_before = match before_fn {
        Some(f) => apply_hook(ctx, state, f, sessions_arr, &hook_ctx)?,
        None => sessions_arr.clone(),
    };
    let clean_options = value_bridge::json_to_js(
        ctx,
        &json!({
            "adapterPrefix": adapter_prefix,
            "protocolProfile": protocol_profile,
            "continuationRulesOverride": continuation_override,
            "appendPolicyFingerprint": append_fp,
        }),
    )
    .map_err(|err| map_runtime_error(state, ctx, err))?;
    let cleaned_val: JsValue<'_> = clean_fn
        .call((after_before, clean_options))
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    let final_sessions = match (after_fn, cleaned_val.as_array()) {
        (Some(f), Some(arr)) => apply_hook(ctx, state, f, arr, &hook_ctx)?.into_value(),
        _ => cleaned_val,
    };
    result_obj
        .set("sessions", final_sessions)
        .map_err(|err| map_runtime_error(state, ctx, err))?;
    Ok(())
}

fn collect_claims(warm: &WarmRuntime, claims: &mut CachedClaims, method: &str) -> InfraResult<()> {
    if claims.collected || warm.overlay_wrappers.is_empty() {
        claims.collected = true;
        return Ok(());
    }
    let mut all_claimed = BTreeSet::new();
    let mut by_wrapper = Vec::with_capacity(warm.overlay_wrappers.len());

    warm.context.with(|ctx| -> InfraResult<()> {
        let host = warm
            .host_obj
            .clone()
            .restore(&ctx)
            .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
        let js_source = warm
            .source_js
            .clone()
            .restore(&ctx)
            .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
        for wrapper in &warm.overlay_wrappers {
            let mut own = BTreeSet::new();
            let w_ns = wrapper
                .ns
                .clone()
                .restore(&ctx)
                .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
            if let Ok(collect_fn) = w_ns.get::<_, Function<'_>>("collectClaimedNativeIds") {
                let w_ctx_json =
                    build_wrapper_ctx_json(method, &warm.target_driver_id, wrapper, &[], &[], &[]);
                let w_ctx = value_bridge::json_to_js(&ctx, &w_ctx_json)
                    .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
                let raw: JsValue<'_> = collect_fn
                    .call((
                        host.clone(),
                        warm.target_driver_id.as_str(),
                        js_source.clone(),
                        w_ctx,
                    ))
                    .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
                drain_pending_jobs(&ctx, &warm.state)?;
                let parsed = value_bridge::js_to_json(&ctx, raw)
                    .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
                if let Some(arr) = parsed.as_array() {
                    for item in arr {
                        if let Some(id) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                            own.insert(id.to_string());
                            all_claimed.insert(id.to_string());
                        }
                    }
                }
            }
            by_wrapper.push((wrapper.id.clone(), own));
        }
        Ok(())
    })?;
    claims.all_claimed = all_claimed;
    claims.by_wrapper = by_wrapper;
    claims.collected = true;
    Ok(())
}

fn execute_on_warm(
    warm: &WarmRuntime,
    config: &SyncSessionConfig,
    claims: &mut CachedClaims,
    method: &str,
    params: &JsonValue,
    timeout: Duration,
) -> InfraResult<ExternalAdapterRunResult> {
    if config
        .cancellation
        .as_ref()
        .is_some_and(CancellationToken::is_cancelled)
    {
        return Err(InfraError::Cancelled(
            "conversation sync cancelled".to_string(),
        ));
    }
    warm.state.reset_deadline(timeout);
    if let Ok(mut guard) = warm.warnings.lock() {
        guard.clear();
    }
    if matches!(method, "list_sessions" | "read_session") {
        collect_claims(warm, claims, method)?;
    }

    let claimed_vec: Vec<String> = claims.all_claimed.iter().cloned().collect();
    let requested_id = params
        .get("session_id")
        .and_then(JsonValue::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    // Smart ownership routing for single-session read_session calls so unrelated wrappers/drivers stay idle.
    let (run_driver, target_wrapper_indices): (bool, Vec<usize>) =
        if method == "read_session" && !warm.overlay_wrappers.is_empty() {
            if let Some(req_id) = requested_id {
                let req_lower = req_id.to_ascii_lowercase();
                if let Some(&w_idx) = claims.wrapper_descriptor_ids.get(&req_lower) {
                    (false, vec![w_idx])
                } else if req_id.starts_with("t3code:") {
                    let indices = warm
                        .overlay_wrappers
                        .iter()
                        .enumerate()
                        .filter(|(_, w)| w.id == "t3code")
                        .map(|(idx, _)| idx)
                        .collect();
                    (false, indices)
                } else if !claims.collected {
                    (true, (0..warm.overlay_wrappers.len()).collect())
                } else {
                    (true, Vec::new())
                }
            } else {
                (true, (0..warm.overlay_wrappers.len()).collect())
            }
        } else {
            (true, (0..warm.overlay_wrappers.len()).collect())
        };

    let (driver_json, wrapper_outputs) = warm.context.with(|ctx| -> InfraResult<_> {
        let host = warm
            .host_obj
            .clone()
            .restore(&ctx)
            .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
        let driver_ns = warm
            .driver_ns
            .clone()
            .restore(&ctx)
            .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
        let js_source = warm
            .source_js
            .clone()
            .restore(&ctx)
            .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
        let delegate = warm
            .delegate_js
            .clone()
            .restore(&ctx)
            .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
        let clean_fn = warm
            .clean_fn
            .as_ref()
            .map(|p| p.clone().restore(&ctx))
            .transpose()
            .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
        let append_fp_fn = warm
            .append_fp_fn
            .as_ref()
            .map(|p| p.clone().restore(&ctx))
            .transpose()
            .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
        let before_fn = warm
            .before_clean_fn
            .as_ref()
            .map(|p| p.clone().restore(&ctx))
            .transpose()
            .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
        let after_fn = warm
            .after_clean_fn
            .as_ref()
            .map(|p| p.clone().restore(&ctx))
            .transpose()
            .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;

        let driver_json = if run_driver {
            let mut driver_params = params.clone();
            if let Some(obj) = driver_params.as_object_mut() {
                obj.insert("claimed_native_ids".to_string(), json!(claimed_vec));
            } else {
                driver_params = json!({ "claimed_native_ids": claimed_vec });
            }
            let driver_ctx = value_bridge::json_to_js(
                &ctx,
                &json!({
                    "method": method,
                    "adapter_id": warm.target_driver_id,
                    "manifest_dir": warm.driver_root.to_string_lossy(),
                    "claimed_native_ids": claimed_vec,
                }),
            )
            .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;

            let res: JsValue<'_> = match method {
                "list_sessions" => {
                    let func: Function<'_> = driver_ns
                        .get("listSessions")
                        .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
                    let out: JsValue<'_> = func
                        .call((host.clone(), js_source.clone(), driver_ctx))
                        .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
                    if let (Some(fp_fn), Some(obj)) = (append_fp_fn.as_ref(), out.as_object()) {
                        apply_policy_fp_with_fn(
                            &ctx,
                            &warm.state,
                            fp_fn,
                            obj,
                            warm.continuation_override.as_ref(),
                        )?;
                    }
                    out
                }
                "read_session" => {
                    let func: Function<'_> = driver_ns
                        .get("readSession")
                        .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
                    let js_params = value_bridge::json_to_js(&ctx, &driver_params)
                        .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
                    let out: JsValue<'_> = func
                        .call((host.clone(), js_source.clone(), js_params, driver_ctx))
                        .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
                    if let (Some(c_fn), Some(obj)) = (clean_fn.as_ref(), out.as_object()) {
                        chain_precompiled_cleaning(
                            &ctx,
                            &warm.state,
                            c_fn,
                            before_fn.as_ref(),
                            after_fn.as_ref(),
                            obj,
                            &warm.target_driver_id,
                            warm.protocol_profile.as_ref(),
                            warm.continuation_override.as_ref(),
                        )?;
                    }
                    out
                }
                "probe" => {
                    let func: Function<'_> = driver_ns
                        .get("probe")
                        .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
                    func.call((host.clone(), driver_ctx))
                        .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?
                }
                other => {
                    return Err(InfraError::external(format!(
                        "unsupported embedded JS method: {other}"
                    )));
                }
            };
            drain_pending_jobs(&ctx, &warm.state)?;
            value_bridge::js_to_json(&ctx, res)
                .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?
        } else {
            json!({ "sessions": [], "skipped_sessions": [], "descriptors": [] })
        };

        let mut wrapper_outputs = Vec::new();
        for w_idx in target_wrapper_indices {
            let wrapper = &warm.overlay_wrappers[w_idx];
            let w_ns = wrapper
                .ns
                .clone()
                .restore(&ctx)
                .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
            let own_vec: Vec<String> = claims
                .by_wrapper
                .get(w_idx)
                .map(|(_, s)| s.iter().cloned().collect())
                .unwrap_or_default();
            let mut other_set = HashSet::new();
            for (idx, (_, s)) in claims.by_wrapper.iter().enumerate() {
                if idx != w_idx {
                    other_set.extend(s.iter().cloned());
                }
            }
            let other_vec: Vec<String> = other_set.into_iter().collect();
            let w_ctx_json = build_wrapper_ctx_json(
                method,
                &warm.target_driver_id,
                wrapper,
                &claimed_vec,
                &own_vec,
                &other_vec,
            );
            let w_ctx = value_bridge::json_to_js(&ctx, &w_ctx_json)
                .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;

            let w_res: JsValue<'_> = match method {
                "list_sessions" => {
                    let Ok(func) = w_ns.get::<_, Function<'_>>("listSessions") else {
                        continue;
                    };
                    let out: JsValue<'_> = func
                        .call((host.clone(), js_source.clone(), delegate.clone(), w_ctx))
                        .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
                    if let (Some(fp_fn), Some(obj)) = (append_fp_fn.as_ref(), out.as_object()) {
                        apply_policy_fp_with_fn(
                            &ctx,
                            &warm.state,
                            fp_fn,
                            obj,
                            warm.continuation_override.as_ref(),
                        )?;
                    }
                    out
                }
                "read_session" => {
                    let Ok(func) = w_ns.get::<_, Function<'_>>("readSession") else {
                        continue;
                    };
                    let js_params = value_bridge::json_to_js(&ctx, params)
                        .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
                    let out: JsValue<'_> = func
                        .call((
                            host.clone(),
                            js_source.clone(),
                            js_params,
                            delegate.clone(),
                            w_ctx,
                        ))
                        .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
                    if let (Some(c_fn), Some(obj)) = (clean_fn.as_ref(), out.as_object()) {
                        chain_precompiled_cleaning(
                            &ctx,
                            &warm.state,
                            c_fn,
                            before_fn.as_ref(),
                            after_fn.as_ref(),
                            obj,
                            &warm.target_driver_id,
                            warm.protocol_profile.as_ref(),
                            warm.continuation_override.as_ref(),
                        )?;
                    }
                    out
                }
                _ => continue,
            };
            drain_pending_jobs(&ctx, &warm.state)?;
            let mut w_json = value_bridge::js_to_json(&ctx, w_res)
                .map_err(|e| map_runtime_error(&warm.state, &ctx, e))?;
            if let Some(arr) = w_json.get_mut("sessions").and_then(JsonValue::as_array_mut) {
                let mut local_warnings = Vec::new();
                for session in arr {
                    force_session_attribution(
                        session,
                        &warm.target_driver_id,
                        &wrapper.id,
                        &mut local_warnings,
                    );
                }
                if !local_warnings.is_empty() {
                    if let Ok(mut guard) = warm.warnings.lock() {
                        guard.extend(local_warnings);
                    }
                }
            }
            wrapper_outputs.push((w_idx, wrapper.id.clone(), w_json));
        }

        ctx.run_gc();
        Ok((driver_json, wrapper_outputs))
    })?;

    if method == "list_sessions" {
        claims.wrapper_descriptor_ids.clear();
        for (w_idx, _w_id, w_json) in &wrapper_outputs {
            if let Some(descs) = w_json.get("descriptors").and_then(JsonValue::as_array) {
                for desc in descs {
                    if let Some(ext_id) = desc.get("external_id").and_then(JsonValue::as_str) {
                        let key = ext_id.trim().to_ascii_lowercase();
                        if !key.is_empty() {
                            claims.wrapper_descriptor_ids.entry(key).or_insert(*w_idx);
                        }
                    }
                }
            }
        }
    }
    let wrapper_outputs_named: Vec<(String, JsonValue)> = wrapper_outputs
        .into_iter()
        .map(|(_, w_id, w_json)| (w_id, w_json))
        .collect();

    let collected_warnings = warm.warnings.lock().map(|g| g.clone()).unwrap_or_default();
    let (run_result, _attributed) = merge_driver_and_wrapper_outputs(
        method,
        &warm.target_driver_id,
        &config.manifest,
        driver_json,
        wrapper_outputs_named,
        collected_warnings,
    )?;
    Ok(run_result)
}

fn worker_loop(config: SyncSessionConfig, rx: mpsc::Receiver<SessionCall>) {
    let mut warm: Option<WarmRuntime> = None;
    let mut claims = CachedClaims {
        collected: false,
        all_claimed: BTreeSet::new(),
        by_wrapper: Vec::new(),
        wrapper_descriptor_ids: std::collections::HashMap::new(),
    };

    while let Ok(call) = rx.recv() {
        if warm.is_none() {
            match build_warm_runtime(&config, call.timeout) {
                Ok(rt) => warm = Some(rt),
                Err(err) => {
                    let _ = call.reply.send(Err(err));
                    continue;
                }
            }
        }
        let outcome = execute_on_warm(
            warm.as_ref().expect("initialized above"),
            &config,
            &mut claims,
            &call.method,
            &call.params,
            call.timeout,
        );
        if let Err(ref err) = outcome {
            if !matches!(err, InfraError::Cancelled(_)) {
                // Circuit breaker: drop poisoned runtime so next session starts clean.
                warm = None;
            }
        }
        let _ = call.reply.send(outcome);
    }
}

#[cfg(test)]
#[path = "sync_session_tests.rs"]
mod tests;
