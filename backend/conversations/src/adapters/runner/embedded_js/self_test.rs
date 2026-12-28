//! Offline self-test runner executing directly on the real Rust `rquickjs` embedded JS engine.
//!
//! Pipeline (driver):
//! `manifest -> package? -> load -> probe -> list_sessions -> read_session -> before_clean -> cleaning -> after_clean -> card_validation`
//! Pipeline (wrapper):
//! `manifest -> package? -> load -> probe -> wrapper_contract`

#[path = "self_test_validation.rs"]
mod validation;

#[cfg(test)]
#[path = "self_test_tests.rs"]
mod tests;

pub use validation::{
    AdapterSelfTestDiagnostic, AdapterSelfTestParams, AdapterSelfTestReport, ALLOWED_ICON_HINTS,
};

use super::sandbox_loader::{
    discover_matching_wrapper_roots, SandboxModuleLoader, SandboxModuleResolver,
};
use super::{
    build_host_object, canonicalize_roots, cleaning_runtime, drain_pending_jobs,
    load_driver_protocol_profile, value_bridge, DEFAULT_MAX_STACK_SIZE_BYTES,
    DEFAULT_MEMORY_LIMIT_BYTES,
};
use crate::adapters::runner::external_parser::parse_adapter_session_descriptor_item;
use crate::adapters::runner::io_utils::resolve_adapter_entry_path;
use crate::adapters::runner::types::{ConversationAdapterManifest, ConversationAdapterPluginKind};
use rquickjs::{Array, Context, Ctx, Function, Module, Object, Runtime, Value as JsValue};
use serde_json::{json, Value as JsonValue};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use validation::{
    validate_cleaned_sessions, validate_manifest_for_self_test, validate_package_for_self_test,
    ReportBuilder,
};

const DEFAULT_SELF_TEST_TIMEOUT: Duration = Duration::from_secs(30);

struct EphemeralCleaningDir(PathBuf);

impl EphemeralCleaningDir {
    fn materialize() -> Result<Self, String> {
        let dir =
            std::env::temp_dir().join(format!("aiw-selftest-cleaning-{}", uuid::Uuid::new_v4()));
        cleaning_runtime::materialize_cleaning_runtime_scripts_at(&dir)
            .map_err(|err| format!("failed to materialize bundled cleaning runtime: {err}"))?;
        Ok(Self(dir))
    }
}

impl Drop for EphemeralCleaningDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct JsFailure {
    stage: &'static str,
    code: &'static str,
    message: String,
    stack: Option<String>,
    file_hint: Option<String>,
    suggestion: Option<String>,
}

type JsStepResult<T> = Result<T, Box<JsFailure>>;

fn fail_step(
    stage: &'static str,
    code: &'static str,
    message: impl Into<String>,
    file_hint: Option<String>,
    suggestion: Option<String>,
) -> Box<JsFailure> {
    Box::new(JsFailure {
        stage,
        code,
        message: message.into(),
        stack: None,
        file_hint,
        suggestion,
    })
}

fn split_js_message_and_stack(raw: String) -> (String, Option<String>) {
    let trimmed = raw.trim();
    if let Some((first, rest)) = trimmed.split_once('\n') {
        let stack = rest.trim();
        if !stack.is_empty() {
            return (first.trim().to_string(), Some(stack.to_string()));
        }
    }
    (trimmed.to_string(), None)
}

fn map_js_failure<'js>(
    stage: &'static str,
    entry_rel: &str,
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
    err: rquickjs::Error,
) -> Box<JsFailure> {
    if state.is_timed_out() {
        return fail_step(
            stage,
            "TIMEOUT",
            format!("embedded JS execution timed out during stage '{stage}'"),
            Some(entry_rel.to_string()),
            Some("check for infinite loops or very large fixture inputs".to_string()),
        );
    }
    let (message, stack) = split_js_message_and_stack(value_bridge::js_exception_message(ctx, err));
    let code = if message.contains("module import blocked by sandbox")
        || message.contains("module import escapes adapter directory")
    {
        "SANDBOX_VIOLATION"
    } else {
        "JS_EXCEPTION"
    };
    let suggestion = if code == "SANDBOX_VIOLATION" {
        Some(
            "remove node:* / cleaning/ / cross-driver imports and use the injected `host` API instead"
                .to_string(),
        )
    } else {
        Some(format!(
            "inspect {entry_rel} around the reported stack frame"
        ))
    };
    Box::new(JsFailure {
        stage,
        code,
        message,
        stack,
        file_hint: Some(entry_rel.to_string()),
        suggestion,
    })
}

