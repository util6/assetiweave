use super::manifest::{WebPluginManifest, WebPluginMode};
use super::protocol::{
    parse_web_plugin_v2_event_line, WebPluginAction, WebPluginCredentialsInput,
    WebPluginCredentialsUpdatedEvent, WebPluginIdentityEvent, WebPluginNeedInteractiveEvent,
    WebPluginProgressEvent, WebPluginResultEvent, WebPluginResultStatus, WebPluginV2Event,
    WebPluginV2Request,
};
use super::redact::sanitize_plugin_error_text;
use crate::backend::domain::{AccountCredentialSnapshot, NormalizedConversationSession};
use crate::backend::infrastructure::conversations::external_parser::validate_normalized_session;
use crate::backend::infrastructure::conversations::official_runtime::{
    ensure_common_runtime_scripts_at, WEB_PLUGIN_SDK_FILE_NAME,
};
use crate::backend::infrastructure::error::{InfraError, InfraResult};
use crate::backend::infrastructure::host_process::{
    run_host_command_async_streaming, HostCommandSpec, HostInput, HostProcessError,
    HostStdoutLineListener,
};
use serde_json::Value;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const DEFAULT_V2_TIMEOUT_MS: u64 = 5 * 60 * 1000;
const DEFAULT_V2_MAX_STDOUT_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_V2_MAX_STDERR_BYTES: usize = 1024 * 1024;

pub type WebPluginV2EventSink = Arc<
    dyn Fn(WebPluginV2Event) -> Pin<Box<dyn Future<Output = InfraResult<()>> + Send>> + Send + Sync,
>;

#[derive(Clone)]
pub struct WebPluginV2RunOptions<'a> {
    pub manifest: &'a WebPluginManifest,
    pub action: WebPluginAction,
    pub mode: WebPluginMode,
    pub account_id: &'a str,
    pub site_id: &'a str,
    pub target_url: Option<&'a str>,
    pub cdp_endpoint: Option<&'a str>,
    pub credentials: Option<&'a AccountCredentialSnapshot>,
    pub cursor: Option<&'a Value>,
    pub work_dir: &'a Path,
    pub common_runtime_dir: Option<&'a Path>,
    pub settings: &'a Value,
    pub timeout: Option<Duration>,
    pub cancellation: Option<&'a CancellationToken>,
    pub event_sink: Option<WebPluginV2EventSink>,
}

#[derive(Debug, Clone)]
pub struct WebPluginV2RunOutput {
    pub identity: Option<WebPluginIdentityEvent>,
    pub credentials_updated: Option<WebPluginCredentialsUpdatedEvent>,
    pub need_interactive: Option<WebPluginNeedInteractiveEvent>,
    pub progress_events: Vec<WebPluginProgressEvent>,
    pub result: Option<WebPluginResultEvent>,
    pub sessions: Option<Vec<NormalizedConversationSession>>,
    pub legacy_cards_upgraded: usize,
}

impl WebPluginV2RunOutput {
    pub fn is_ok(&self) -> bool {
        self.need_interactive.is_none()
            && self
                .result
                .as_ref()
                .is_some_and(|result| result.status == WebPluginResultStatus::Ok)
    }
}

