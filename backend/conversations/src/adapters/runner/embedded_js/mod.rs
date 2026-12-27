mod host_fs;
mod host_proto;
mod host_sqlite;
mod host_util;
mod value_bridge;

#[cfg(test)]
#[path = "embedded_js_tests.rs"]
mod tests;

use crate::adapters::runner::external_parser::{
    parse_adapter_session_descriptor_item, parse_adapter_skipped_session_item,
    validate_normalized_session,
};
use crate::adapters::runner::external_reader::ExternalAdapterProgressListener;
use crate::adapters::runner::types::{ConversationAdapterManifest, ExternalAdapterRunResult};
use crate::model::NormalizedConversationSession;
use asset_core::contracts::{InfraError, InfraResult};
use rquickjs::{
    loader::{ImportAttributes, Loader, Resolver},
    module::Declared,
    Context, Ctx, Function, Module, Object, Runtime, Value as JsValue,
};
use serde_json::{json, Value as JsonValue};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

pub const DEFAULT_MEMORY_LIMIT_BYTES: usize = 128 * 1024 * 1024;
pub const DEFAULT_MAX_STACK_SIZE_BYTES: usize = 4 * 1024 * 1024;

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
        }
    }
}

struct SandboxModuleResolver {
    root: PathBuf,
}

impl Resolver for SandboxModuleResolver {
    fn resolve<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        base: &str,
        name: &str,
        _attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<String> {
        if name.starts_with("node:") || (!name.starts_with("./") && !name.starts_with("../")) {
            return Err(value_bridge::js_err(
                ctx,
                format!("module import blocked by sandbox: {name}"),
            ));
        }
        let base_dir = if base.is_empty() {
            self.root.clone()
        } else {
            let base_path = Path::new(base);
            base_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| self.root.clone())
        };
        let joined = base_dir.join(name);
        for component in Path::new(name).components() {
            if matches!(component, Component::RootDir | Component::Prefix(_)) {
                return Err(value_bridge::js_err(
                    ctx,
                    format!("absolute module import blocked by sandbox: {name}"),
                ));
            }
        }
        let canonical = fs::canonicalize(&joined).map_err(|err| {
            value_bridge::js_err(ctx, format!("cannot resolve module {name}: {err}"))
        })?;
        if !canonical.starts_with(&self.root) {
            return Err(value_bridge::js_err(
                ctx,
                format!("module import escapes adapter directory: {name}"),
            ));
        }
        Ok(canonical.to_string_lossy().to_string())
    }
}

struct SandboxModuleLoader {
    root: PathBuf,
}

impl Loader for SandboxModuleLoader {
    fn load<'js>(
        &mut self,
        ctx: &Ctx<'js>,
        name: &str,
        attributes: Option<ImportAttributes<'js>>,
    ) -> rquickjs::Result<Module<'js, Declared>> {
        let canonical = fs::canonicalize(name).map_err(|err| {
            value_bridge::js_err(ctx, format!("cannot load module {name}: {err}"))
        })?;
        if !canonical.starts_with(&self.root) {
            return Err(value_bridge::js_err(
                ctx,
                format!("module load escapes adapter directory: {name}"),
            ));
        }
        let source = fs::read_to_string(&canonical).map_err(|err| {
            value_bridge::js_err(ctx, format!("failed reading module {name}: {err}"))
        })?;
        let is_json = attributes
            .and_then(|attr| attr.get_type().ok().flatten())
            .is_some_and(|t| t == "json");
        if is_json {
            let wrapped = format!("export default {source};");
            Module::declare(ctx.clone(), name, wrapped)
        } else {
            Module::declare(ctx.clone(), name, source)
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

fn canonicalize_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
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

    let allowed_roots = canonicalize_roots(&request.allowed_roots);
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
            root: manifest_root.clone(),
        },
        SandboxModuleLoader {
            root: manifest_root.clone(),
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

    let entry_source = fs::read_to_string(&entry_path).map_err(|err| {
        InfraError::external(format!("failed reading embedded JS entry: {err}"))
    })?;
    let entry_name = entry_path.to_string_lossy().to_string();

    let raw_output = context.with(|ctx| -> InfraResult<JsonValue> {
        // Strip dynamic eval from global scope inside the sandbox.
        let globals = ctx.globals();
        let _ = globals.remove("eval");

        let host = Object::new(ctx.clone())
            .map_err(|err| InfraError::external(value_bridge::js_exception_message(&ctx, err)))?;
        host.set(
            "sqlite",
            host_sqlite::build_host_sqlite(&ctx, &state).map_err(|err| {
                InfraError::external(value_bridge::js_exception_message(&ctx, err))
            })?,
        )
        .map_err(|err| InfraError::external(value_bridge::js_exception_message(&ctx, err)))?;
        host.set(
            "fs",
            host_fs::build_host_fs(&ctx, &state).map_err(|err| {
                InfraError::external(value_bridge::js_exception_message(&ctx, err))
            })?,
        )
        .map_err(|err| InfraError::external(value_bridge::js_exception_message(&ctx, err)))?;
        host.set(
            "proto",
            host_proto::build_host_proto(&ctx).map_err(|err| {
                InfraError::external(value_bridge::js_exception_message(&ctx, err))
            })?,
        )
        .map_err(|err| InfraError::external(value_bridge::js_exception_message(&ctx, err)))?;
        host_util::attach_host_utils(&ctx, &host, &state)
            .map_err(|err| InfraError::external(value_bridge::js_exception_message(&ctx, err)))?;

        let (module, eval_promise) = Module::declare(ctx.clone(), entry_name.as_str(), entry_source)
            .and_then(|decl| decl.eval())
            .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        drain_pending_jobs(&ctx, &state)?;
        let _: JsValue<'_> = eval_promise
            .finish()
            .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        let namespace = module
            .namespace()
            .map_err(|err| map_runtime_error(&state, &ctx, err))?;

        let js_context = value_bridge::json_to_js(
            &ctx,
            &json!({
                "method": request.method,
                "adapter_id": request.manifest.as_ref().map(|m| m.id.as_str()),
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
                func.call((host, js_source, js_context))
                    .map_err(|err| map_runtime_error(&state, &ctx, err))?
            }
            "read_session" => {
                let func: Function<'_> = namespace
                    .get("readSession")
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

fn drain_pending_jobs<'js>(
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

fn map_runtime_error<'js>(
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

fn build_run_result(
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
                    session_descriptors.push(parse_adapter_session_descriptor_item(
                        descriptor.clone(),
                    )?);
                }
            }
        }
        "read_session" => {
            if let Some(raw_sessions) = output.get("sessions").and_then(JsonValue::as_array) {
                for raw_session in raw_sessions {
                    item_count += 1;
                    let mut session: NormalizedConversationSession =
                        serde_json::from_value(raw_session.clone()).map_err(InfraError::external)?;
                    legacy_cards_upgraded += validate_normalized_session(&mut session, manifest)?;
                    sessions.push(session);
                }
            }
            if let Some(raw_skipped) = output
                .get("skipped_sessions")
                .and_then(JsonValue::as_array)
            {
                for raw in raw_skipped {
                    item_count += 1;
                    skipped_sessions.push(parse_adapter_skipped_session_item(raw.clone())?);
                }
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
        markdown_export: None,
        diagnostics: Vec::new(),
        warnings,
        stderr: String::new(),
    })
}