fn resolve_self_test_cleaning_root(
    explicit: Option<&Path>,
) -> Result<(PathBuf, Option<EphemeralCleaningDir>), String> {
    if let Some(dir) = explicit {
        let canonical = fs::canonicalize(dir)
            .map_err(|_| format!("cleaning directory not found: {}", dir.display()))?;
        if !canonical.is_dir() {
            return Err(format!("cleaning directory not found: {}", dir.display()));
        }
        return Ok((canonical, None));
    }
    if let Ok(managed) = cleaning_runtime::cleaning_runtime_dir() {
        if managed
            .join(cleaning_runtime::CLEANING_PIPELINE_ENTRY)
            .is_file()
        {
            return Ok((fs::canonicalize(&managed).unwrap_or(managed), None));
        }
    }
    let temp = EphemeralCleaningDir::materialize()?;
    let path = fs::canonicalize(&temp.0).unwrap_or_else(|_| temp.0.clone());
    Ok((path, Some(temp)))
}

#[allow(clippy::too_many_arguments)]
fn apply_optional_hook<'js>(
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
    namespace: &Object<'js>,
    hook_name: &str,
    stage: &'static str,
    sessions: &Array<'js>,
    hook_ctx: &JsValue<'js>,
    runtime_entry: &str,
    report: &mut ReportBuilder,
) -> JsStepResult<Array<'js>> {
    let Ok(hook_fn) = namespace.get::<_, Function<'_>>(hook_name) else {
        report.pass_stage(stage, format!("no {hook_name}() hook exported (skipped)"));
        return Ok(sessions.clone());
    };
    let out = Array::new(ctx.clone())
        .map_err(|err| map_js_failure(stage, runtime_entry, ctx, state, err))?;
    for idx in 0..sessions.len() {
        let session: JsValue<'_> = sessions
            .get(idx)
            .map_err(|err| map_js_failure(stage, runtime_entry, ctx, state, err))?;
        let ret: JsValue<'_> = hook_fn
            .call((session.clone(), hook_ctx.clone()))
            .map_err(|err| map_js_failure(stage, runtime_entry, ctx, state, err))?;
        let chosen = if ret.is_undefined() { session } else { ret };
        out.set(idx, chosen)
            .map_err(|err| map_js_failure(stage, runtime_entry, ctx, state, err))?;
    }
    drain_pending_jobs(ctx, state).map_err(|err| {
        fail_step(
            stage,
            "JS_EXCEPTION",
            err.to_string(),
            Some(runtime_entry.to_string()),
            None,
        )
    })?;
    report.pass_stage(stage, format!("executed driver {hook_name}() hook"));
    Ok(out)
}