pub async fn run_web_plugin_v2(
    options: WebPluginV2RunOptions<'_>,
) -> InfraResult<WebPluginV2RunOutput> {
    if options
        .cancellation
        .is_some_and(CancellationToken::is_cancelled)
    {
        return Err(InfraError::Cancelled(
            "web plugin v2 execution cancelled".to_string(),
        ));
    }

    std::fs::create_dir_all(options.work_dir).map_err(InfraError::external)?;
    let invocation = options
        .manifest
        .prepare_invocation(options.settings)
        .await?;
    let sdk_path = resolve_sdk_path(options.common_runtime_dir)?;

    let request = WebPluginV2Request::new(
        options.action,
        options.mode,
        options.account_id,
        options.site_id,
        options
            .target_url
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
            .or_else(|| options.manifest.site_url.clone()),
        options.cdp_endpoint.map(str::to_string),
        options
            .credentials
            .map(WebPluginCredentialsInput::from_snapshot),
        options.cursor.cloned(),
        options.work_dir.to_string_lossy().to_string(),
        sdk_path
            .as_ref()
            .map(|path| path.to_string_lossy().to_string()),
    );
    let mut stdin_bytes = serde_json::to_vec(&request).map_err(InfraError::external)?;
    stdin_bytes.push(b'\n');

    let mut env = vec![
        (
            "ASSETIWEAVE_HARVESTER_DIR".to_string(),
            options.work_dir.to_string_lossy().to_string(),
        ),
        (
            "ASSETIWEAVE_SITE_ID".to_string(),
            options.site_id.to_string(),
        ),
        (
            "ASSETIWEAVE_ACCOUNT_ID".to_string(),
            options.account_id.to_string(),
        ),
    ];
    if let Some(sdk) = sdk_path.as_ref() {
        env.push((
            "ASSETIWEAVE_WEB_PLUGIN_SDK".to_string(),
            sdk.to_string_lossy().to_string(),
        ));
    }

    let (tx, mut rx) = mpsc::unbounded_channel::<Result<WebPluginV2Event, InfraError>>();
    let line_listener: HostStdoutLineListener = Arc::new(move |line: &str| {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return;
        }
        let parsed = parse_web_plugin_v2_event_line(trimmed);
        let _ = tx.send(parsed);
    });

    let timeout = options
        .timeout
        .unwrap_or_else(|| Duration::from_millis(DEFAULT_V2_TIMEOUT_MS));
    let spec = HostCommandSpec {
        program: invocation.program,
        args: invocation.args,
        env,
        working_dir: Some(options.work_dir.to_path_buf()),
        stdin: HostInput::Bytes(stdin_bytes),
        timeout,
        stdout_limit: DEFAULT_V2_MAX_STDOUT_BYTES,
        stderr_limit: DEFAULT_V2_MAX_STDERR_BYTES,
    };

    let process_future =
        run_host_command_async_streaming(spec, options.cancellation, Some(line_listener));
    tokio::pin!(process_future);

    let mut output = WebPluginV2RunOutput {
        identity: None,
        credentials_updated: None,
        need_interactive: None,
        progress_events: Vec::new(),
        result: None,
        sessions: None,
        legacy_cards_upgraded: 0,
    };
    let mut stream_parse_error: Option<InfraError> = None;

    let mut channel_open = true;
    let process_result = loop {
        tokio::select! {
            res = &mut process_future => {
                break res;
            }
            maybe_item = rx.recv(), if channel_open => {
                match maybe_item {
                    Some(Ok(event)) => {
                        apply_and_forward_event(
                            event,
                            &mut output,
                            options.credentials,
                            options.event_sink.as_ref(),
                        )
                        .await?;
                    }
                    Some(Err(err)) => {
                        if stream_parse_error.is_none() {
                            stream_parse_error = Some(err);
                        }
                    }
                    None => {
                        channel_open = false;
                    }
                }
            }
        }
    };

    while let Ok(item) = rx.try_recv() {
        match item {
            Ok(event) => {
                apply_and_forward_event(
                    event,
                    &mut output,
                    options.credentials,
                    options.event_sink.as_ref(),
                )
                .await?;
            }
            Err(err) => {
                if stream_parse_error.is_none() {
                    stream_parse_error = Some(err);
                }
            }
        }
    }

    let command_output =
        process_result.map_err(|error| map_host_process_error(options.manifest, error))?;
    if command_output.stdout_truncated || command_output.stderr_truncated {
        return Err(InfraError::external(format!(
            "web plugin v2 {} output exceeded size limit",
            options.manifest.plugin_id
        )));
    }
    if let Some(parse_err) = stream_parse_error {
        return Err(InfraError::external(sanitize_plugin_error_text(
            &parse_err.to_string(),
            options.credentials,
        )));
    }
    if !command_output.status.success() {
        let stderr_text = String::from_utf8_lossy(&command_output.stderr);
        let sanitized_stderr = sanitize_plugin_error_text(&stderr_text, options.credentials);
        return Err(InfraError::external(format!(
            "web plugin v2 {} exited with status {}: {}",
            options.manifest.plugin_id, command_output.status, sanitized_stderr
        )));
    }

    resolve_and_validate_sessions(&mut output, options.manifest, options.work_dir)?;
    Ok(output)
}

async fn apply_and_forward_event(
    mut event: WebPluginV2Event,
    output: &mut WebPluginV2RunOutput,
    credentials: Option<&AccountCredentialSnapshot>,
    sink: Option<&WebPluginV2EventSink>,
) -> InfraResult<()> {
    match &mut event {
        WebPluginV2Event::Identity(identity) => {
            output.identity = Some(identity.clone());
        }
        WebPluginV2Event::CredentialsUpdated(creds) => {
            output.credentials_updated = Some(creds.clone());
        }
        WebPluginV2Event::NeedInteractive(need) => {
            if let Some(msg) = need.message.as_mut() {
                *msg = sanitize_plugin_error_text(msg, credentials);
            }
            output.need_interactive = Some(need.clone());
        }
        WebPluginV2Event::Progress(progress) => {
            if let Some(msg) = progress.message.as_mut() {
                *msg = sanitize_plugin_error_text(msg, credentials);
            }
            output.progress_events.push(progress.clone());
        }
        WebPluginV2Event::Result(result) => {
            if let Some(msg) = result.error_message.as_mut() {
                *msg = sanitize_plugin_error_text(msg, credentials);
            }
            for diag in &mut result.diagnostics {
                *diag = sanitize_plugin_error_text(diag, credentials);
            }
            output.result = Some(result.clone());
        }
    }
    if let Some(sink) = sink {
        sink(event).await?;
    }
    Ok(())
}

