//! Codex App Server JSON-RPC transport over NDJSON stdio.

use std::{
    collections::HashMap,
    process::Stdio,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

use agent_contracts::ProviderError;
use serde_json::{json, Value};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::{mpsc, oneshot, Mutex},
};

/// Incoming frame that is not a response to one of our requests.
#[derive(Clone, Debug)]
pub enum CodexIncoming {
    /// Server-initiated notification (`method`, no `id`).
    Notification { method: String, params: Value },
    /// Server-initiated request that expects a response with the same `id`.
    ServerRequest {
        id: Value,
        method: String,
        params: Value,
    },
    /// Stdin/stdout closed or the process exited.
    Closed { message: String },
}

type PendingResponse = oneshot::Sender<Result<Value, ProviderError>>;

/// Bi-directional Codex App Server client.
pub struct CodexProtocol {
    outgoing: mpsc::UnboundedSender<Value>,
    incoming: Mutex<mpsc::UnboundedReceiver<CodexIncoming>>,
    pending: Arc<Mutex<HashMap<u64, PendingResponse>>>,
    next_id: AtomicU64,
    child: Option<Arc<Mutex<Child>>>,
}

async fn route_frame(
    frame: Value,
    pending: &Arc<Mutex<HashMap<u64, PendingResponse>>>,
    incoming: &mpsc::UnboundedSender<CodexIncoming>,
) {
    let method = frame
        .get("method")
        .and_then(Value::as_str)
        .map(str::to_string);
    let id = frame.get("id").cloned();
    match (method, id) {
        // Server-initiated request: method + id.
        (Some(method), Some(id)) => {
            let _ = incoming.send(CodexIncoming::ServerRequest {
                id,
                method,
                params: frame.get("params").cloned().unwrap_or(Value::Null),
            });
        }
        // Notification.
        (Some(method), None) => {
            let _ = incoming.send(CodexIncoming::Notification {
                method,
                params: frame.get("params").cloned().unwrap_or(Value::Null),
            });
        }
        // Response to one of our requests.
        (None, Some(id)) => {
            let Some(numeric_id) = id.as_u64() else {
                return;
            };
            let Some(sender) = pending.lock().await.remove(&numeric_id) else {
                return;
            };
            let outcome = if let Some(error) = frame.get("error") {
                Err(ProviderError::Protocol {
                    operation: "codex_request".to_string(),
                    message: error
                        .get("message")
                        .and_then(Value::as_str)
                        .unwrap_or("Codex returned a JSON-RPC error.")
                        .to_string(),
                    retryable: false,
                })
            } else {
                Ok(frame.get("result").cloned().unwrap_or(Value::Null))
            };
            let _ = sender.send(outcome);
        }
        (None, None) => {}
    }
}

impl CodexProtocol {
    fn from_parts<W>(
        writer: W,
        reader: impl AsyncRead + Unpin + Send + 'static,
        child: Option<Arc<Mutex<Child>>>,
    ) -> Self
    where
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (outgoing_tx, mut outgoing_rx) = mpsc::unbounded_channel::<Value>();
        let (incoming_tx, incoming_rx) = mpsc::unbounded_channel::<CodexIncoming>();
        let pending: Arc<Mutex<HashMap<u64, PendingResponse>>> =
            Arc::new(Mutex::new(HashMap::new()));

        tokio::spawn(async move {
            let mut writer = writer;
            while let Some(frame) = outgoing_rx.recv().await {
                let mut line = match serde_json::to_vec(&frame) {
                    Ok(line) => line,
                    Err(_) => continue,
                };
                line.push(b'\n');
                if writer.write_all(&line).await.is_err() || writer.flush().await.is_err() {
                    break;
                }
            }
            let _ = writer.shutdown().await;
        });

