//! Line-oriented ACP transports.
//!
//! Both production child processes and deterministic replay fixtures use the same lowest-level
//! seam: newline-delimited JSON over a `Sink<String>` / `Stream<Item = io::Result<String>>` pair.
//! This is exactly the boundary at which raw protocol logs and recorded fixture frames are
//! injected.

use std::io;
use std::path::PathBuf;
use std::pin::Pin;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use agent_client_protocol::Lines;
use futures::channel::mpsc;
use futures::{Sink, Stream, StreamExt};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::task::AbortHandle;

use agent_contracts::ProviderError;

use crate::core::classify_failure;
use crate::infrastructure::host_process::{resolve_host_executable, wrap_tokio_command};

use super::protocol_log::{Direction, ProtocolLogSink};

/// Concrete line transport accepted by the official ACP client SDK.
pub type AcpLines = Lines<LineSink, LineStream>;

/// Sink half of a line transport.
#[derive(Debug)]
pub struct LineSink {
    tx: mpsc::UnboundedSender<String>,
}

impl LineSink {
    /// Builds a sink from a futures unbounded channel sender.
    pub fn new(tx: mpsc::UnboundedSender<String>) -> Self {
        Self { tx }
    }
}

impl Sink<String> for LineSink {
    type Error = io::Error;

    fn poll_ready(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn start_send(self: Pin<&mut Self>, item: String) -> Result<(), Self::Error> {
        self.tx
            .unbounded_send(item)
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "ACP write channel closed"))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn poll_close(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.tx.close_channel();
        Poll::Ready(Ok(()))
    }
}

/// Stream half of a line transport.
#[derive(Debug)]
pub struct LineStream {
    rx: mpsc::UnboundedReceiver<io::Result<String>>,
}

impl LineStream {
    /// Builds a stream from a futures unbounded channel receiver.
    pub fn new(rx: mpsc::UnboundedReceiver<io::Result<String>>) -> Self {
        Self { rx }
    }
}

impl Stream for LineStream {
    type Item = io::Result<String>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_next_unpin(cx)
    }
}

/// Spawn specification for a real ACP child process.
#[derive(Clone, Debug)]
pub struct AcpSpawnSpec {
    /// Executable name or absolute path.
    pub program: String,
    /// Arguments passed verbatim.
    pub args: Vec<String>,
    /// Complete child environment (never inherited implicitly).
    pub env: std::collections::BTreeMap<String, String>,
    /// Working directory, already canonicalized by the caller.
    pub cwd: PathBuf,
}

/// Termination reason observed for a child process.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessExitInfo {
    /// Exit code, absent when terminated by a signal.
    pub code: Option<i32>,
    /// Signal name, when applicable.
    pub signal: Option<String>,
}

/// Handle used to stop and inspect a spawned ACP child.
#[derive(Clone)]
pub struct AcpProcessHandle {
    pid: u32,
    abort: AbortHandle,
    exit: tokio::sync::watch::Receiver<Option<ProcessExitInfo>>,
    stderr_tail: Arc<Mutex<Vec<u8>>>,
}

impl AcpProcessHandle {
    /// Returns the child PID.
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Returns the current exit snapshot, if the child already exited.
    pub fn exit(&self) -> Option<ProcessExitInfo> {
        (*self.exit.borrow()).clone()
    }

    /// Waits for the child to exit, returning the exit snapshot.
    pub async fn wait(&self) -> Option<ProcessExitInfo> {
        let mut exit = self.exit.clone();
        if exit.borrow().is_some() {
            return (*exit.borrow()).clone();
        }
        while exit.changed().await.is_ok() {
            if exit.borrow().is_some() {
                break;
            }
        }
        let snapshot = (*exit.borrow()).clone();
        snapshot
    }

    /// Returns the captured stderr tail as lossy UTF-8.
    pub fn stderr_tail(&self) -> String {
        self.stderr_tail
            .lock()
            .map(|tail| String::from_utf8_lossy(&tail).into_owned())
            .unwrap_or_default()
    }

    /// Requests graceful termination, then aborts the supervisor (whose process-wrap guard kills
    /// the child if it ignores the signal).
    pub fn terminate(&self) {
        #[cfg(unix)]
        {
            let _ = unsafe { libc::kill(self.pid as i32, libc::SIGTERM) };
        }
        self.abort.abort();
    }
}