fn resolve_and_validate_sessions(
    output: &mut WebPluginV2RunOutput,
    manifest: &WebPluginManifest,
    work_dir: &Path,
) -> InfraResult<()> {
    let mut sessions = output
        .result
        .as_ref()
        .and_then(|result| result.sessions.clone());

    if sessions.is_none() {
        if let Some(rel_path) = output
            .result
            .as_ref()
            .and_then(|result| result.sessions_file.as_deref())
        {
            let file_path = safe_work_dir_file(work_dir, rel_path)?;
            let raw = std::fs::read_to_string(&file_path).map_err(InfraError::external)?;
            let parsed_value: Value = serde_json::from_str(&raw).map_err(InfraError::external)?;
            let extracted = if let Some(arr) = parsed_value.as_array() {
                Value::Array(arr.clone())
            } else if let Some(arr) = parsed_value.get("sessions").and_then(Value::as_array) {
                Value::Array(arr.clone())
            } else {
                return Err(InfraError::external(
                    "sessions_file must contain a JSON array or { sessions: [...] }",
                ));
            };
            sessions = Some(serde_json::from_value(extracted).map_err(InfraError::external)?);
        }
    }

    if let Some(mut list) = sessions {
        let mut upgraded = 0usize;
        for session in &mut list {
            upgraded += validate_normalized_session(session, manifest.adapter_manifest.as_ref())?;
        }
        output.legacy_cards_upgraded = upgraded;
        output.sessions = Some(list);
    }
    Ok(())
}

fn safe_work_dir_file(work_dir: &Path, raw_path: &str) -> InfraResult<PathBuf> {
    let trimmed = raw_path.trim();
    let candidate = Path::new(trimmed);
    if trimmed.is_empty()
        || candidate.is_absolute()
        || trimmed
            .split(['/', '\\'])
            .any(|component| component == "..")
    {
        return Err(InfraError::external(format!(
            "unsafe sessions_file path outside work_dir: {raw_path}"
        )));
    }
    let canonical_work_dir = std::fs::canonicalize(work_dir).map_err(InfraError::external)?;
    let joined = work_dir.join(candidate);
    let canonical_file = std::fs::canonicalize(&joined).map_err(InfraError::external)?;
    if !canonical_file.starts_with(&canonical_work_dir)
        || canonical_file == canonical_work_dir
        || !canonical_file.is_file()
    {
        return Err(InfraError::external(format!(
            "unsafe sessions_file path outside work_dir: {raw_path}"
        )));
    }
    Ok(canonical_file)
}

/// Resolves an **optional** Web Plugin SDK override.
///
/// Since #335 every web adapter package ships its own `web-plugin-sdk.cjs` and
/// resolves it relatively, reading `ASSETIWEAVE_WEB_PLUGIN_SDK` only as an
/// override. The host therefore never materializes SDK source — it merely
/// forwards a copy a developer (or the test harness) placed in `common/`.
fn resolve_sdk_path(common_runtime_dir: Option<&Path>) -> InfraResult<Option<PathBuf>> {
    let root = match common_runtime_dir {
        Some(dir) => ensure_common_runtime_scripts_at(dir)?,
        None => {
            match crate::backend::infrastructure::conversations::ensure_common_runtime_scripts() {
                Ok(root) => root,
                Err(_) => return Ok(None),
            }
        }
    };
    Ok(sdk_override_path(&root))
}

/// The `common/`-provided SDK override, if one exists.
///
/// A package that ships its own `web-plugin-sdk.cjs` must be the authority; the
/// host only forwards a file the user actually put there.
fn sdk_override_path(common_root: &Path) -> Option<PathBuf> {
    let sdk = common_root.join(WEB_PLUGIN_SDK_FILE_NAME);
    sdk.is_file().then_some(sdk)
}

fn map_host_process_error(manifest: &WebPluginManifest, error: HostProcessError) -> InfraError {
    match error {
        HostProcessError::Cancelled => InfraError::Cancelled(format!(
            "web plugin v2 {} was cancelled",
            manifest.plugin_id
        )),
        HostProcessError::Timeout { .. } => {
            InfraError::external(format!("web plugin v2 {} timed out", manifest.plugin_id))
        }
        HostProcessError::MissingProgram { program } => InfraError::external(format!(
            "web plugin v2 {} runtime program not found: {}",
            manifest.plugin_id,
            program.display()
        )),
        other => InfraError::external(format!(
            "web plugin v2 {} failed: {other}",
            manifest.plugin_id
        )),
    }
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