        let pending_for_reader = Arc::clone(&pending);
        let incoming_for_reader = incoming_tx.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(reader).lines();
            loop {
                match lines.next_line().await {
                    Ok(Some(line)) => {
                        if line.trim().is_empty() {
                            continue;
                        }
                        match serde_json::from_str::<Value>(&line) {
                            Ok(frame) => {
                                route_frame(frame, &pending_for_reader, &incoming_for_reader).await
                            }
                            Err(error) => {
                                let _ = incoming_for_reader.send(CodexIncoming::Notification {
                                    method: "$parse_error".to_string(),
                                    params: json!({ "message": error.to_string(), "line": line }),
                                });
                            }
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        let _ = incoming_for_reader.send(CodexIncoming::Closed {
                            message: error.to_string(),
                        });
                        break;
                    }
                }
            }
            let mut pending = pending_for_reader.lock().await;
            for (_, sender) in pending.drain() {
                let _ = sender.send(Err(ProviderError::SessionStopped {
                    message: "Codex App Server output closed.".to_string(),
                }));
            }
            let _ = incoming_for_reader.send(CodexIncoming::Closed {
                message: "Codex App Server output closed.".to_string(),
            });
        });

        Self {
            outgoing: outgoing_tx,
            incoming: Mutex::new(incoming_rx),
            pending,
            next_id: AtomicU64::new(1),
            child,
        }
    }

    /// Wraps an already-connected reader/writer pair (used by replay fixtures).
    pub fn from_io<R, W>(reader: R, writer: W) -> Self
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        Self::from_parts(writer, reader, None)
    }

    /// Spawns `<binary> app-server -c thread_unload_delay_secs=0 ...`.
    pub fn spawn(
        binary: &str,
        extra_args: &[String],
        env: &HashMap<String, String>,
        cwd: &str,
    ) -> Result<Self, ProviderError> {
        let mut command = Command::new(binary);
        command
            .arg("app-server")
            .arg("-c")
            .arg("thread_unload_delay_secs=0")
            .args(extra_args)
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        command.env_clear();
        command.envs(env);

        let mut child = command
            .spawn()
            .map_err(|error| ProviderError::RuntimeUnavailable {
                message: format!("Could not start Codex App Server ({binary}): {error}"),
            })?;
        let stdin = child.stdin.take().ok_or_else(|| ProviderError::Protocol {
            operation: "spawn".to_string(),
            message: "Codex App Server stdin unavailable.".to_string(),
            retryable: false,
        })?;
        let stdout = child.stdout.take().ok_or_else(|| ProviderError::Protocol {
            operation: "spawn".to_string(),
            message: "Codex App Server stdout unavailable.".to_string(),
            retryable: false,
        })?;
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    tracing::debug!(target: "agent_engine::codex", "{line}");
                }
            });
        }
        Ok(Self::from_parts(
            stdin,
            stdout,
            Some(Arc::new(Mutex::new(child))),
        ))
    }

    /// Sends a JSON-RPC request and waits for its response.
    pub async fn request(&self, method: &str, params: Value) -> Result<Value, ProviderError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        self.pending.lock().await.insert(id, sender);
        self.outgoing
            .send(json!({ "id": id, "method": method, "params": params }))
            .map_err(|_| ProviderError::SessionStopped {
                message: "Codex App Server is not running.".to_string(),
            })?;
        receiver.await.map_err(|_| ProviderError::SessionStopped {
            message: "Codex App Server closed before answering.".to_string(),
        })?
    }

    /// Sends a JSON-RPC notification (no response expected).
    pub fn notify(&self, method: &str, params: Value) -> Result<(), ProviderError> {
        self.outgoing
            .send(json!({ "method": method, "params": params }))
            .map_err(|_| ProviderError::SessionStopped {
                message: "Codex App Server is not running.".to_string(),
            })
    }

    /// Responds to a server-initiated request.
    pub fn respond(&self, id: &Value, result: Value) -> Result<(), ProviderError> {
        self.outgoing
            .send(json!({ "id": id, "result": result }))
            .map_err(|_| ProviderError::SessionStopped {
                message: "Codex App Server is not running.".to_string(),
            })
    }

    /// Responds to a server-initiated request with a JSON-RPC error.
    pub fn respond_error(&self, id: &Value, message: &str) -> Result<(), ProviderError> {
        self.outgoing
            .send(json!({ "id": id, "error": { "code": -32601, "message": message } }))
            .map_err(|_| ProviderError::SessionStopped {
                message: "Codex App Server is not running.".to_string(),
            })
    }

    /// Receives the next non-response frame.
    pub async fn next_incoming(&self) -> Option<CodexIncoming> {
        self.incoming.lock().await.recv().await
    }

    /// Waits until the owned child process has actually exited.
    ///
    /// Teardown must await this before reclaiming a scratch directory: a child that is still
    /// writing can recreate files after the directory is removed.
    pub async fn wait_for_exit(&self, timeout: std::time::Duration) -> bool {
        let Some(child) = self.child.as_ref() else {
            return true;
        };
        let mut child = child.lock().await;
        tokio::time::timeout(timeout, child.wait()).await.is_ok()
    }

    /// Terminates the child process, if this client owns one.
    pub async fn kill(&self) {
        if let Some(child) = self.child.as_ref() {
            let _ = child.lock().await.kill().await;
        }
    }
}

#[cfg(test)]
#[path = "protocol_tests.rs"]
mod tests;
