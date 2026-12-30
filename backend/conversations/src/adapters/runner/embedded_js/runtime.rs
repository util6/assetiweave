use crate::adapters::runner::external_parser::{
    parse_adapter_session_descriptor_item, parse_adapter_skipped_session_item,
    validate_normalized_session,
};
use crate::adapters::runner::external_reader::ExternalAdapterProgressListener;
use crate::adapters::runner::types::{ConversationAdapterManifest, ExternalAdapterRunResult};
use crate::model::NormalizedConversationSession;
use asset_core::contracts::{InfraError, InfraResult};
use rquickjs::{Context, Ctx, Function, Module, Object, Runtime, Value as JsValue};
use serde_json::{json, Value as JsonValue};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

use super::cleaning_exec::{chain_cleaning_pipeline, maybe_append_descriptor_policy_fingerprints};
use super::cleaning_runtime;
use super::request::{
    canonicalize_roots, load_driver_protocol_profile, resolve_cleaning_root_for_driver,
    EmbeddedJsRequest,
};
use super::sandbox_loader::{SandboxModuleLoader, SandboxModuleResolver};
use super::{host_fs, host_proto, host_sqlite, host_util, read_roots, value_bridge};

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
        Some(resolve_cleaning_root_for_driver(
            request.cleaning_dir.as_deref(),
            Some(&manifest_root),
        )?)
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

    let allowed_roots: Vec<PathBuf> = request
        .allowed_roots
        .iter()
        .filter_map(|root| read_roots::resolve_root_allow_missing(root))
        .collect();
    let wrapper_roots = canonicalize_roots(&request.wrapper_roots);
    let warnings = Arc::new(Mutex::new(Vec::<String>::new()));
    let deadline = Instant::now() + request.timeout;

    let runtime = Runtime::new()
        .map_err(|err| InfraError::external(format!("failed to create QuickJS runtime: {err}")))?;
    runtime.set_memory_limit(request.memory_limit_bytes);
    runtime.set_max_stack_size(request.max_stack_size_bytes);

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

    let state = value_bridge::SandboxHostState::new(
        Arc::new(allowed_roots),
        warnings.clone(),
        progress,
        deadline_state,
        cancellation.clone(),
    );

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
    if state.is_timed_out() {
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