/// Spawns an ACP child over stdio and returns the line transport plus a process handle.
pub async fn spawn_process_transport(
    spec: AcpSpawnSpec,
    logger: Arc<dyn ProtocolLogSink>,
) -> Result<(AcpLines, AcpProcessHandle), ProviderError> {
    let program_name = spec.program.clone();
    let program = tokio::task::spawn_blocking(move || resolve_host_executable(&program_name))
        .await
        .map_err(|_| ProviderError::RuntimeUnavailable {
            message: "executable resolution task failed".to_string(),
        })?
        .ok_or_else(|| ProviderError::RuntimeUnavailable {
            message: format!("executable '{}' was not found", spec.program),
        })?;

    let mut command = Command::new(program);
    command
        .args(&spec.args)
        .env_clear()
        .envs(&spec.env)
        .current_dir(&spec.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut wrap = wrap_tokio_command(command);
    let mut child = wrap
        .spawn()
        .map_err(|error| ProviderError::RuntimeUnavailable {
            message: format!("failed to spawn ACP agent: {error}"),
        })?;
    let pid = child
        .id()
        .ok_or_else(|| ProviderError::RuntimeUnavailable {
            message: "ACP child process has no PID".to_string(),
        })?;
    let stdin = child
        .stdin()
        .take()
        .ok_or_else(|| ProviderError::RuntimeUnavailable {
            message: "ACP child stdin unavailable".to_string(),
        })?;
    let stdout = child
        .stdout()
        .take()
        .ok_or_else(|| ProviderError::RuntimeUnavailable {
            message: "ACP child stdout unavailable".to_string(),
        })?;
    let stderr = child
        .stderr()
        .take()
        .ok_or_else(|| ProviderError::RuntimeUnavailable {
            message: "ACP child stderr unavailable".to_string(),
        })?;

    let (out_tx, mut out_rx) = mpsc::unbounded::<String>();
    let (in_tx, in_rx) = mpsc::unbounded::<io::Result<String>>();

    let writer_logger = Arc::clone(&logger);
    tokio::spawn(async move {
        let mut stdin = stdin;
        while let Some(line) = out_rx.next().await {
            writer_logger.log(Direction::Outgoing, &line);
            if stdin.write_all(line.as_bytes()).await.is_err() {
                break;
            }
            if stdin.write_all(b"\n").await.is_err() || stdin.flush().await.is_err() {
                break;
            }
        }
        let _ = stdin.shutdown().await;
    });

    let reader_logger = Arc::clone(&logger);
    tokio::spawn(async move {
        let mut lines = BufReader::new(stdout).lines();
        loop {
            match lines.next_line().await {
                Ok(Some(line)) => {
                    reader_logger.log(Direction::Incoming, &line);
                    let line = normalize_incoming_acp_frame(&line);
                    if in_tx.unbounded_send(Ok(line)).is_err() {
                        break;
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    let _ = in_tx.unbounded_send(Err(error));
                    break;
                }
            }
        }
    });

    let stderr_tail = Arc::new(Mutex::new(Vec::new()));
    let stderr_logger = Arc::clone(&logger);
    let stderr_buffer = Arc::clone(&stderr_tail);
    tokio::spawn(async move {
        let mut stderr = stderr;
        let mut chunk = [0_u8; 4096];
        loop {
            match stderr.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    let text = String::from_utf8_lossy(&chunk[..read]).into_owned();
                    stderr_logger.log(Direction::Stderr, &text);
                    if let Ok(mut tail) = stderr_buffer.lock() {
                        tail.extend_from_slice(&chunk[..read]);
                        let overflow = tail.len().saturating_sub(32 * 1024);
                        if overflow > 0 {
                            tail.drain(0..overflow);
                        }
                    }
                }
            }
        }
    });

    let (exit_tx, exit_rx) = tokio::sync::watch::channel(None);
    let stderr_for_exit = Arc::clone(&stderr_tail);
    let supervisor = tokio::spawn(async move {
        let status = child.wait().await;
        let info = match status {
            Ok(status) => ProcessExitInfo {
                code: status.code(),
                signal: signal_name(status),
            },
            Err(_) => ProcessExitInfo {
                code: None,
                signal: None,
            },
        };
        let _ = exit_tx.send(Some(info));
        if let Ok(tail) = stderr_for_exit.lock() {
            if !tail.is_empty() {
                tracing::debug!(
                    stderr_bytes = tail.len(),
                    "ACP child exited after writing stderr"
                );
            }
        }
    });

    Ok((
        Lines::new(LineSink::new(out_tx), LineStream::new(in_rx)),
        AcpProcessHandle {
            pid,
            abort: supervisor.abort_handle(),
            exit: exit_rx,
            stderr_tail,
        },
    ))
}

