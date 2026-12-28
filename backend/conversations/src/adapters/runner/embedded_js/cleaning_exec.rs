//! Pure QuickJS cleaning-core execution helpers (`cleaning/{pipeline,reproject,shell-projector}.mjs`).

use super::{
    drain_pending_jobs, map_runtime_error, resolve_cleaning_root, value_bridge,
    SandboxModuleLoader, SandboxModuleResolver, CLEANING_CONTINUATION_POLICY_REL,
    CLEANING_PIPELINE_ENTRY, CLEANING_PROJECTOR_ENTRY, CLEANING_REPROJECT_ENTRY,
    DEFAULT_CLEANING_TIMEOUT, DEFAULT_MAX_STACK_SIZE_BYTES, DEFAULT_MEMORY_LIMIT_BYTES,
};
use crate::adapters::runner::types::{
    ConversationCommandProjection, ConversationCommandProjectionPart,
};
use crate::maintenance::reproject::ReprojectStoredSessionPayload;
use asset_core::contracts::{InfraError, InfraResult};
use rquickjs::{Array, Context, Ctx, Function, Module, Object, Runtime, Value as JsValue};
use serde_json::{json, Value as JsonValue};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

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

    let state = value_bridge::SandboxHostState::new(
        Arc::new(Vec::new()),
        Arc::new(Mutex::new(Vec::new())),
        None,
        deadline_state,
        cancellation,
    );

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