fn run_cleaning_module<'js>(
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
    cleaning_root: &Path,
    sessions: Array<'js>,
    clean_options: &JsonValue,
) -> JsStepResult<JsValue<'js>> {
    let pipeline_path = fs::canonicalize(
        cleaning_root.join(cleaning_runtime::CLEANING_PIPELINE_ENTRY),
    )
    .map_err(|err| {
        fail_step(
            "cleaning",
            "CLEANING_UNAVAILABLE",
            format!("cleaning pipeline not found: {err}"),
            Some("cleaning/pipeline.mjs".to_string()),
            None,
        )
    })?;
    let pipeline_source = fs::read_to_string(&pipeline_path).map_err(|err| {
        fail_step(
            "cleaning",
            "CLEANING_UNAVAILABLE",
            format!("failed reading cleaning pipeline: {err}"),
            Some("cleaning/pipeline.mjs".to_string()),
            None,
        )
    })?;
    let pipeline_name = pipeline_path.to_string_lossy().to_string();
    let (pipeline_mod, eval_promise) =
        Module::declare(ctx.clone(), pipeline_name.as_str(), pipeline_source)
            .and_then(|decl| decl.eval())
            .map_err(|err| map_js_failure("cleaning", "cleaning/pipeline.mjs", ctx, state, err))?;
    drain_pending_jobs(ctx, state).map_err(|err| {
        fail_step(
            "cleaning",
            "JS_EXCEPTION",
            err.to_string(),
            Some("cleaning/pipeline.mjs".to_string()),
            None,
        )
    })?;
    let _: JsValue<'_> = eval_promise
        .finish()
        .map_err(|err| map_js_failure("cleaning", "cleaning/pipeline.mjs", ctx, state, err))?;
    let pipeline_ns = pipeline_mod
        .namespace()
        .map_err(|err| map_js_failure("cleaning", "cleaning/pipeline.mjs", ctx, state, err))?;
    let clean_fn: Function<'_> = pipeline_ns
        .get("cleanSessions")
        .map_err(|err| map_js_failure("cleaning", "cleaning/pipeline.mjs", ctx, state, err))?;
    let js_opts = value_bridge::json_to_js(ctx, clean_options)
        .map_err(|err| map_js_failure("cleaning", "cleaning/pipeline.mjs", ctx, state, err))?;
    let cleaned_val: JsValue<'_> = clean_fn
        .call((sessions, js_opts))
        .map_err(|err| map_js_failure("cleaning", "cleaning/pipeline.mjs", ctx, state, err))?;
    drain_pending_jobs(ctx, state).map_err(|err| {
        fail_step(
            "cleaning",
            "JS_EXCEPTION",
            err.to_string(),
            Some("cleaning/pipeline.mjs".to_string()),
            None,
        )
    })?;
    Ok(cleaned_val)
}

#[allow(clippy::too_many_arguments)]
fn test_wrapper_contract<'js>(
    ctx: &Ctx<'js>,
    state: &value_bridge::SandboxHostState,
    namespace: &Object<'js>,
    host: &Object<'js>,
    js_source: &JsValue<'js>,
    manifest: &ConversationAdapterManifest,
    runtime_entry: &str,
    report: &mut ReportBuilder,
) -> JsStepResult<JsonValue> {
    for required in ["collectClaimedNativeIds", "listSessions", "readSession"] {
        if namespace.get::<_, Function<'_>>(required).is_err() {
            return Err(fail_step(
                "wrapper_contract",
                "MISSING_EXPORT",
                format!("wrapper '{runtime_entry}' must export function '{required}'"),
                Some(runtime_entry.to_string()),
                Some(format!(
                    "export function {required}(...) from {runtime_entry}"
                )),
            ));
        }
    }
    let collect_fn: Function<'_> = namespace
        .get("collectClaimedNativeIds")
        .map_err(|err| map_js_failure("wrapper_contract", runtime_entry, ctx, state, err))?;
    let target_driver = manifest.wraps.first().map(String::as_str).unwrap_or("");
    let claimed_val: JsValue<'_> = collect_fn
        .call((host.clone(), target_driver, js_source.clone()))
        .map_err(|err| map_js_failure("wrapper_contract", runtime_entry, ctx, state, err))?;
    drain_pending_jobs(ctx, state).map_err(|err| {
        fail_step(
            "wrapper_contract",
            "JS_EXCEPTION",
            err.to_string(),
            Some(runtime_entry.to_string()),
            None,
        )
    })?;
    let claimed_json = value_bridge::js_to_json(ctx, claimed_val)
        .map_err(|err| map_js_failure("wrapper_contract", runtime_entry, ctx, state, err))?;
    let Some(arr) = claimed_json.as_array() else {
        return Err(fail_step(
            "wrapper_contract",
            "INVALID_RETURN",
            "collectClaimedNativeIds() must return an array of strings",
            Some(runtime_entry.to_string()),
            Some("return [] or string[] from collectClaimedNativeIds()".to_string()),
        ));
    };
    if arr.iter().any(|v| !v.is_string()) {
        return Err(fail_step(
            "wrapper_contract",
            "INVALID_RETURN",
            "collectClaimedNativeIds() must contain only strings",
            Some(runtime_entry.to_string()),
            Some("filter out non-string entries before returning".to_string()),
        ));
    }
    report.pass_stage(
        "wrapper_contract",
        format!(
            "wrapper contract verified for target '{}' ({} claimed id(s))",
            target_driver,
            arr.len()
        ),
    );
    Ok(json!({ "claimed_native_ids": arr }))
}