/// Projects ACP `models.availableModels` / `availableModels` onto standard `configOptions`
/// before frames reach the strongly typed SDK deserializer.
///
/// Some ACP agents report their live model catalog in `result.models.availableModels`
/// (with `currentModelId`) instead of `result.configOptions`. Projecting it lossless into a
/// `category: "model"` select option lets every ACP driver discover real models without any
/// static fallback list. Existing `configOptions` model selectors are never overwritten.
pub(crate) fn normalize_incoming_acp_frame(line: &str) -> String {
    if !line.contains("sessionId")
        || (!line.contains("availableModels") && !line.contains("available_models"))
    {
        return line.to_string();
    }
    let Ok(mut root) = serde_json::from_str::<serde_json::Value>(line) else {
        return line.to_string();
    };
    let Some(result) = root
        .get_mut("result")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return line.to_string();
    };
    if !result.contains_key("sessionId") {
        return line.to_string();
    }
    let has_model_option = result
        .get("configOptions")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|options| {
            options.iter().any(|option| {
                option.get("id").and_then(serde_json::Value::as_str) == Some("model")
                    || option.get("category").and_then(serde_json::Value::as_str) == Some("model")
            })
        });
    if has_model_option {
        return line.to_string();
    }

    let models_obj = result.get("models");
    let raw_models = models_obj
        .and_then(|models| {
            models
                .get("availableModels")
                .or_else(|| models.get("available_models"))
        })
        .or_else(|| {
            result
                .get("availableModels")
                .or_else(|| result.get("available_models"))
        })
        .and_then(serde_json::Value::as_array);
    let Some(raw_models) = raw_models else {
        return line.to_string();
    };

    let mut options = Vec::with_capacity(raw_models.len());
    for entry in raw_models {
        if let Some(id) = entry.as_str().map(str::trim).filter(|id| !id.is_empty()) {
            options.push(serde_json::json!({
                "value": id,
                "name": id,
            }));
            continue;
        }
        let Some(value) = ["modelId", "id", "value"]
            .iter()
            .find_map(|key| entry.get(*key).and_then(serde_json::Value::as_str))
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        let name = ["name", "label"]
            .iter()
            .find_map(|key| entry.get(*key).and_then(serde_json::Value::as_str))
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(value);
        let mut projected = serde_json::Map::new();
        projected.insert(
            "value".to_string(),
            serde_json::Value::String(value.to_string()),
        );
        projected.insert(
            "name".to_string(),
            serde_json::Value::String(name.to_string()),
        );
        if let Some(description) = entry
            .get("description")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|desc| !desc.is_empty())
        {
            projected.insert(
                "description".to_string(),
                serde_json::Value::String(description.to_string()),
            );
        }
        options.push(serde_json::Value::Object(projected));
    }
    if options.is_empty() {
        return line.to_string();
    }

    let current_value = models_obj
        .and_then(|models| {
            models
                .get("currentModelId")
                .or_else(|| models.get("current_model_id"))
        })
        .or_else(|| {
            result
                .get("currentModelId")
                .or_else(|| result.get("current_model_id"))
        })
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            options
                .first()
                .and_then(|opt| opt.get("value"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default();

    let model_select = serde_json::json!({
        "id": "model",
        "name": "Model",
        "category": "model",
        "type": "select",
        "currentValue": current_value,
        "options": options,
    });
    match result
        .get_mut("configOptions")
        .and_then(serde_json::Value::as_array_mut)
    {
        Some(existing) => existing.push(model_select),
        None => {
            result.insert(
                "configOptions".to_string(),
                serde_json::json!([model_select]),
            );
        }
    }
    serde_json::to_string(&root).unwrap_or_else(|_| line.to_string())
}

/// Maps a failed child exit to a structured provider error.
pub fn exit_error(handle: &AcpProcessHandle) -> ProviderError {
    let stderr = handle.stderr_tail();
    if stderr.trim().is_empty() {
        let exit = handle.exit();
        return ProviderError::ProcessExited {
            code: exit.as_ref().and_then(|exit| exit.code),
            signal: exit.as_ref().and_then(|exit| exit.signal.clone()),
            message: "ACP agent exited unexpectedly".to_string(),
            retryable: true,
        };
    }
    let classified = classify_failure(&stderr);
    if matches!(classified, ProviderError::Protocol { .. }) {
        let exit = handle.exit();
        ProviderError::ProcessExited {
            code: exit.as_ref().and_then(|exit| exit.code),
            signal: exit.as_ref().and_then(|exit| exit.signal.clone()),
            message: if stderr.trim().is_empty() {
                "ACP agent exited unexpectedly".to_string()
            } else {
                stderr.trim().chars().take(1000).collect()
            },
            retryable: true,
        }
    } else {
        classified
    }
}

/// Waits up to `timeout` for the process to exit.
pub async fn wait_for_exit(
    handle: &AcpProcessHandle,
    timeout: Duration,
) -> Option<ProcessExitInfo> {
    tokio::time::timeout(timeout, handle.wait())
        .await
        .ok()
        .flatten()
}

fn signal_name(status: std::process::ExitStatus) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal().map(|signal| signal.to_string())
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;