/// Run the full offline self-test suite on `params.plugin_dir` using the real Rust `rquickjs` engine.
pub fn run_embedded_js_self_test(params: AdapterSelfTestParams) -> AdapterSelfTestReport {
    let mut report = ReportBuilder::new(&params.plugin_dir);
    let manifest_path = if params.plugin_dir.is_file() {
        params.plugin_dir.clone()
    } else {
        params.plugin_dir.join("conversation-adapter.json")
    };
    let Some(plugin_root) = manifest_path.parent().filter(|p| p.is_dir()) else {
        return report.fail(
            "manifest",
            "MANIFEST_NOT_FOUND",
            format!(
                "plugin directory or manifest not found: {}",
                params.plugin_dir.display()
            ),
            Some("conversation-adapter.json".to_string()),
            Some(
                "pass a valid plugin directory or run 'aiwc conversation adapter scaffold'"
                    .to_string(),
            ),
            None,
        );
    };
    let manifest_root = fs::canonicalize(plugin_root).unwrap_or_else(|_| plugin_root.to_path_buf());
    report.plugin_dir = manifest_root.to_string_lossy().to_string();
    if !manifest_path.is_file() {
        return report.fail(
            "manifest",
            "MANIFEST_NOT_FOUND",
            format!("manifest not found: {}", manifest_path.display()),
            Some("conversation-adapter.json".to_string()),
            Some(
                "create conversation-adapter.json or run 'aiwc conversation adapter scaffold'"
                    .to_string(),
            ),
            None,
        );
    }

    let manifest_text = match fs::read_to_string(&manifest_path) {
        Ok(text) => text,
        Err(err) => {
            return report.fail(
                "manifest",
                "MANIFEST_READ_ERROR",
                format!("failed to read conversation-adapter.json: {err}"),
                Some("conversation-adapter.json".to_string()),
                None,
                None,
            );
        }
    };
    if let Ok(raw_value) = serde_json::from_str::<JsonValue>(&manifest_text) {
        if let Some(runtime_type) = raw_value
            .get("runtime")
            .and_then(|rt| rt.get("type"))
            .and_then(JsonValue::as_str)
        {
            if runtime_type != "embedded_js" {
                return report.fail(
                    "manifest",
                    "UNSUPPORTED_RUNTIME",
                    format!(
                        "unsupported runtime.type '{runtime_type}'; only 'embedded_js' is supported (ADR-0030)"
                    ),
                    Some("conversation-adapter.json".to_string()),
                    Some("set runtime.type to \"embedded_js\"".to_string()),
                    None,
                );
            }
        }
    }
    let manifest: ConversationAdapterManifest = match serde_json::from_str(&manifest_text) {
        Ok(parsed) => parsed,
        Err(err) => {
            let err_text = err.to_string();
            let code = if err_text.contains("missing field") {
                "MISSING_FIELD"
            } else {
                "INVALID_JSON"
            };
            return report.fail(
                "manifest",
                code,
                format!("invalid conversation-adapter.json: {err_text}"),
                Some("conversation-adapter.json".to_string()),
                Some(
                    "ensure all required manifest fields exist and JSON syntax is valid"
                        .to_string(),
                ),
                None,
            );
        }
    };

    report.adapter_id = Some(manifest.id.clone());
    let plugin_kind = manifest
        .kind
        .unwrap_or(ConversationAdapterPluginKind::Driver);
    report.kind = Some(match plugin_kind {
        ConversationAdapterPluginKind::Driver => "driver".to_string(),
        ConversationAdapterPluginKind::Wrapper => "wrapper".to_string(),
        ConversationAdapterPluginKind::CleaningCore => "cleaning_core".to_string(),
    });
    if let Err((code, message, suggestion)) = validate_manifest_for_self_test(&manifest) {
        return report.fail(
            "manifest",
            code,
            message,
            Some("conversation-adapter.json".to_string()),
            Some(suggestion),
            None,
        );
    }

    let runtime_entry = manifest
        .runtime
        .as_ref()
        .map(|rt| rt.entry.clone())
        .unwrap_or_default();
    let entry_path = match resolve_adapter_entry_path(&manifest_root, &manifest) {
        Ok(path) if path.is_file() => match fs::canonicalize(&path) {
            Ok(canonical) if canonical.starts_with(&manifest_root) => canonical,
            _ => {
                return report.fail(
                    "manifest",
                    "ENTRY_OUTSIDE_PLUGIN",
                    format!("runtime.entry escapes plugin directory: {runtime_entry}"),
                    Some("conversation-adapter.json".to_string()),
                    Some("keep runtime.entry inside the plugin directory".to_string()),
                    None,
                );
            }
        },
        Ok(_) => {
            return report.fail(
                "manifest",
                "ENTRY_NOT_FOUND",
                format!("runtime entry script not found: {runtime_entry}"),
                Some(runtime_entry),
                Some("create the JS entry module or update runtime.entry".to_string()),
                None,
            );
        }
        Err(err) => {
            return report.fail(
                "manifest",
                "INVALID_ENTRY",
                err.to_string(),
                Some("conversation-adapter.json".to_string()),
                Some("use a relative path inside the plugin directory".to_string()),
                None,
            );
        }
    };
    report.pass_stage(
        "manifest",
        format!(
            "validated manifest for '{}' ({})",
            manifest.id,
            report.kind.as_deref().unwrap_or("driver")
        ),
    );

    let pkg_path = manifest_root.join("conversation-adapter-package.json");
    if pkg_path.is_file() {
        if let Err((code, msg, suggestion)) = validate_package_for_self_test(&pkg_path, &manifest) {
            return report.fail(
                "package",
                code,
                msg,
                Some("conversation-adapter-package.json".to_string()),
                Some(suggestion),
                None,
            );
        }
        report.pass_stage("package", "validated conversation-adapter-package.json");
    }

    let source_path = match params.source.as_deref() {
        Some(raw) => {
            let expanded = asset_core::host::path_utils::expand_path(&raw.to_string_lossy())
                .unwrap_or_else(|_| raw.to_path_buf());
            if !expanded.exists() {
                return report.fail(
                    "source",
                    "SOURCE_NOT_FOUND",
                    format!("source fixture path does not exist: {}", expanded.display()),
                    Some(expanded.to_string_lossy().to_string()),
                    Some(
                        "pass an existing sample file or directory via --source <path>".to_string(),
                    ),
                    None,
                );
            }
            Some(fs::canonicalize(&expanded).unwrap_or(expanded))
        }
        None => None,
    };

    let (cleaning_root, _ephemeral_cleaning) =
        match resolve_self_test_cleaning_root(params.cleaning_dir.as_deref()) {
            Ok(pair) => pair,
            Err(msg) => {
                return report.fail("cleaning", "CLEANING_UNAVAILABLE", msg, None, None, None);
            }
        };

    let mut allowed_roots = vec![manifest_root.clone()];
    let wrapper_roots = discover_matching_wrapper_roots(&manifest_root, Some(manifest.id.as_str()));
    for wroot in &wrapper_roots {
        if !allowed_roots.contains(wroot) {
            allowed_roots.push(wroot.clone());
        }
    }
    if let Some(src) = source_path.as_deref() {
        allowed_roots.push(
            src.parent()
                .filter(|_| src.is_file())
                .unwrap_or(src)
                .to_path_buf(),
        );
    }
    let allowed_roots = canonicalize_roots(&allowed_roots);
    let wrapper_roots = canonicalize_roots(&wrapper_roots);

    let deadline = Instant::now() + params.timeout.unwrap_or(DEFAULT_SELF_TEST_TIMEOUT);
    let warnings = Arc::new(Mutex::new(Vec::<String>::new()));
    let runtime = match Runtime::new() {
        Ok(rt) => rt,
        Err(err) => {
            return report.fail(
                "load",
                "RUNTIME_INIT_ERROR",
                err.to_string(),
                None,
                None,
                None,
            );
        }
    };
    runtime.set_memory_limit(DEFAULT_MEMORY_LIMIT_BYTES);
    runtime.set_max_stack_size(DEFAULT_MAX_STACK_SIZE_BYTES);
    let deadline_state = Arc::new(Mutex::new(deadline));
    let interrupt_deadline = deadline_state.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        interrupt_deadline
            .lock()
            .map(|d| Instant::now() >= *d)
            .unwrap_or(true)
    })));
    runtime.set_loader(
        SandboxModuleResolver {
            adapter_root: Some(manifest_root.clone()),
            cleaning_root: Some(cleaning_root.clone()),
            wrapper_roots: wrapper_roots.clone(),
        },
        SandboxModuleLoader {
            adapter_root: Some(manifest_root.clone()),
            cleaning_root: Some(cleaning_root.clone()),
            wrapper_roots,
        },
    );

    let state = value_bridge::SandboxHostState::new(
        Arc::new(allowed_roots),
        warnings.clone(),
        None,
        deadline_state,
        None,
    );
    let context = match Context::full(&runtime) {
        Ok(ctx) => ctx,
        Err(err) => {
            return report.fail(
                "load",
                "CONTEXT_INIT_ERROR",
                err.to_string(),
                None,
                None,
                None,
            );
        }
    };
    let entry_source = match fs::read_to_string(&entry_path) {
        Ok(src) => src,
        Err(err) => {
            return report.fail(
                "load",
                "ENTRY_READ_ERROR",
                format!("failed reading {runtime_entry}: {err}"),
                Some(runtime_entry),
                None,
                None,
            );
        }
    };
    let entry_name = entry_path.to_string_lossy().to_string();
    let source_json = match source_path.as_deref() {
        Some(src) => json!({ "location": src.to_string_lossy(), "config": null }),
        None => json!({ "location": null, "config": null }),
    };
    let protocol_profile = if plugin_kind == ConversationAdapterPluginKind::Driver {
        load_driver_protocol_profile(&manifest_root)
    } else {
        None
    };

    let execution = context.with(|ctx| -> JsStepResult<JsonValue> {
        let _ = ctx.globals().remove("eval");
        let host = build_host_object(&ctx, &state)
            .map_err(|err| fail_step("load", "HOST_ERROR", err.to_string(), None, None))?;
        let (module, eval_promise) =
            Module::declare(ctx.clone(), entry_name.as_str(), entry_source)
                .and_then(|decl| decl.eval())
                .map_err(|err| map_js_failure("load", &runtime_entry, &ctx, &state, err))?;
        drain_pending_jobs(&ctx, &state).map_err(|err| {
            fail_step("load", "JS_EXCEPTION", err.to_string(), Some(runtime_entry.clone()), None)
        })?;
        let _: JsValue<'_> = eval_promise
            .finish()
            .map_err(|err| map_js_failure("load", &runtime_entry, &ctx, &state, err))?;
        let namespace = module
            .namespace()
            .map_err(|err| map_js_failure("load", &runtime_entry, &ctx, &state, err))?;
        report.pass_stage(
            "load",
            format!("loaded ES module '{runtime_entry}' in QuickJS sandbox"),
        );

        let probe_fn: Function<'_> = namespace.get("probe").map_err(|_| {
            fail_step(
                "probe",
                "MISSING_EXPORT",
                format!("entry module '{runtime_entry}' must export function 'probe'"),
                Some(runtime_entry.clone()),
                Some("export function probe(host, context) { return { session_count: 0 }; }".to_string()),
            )
        })?;
        let probe_ctx = value_bridge::json_to_js(
            &ctx,
            &json!({
                "method": "probe",
                "adapter_id": manifest.id,
                "manifest_dir": manifest_root.to_string_lossy(),
                "source": source_json,
            }),
        )
        .map_err(|err| map_js_failure("probe", &runtime_entry, &ctx, &state, err))?;
        let probe_val: JsValue<'_> = probe_fn
            .call((host.clone(), probe_ctx))
            .map_err(|err| map_js_failure("probe", &runtime_entry, &ctx, &state, err))?;
        drain_pending_jobs(&ctx, &state).map_err(|err| {
            fail_step("probe", "JS_EXCEPTION", err.to_string(), Some(runtime_entry.clone()), None)
        })?;
        let probe_json = value_bridge::js_to_json(&ctx, probe_val)
            .map_err(|err| map_js_failure("probe", &runtime_entry, &ctx, &state, err))?;
        if !probe_json.is_object() {
            return Err(fail_step(
                "probe",
                "INVALID_RETURN",
                "probe() must return an object",
                Some(runtime_entry.clone()),
                Some("return e.g. { session_count: 0 } from probe()".to_string()),
            ));
        }
        report.probe = Some(probe_json);
        report.pass_stage("probe", "probe() returned an object");

        let js_source = value_bridge::json_to_js(&ctx, &source_json)
            .map_err(|err| map_js_failure("list_sessions", &runtime_entry, &ctx, &state, err))?;
        if plugin_kind == ConversationAdapterPluginKind::Wrapper {
            return test_wrapper_contract(
                &ctx,
                &state,
                &namespace,
                &host,
                &js_source,
                &manifest,
                &runtime_entry,
                &mut report,
            );
        }

        let list_fn: Function<'_> = namespace.get("listSessions").map_err(|_| {
            fail_step(
                "list_sessions",
                "MISSING_EXPORT",
                format!("entry module '{runtime_entry}' must export function 'listSessions'"),
                Some(runtime_entry.clone()),
                Some("export function listSessions(host, source, context) { return { descriptors: [], snapshot_complete: true }; }".to_string()),
            )
        })?;
        let list_ctx = value_bridge::json_to_js(
            &ctx,
            &json!({
                "method": "list_sessions",
                "adapter_id": manifest.id,
                "manifest_dir": manifest_root.to_string_lossy(),
            }),
        )
        .map_err(|err| map_js_failure("list_sessions", &runtime_entry, &ctx, &state, err))?;
        let list_val: JsValue<'_> = list_fn
            .call((host.clone(), js_source.clone(), list_ctx))
            .map_err(|err| map_js_failure("list_sessions", &runtime_entry, &ctx, &state, err))?;
        drain_pending_jobs(&ctx, &state).map_err(|err| {
            fail_step("list_sessions", "JS_EXCEPTION", err.to_string(), Some(runtime_entry.clone()), None)
        })?;
        let list_json = value_bridge::js_to_json(&ctx, list_val)
            .map_err(|err| map_js_failure("list_sessions", &runtime_entry, &ctx, &state, err))?;
        let Some(descriptors_arr) = list_json.get("descriptors").and_then(JsonValue::as_array) else {
            return Err(fail_step(
                "list_sessions",
                "MISSING_FIELD",
                "listSessions() must return an object with a 'descriptors' array",
                Some(runtime_entry.clone()),
                Some("return { descriptors: [...], snapshot_complete: true }".to_string()),
            ));
        };
        let mut first_descriptor_id: Option<String> = None;
        for (idx, desc) in descriptors_arr.iter().enumerate() {
            let parsed = parse_adapter_session_descriptor_item(desc.clone()).map_err(|err| {
                fail_step(
                    "list_sessions",
                    "MISSING_FIELD",
                    format!("descriptors[{idx}] invalid: {err}"),
                    Some(runtime_entry.clone()),
                    Some("each descriptor requires non-empty 'external_id' and 'version_token'".to_string()),
                )
            })?;
            if first_descriptor_id.is_none() {
                first_descriptor_id = Some(parsed.external_id);
            }
        }
        report.pass_stage(
            "list_sessions",
            format!("listSessions() returned {} descriptor(s)", descriptors_arr.len()),
        );

        let target_session_id = params
            .session_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .or(first_descriptor_id);
        report.tested_session_id = target_session_id.clone();

        let read_fn: Function<'_> = namespace.get("readSession").map_err(|_| {
            fail_step(
                "read_session",
                "MISSING_EXPORT",
                format!("entry module '{runtime_entry}' must export function 'readSession'"),
                Some(runtime_entry.clone()),
                Some("export function readSession(host, source, params, context) { return { sessions: [], skipped_sessions: [] }; }".to_string()),
            )
        })?;
        let read_params = value_bridge::json_to_js(&ctx, &json!({ "session_id": target_session_id }))
            .map_err(|err| map_js_failure("read_session", &runtime_entry, &ctx, &state, err))?;
        let read_ctx = value_bridge::json_to_js(
            &ctx,
            &json!({
                "method": "read_session",
                "adapter_id": manifest.id,
                "manifest_dir": manifest_root.to_string_lossy(),
            }),
        )
        .map_err(|err| map_js_failure("read_session", &runtime_entry, &ctx, &state, err))?;
        let read_val: JsValue<'_> = read_fn
            .call((host, js_source, read_params, read_ctx))
            .map_err(|err| map_js_failure("read_session", &runtime_entry, &ctx, &state, err))?;
        drain_pending_jobs(&ctx, &state).map_err(|err| {
            fail_step("read_session", "JS_EXCEPTION", err.to_string(), Some(runtime_entry.clone()), None)
        })?;
        let Some(result_obj) = read_val.as_object() else {
            return Err(fail_step(
                "read_session",
                "INVALID_RETURN",
                "readSession() must return an object",
                Some(runtime_entry.clone()),
                Some("return { sessions: [...], skipped_sessions: [] }".to_string()),
            ));
        };
        let sessions_val: JsValue<'_> = result_obj
            .get("sessions")
            .map_err(|err| map_js_failure("read_session", &runtime_entry, &ctx, &state, err))?;
        let Some(sessions_arr) = sessions_val.as_array() else {
            return Err(fail_step(
                "read_session",
                "MISSING_FIELD",
                "readSession() must return an object with a 'sessions' array",
                Some(runtime_entry.clone()),
                Some("return { sessions: [...], skipped_sessions: [] }".to_string()),
            ));
        };
        let append_fp = result_obj
            .get::<_, Option<bool>>("append_policy_fingerprint")
            .ok()
            .flatten()
            .unwrap_or(false);
        report.pass_stage(
            "read_session",
            format!("readSession() returned {} session(s)", sessions_arr.len()),
        );

        let hook_ctx = value_bridge::json_to_js(&ctx, &json!({ "adapterPrefix": manifest.id }))
            .map_err(|err| map_js_failure("before_clean", &runtime_entry, &ctx, &state, err))?;
        let after_before = apply_optional_hook(
            &ctx,
            &state,
            &namespace,
            "beforeClean",
            "before_clean",
            sessions_arr,
            &hook_ctx,
            &runtime_entry,
            &mut report,
        )?;
        let clean_options = json!({
            "adapterPrefix": manifest.id,
            "protocolProfile": protocol_profile,
            "continuationRulesOverride": null,
            "appendPolicyFingerprint": append_fp,
        });
        let cleaned_val = run_cleaning_module(&ctx, &state, &cleaning_root, after_before, &clean_options)?;
        report.pass_stage("cleaning", "executed shared 8-pass cleaning/pipeline.mjs");

        let final_sessions_val = if let Some(cleaned_arr) = cleaned_val.as_array() {
            apply_optional_hook(
                &ctx,
                &state,
                &namespace,
                "afterClean",
                "after_clean",
                cleaned_arr,
                &hook_ctx,
                &runtime_entry,
                &mut report,
            )?
            .into_value()
        } else {
            report.pass_stage("after_clean", "no array output for afterClean() (skipped)");
            cleaned_val
        };

        value_bridge::js_to_json(&ctx, final_sessions_val)
            .map_err(|err| map_js_failure("card_validation", &runtime_entry, &ctx, &state, err))
    });

    report.warnings = warnings.lock().map(|g| g.clone()).unwrap_or_default();
    let final_json = match execution {
        Ok(val) => val,
        Err(failure) => {
            return report.fail(
                failure.stage,
                failure.code,
                failure.message,
                failure.file_hint,
                failure.suggestion,
                failure.stack,
            );
        }
    };
    if plugin_kind == ConversationAdapterPluginKind::Wrapper {
        return report.finish_ok("wrapper self-test passed on embedded JS runtime");
    }
    if let Err((code, message, file_hint, suggestion)) =
        validate_cleaned_sessions(final_json, &manifest, &runtime_entry, &mut report)
    {
        return report.fail(
            "card_validation",
            code,
            message,
            Some(file_hint),
            Some(suggestion),
            None,
        );
    }
    report.finish_ok("embedded JS adapter self-test passed")
}
