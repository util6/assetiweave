//! Claude Code stream-json NDJSON transport.

use std::{collections::HashMap, process::Stdio, sync::Arc};

use agent_contracts::ProviderError;
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::{mpsc, Mutex},
};

/// One incoming frame or a terminal transport notice.
#[derive(Clone, Debug)]
pub enum ClaudeIncoming {
    Frame(Value),
    Closed { message: String },
}

/// NDJSON client for a Claude Code process.
pub struct ClaudeProtocol {
    outgoing: mpsc::UnboundedSender<Value>,
    incoming: Mutex<mpsc::UnboundedReceiver<ClaudeIncoming>>,
    child: Option<Arc<Mutex<Child>>>,
}

impl ClaudeProtocol {
    fn from_parts<W>(writer: W, reader: impl AsyncRead + Unpin + Send + 'static) -> Self
    where
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (outgoing, mut outgoing_rx) = mpsc::unbounded_channel::<Value>();
        let (incoming, incoming_rx) = mpsc::unbounded_channel::<ClaudeIncoming>();

        tokio::spawn(async move {
            let mut writer = writer;
            while let Some(frame) = outgoing_rx.recv().await {
                let Ok(mut line) = serde_json::to_vec(&frame) else {
                    continue;
                };
                line.push(b'\n');
                if writer.write_all(&line).await.is_err() || writer.flush().await.is_err() {
                    break;
                }
            }
            let _ = writer.shutdown().await;
        });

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
                                let _ = incoming.send(ClaudeIncoming::Frame(frame));
                            }
                            Err(error) => {
                                let _ = incoming.send(ClaudeIncoming::Frame(serde_json::json!({
                                    "type": "provider_parse_error",
                                    "message": error.to_string(),
                                    "line": line,
                                })));
                            }
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        let _ = incoming.send(ClaudeIncoming::Closed {
                            message: error.to_string(),
                        });
                        break;
                    }
                }
            }
            let _ = incoming.send(ClaudeIncoming::Closed {
                message: "Claude Code output closed.".to_string(),
            });
        });

        Self {
            outgoing,
            incoming: Mutex::new(incoming_rx),
            child: None,
        }
    }

    /// Wraps an already-connected reader/writer pair (replay fixtures).
    pub fn from_io<R, W>(reader: R, writer: W) -> Self
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        Self::from_parts(writer, reader)
    }

    /// Spawns `claude <args>` with a fully controlled environment.
    pub fn spawn(
        binary: &str,
        args: &[String],
        env: &HashMap<String, String>,
        cwd: &str,
    ) -> Result<Self, ProviderError> {
        let mut command = Command::new(binary);
        command
            .args(args)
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
                message: format!("Could not start Claude Code ({binary}): {error}"),
            })?;
        let stdin = child.stdin.take().ok_or_else(|| ProviderError::Protocol {
            operation: "spawn".to_string(),
            message: "Claude Code stdin unavailable.".to_string(),
            retryable: false,
        })?;
        let stdout = child.stdout.take().ok_or_else(|| ProviderError::Protocol {
            operation: "spawn".to_string(),
            message: "Claude Code stdout unavailable.".to_string(),
            retryable: false,
        })?;
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    tracing::debug!(target: "agent_engine::claude", "{line}");
                }
            });
        }
        let mut protocol = Self::from_parts(stdin, stdout);
        protocol.child = Some(Arc::new(Mutex::new(child)));
        Ok(protocol)
    }

    /// Sends one JSON frame to stdin.
    pub fn send(&self, frame: Value) -> Result<(), ProviderError> {
        self.outgoing
            .send(frame)
            .map_err(|_| ProviderError::SessionStopped {
                message: "Claude Code is not running.".to_string(),
            })
    }

    /// Receives the next frame.
    pub async fn next_frame(&self) -> Option<ClaudeIncoming> {
        self.incoming.lock().await.recv().await
    }

    /// Waits until the owned child process has actually exited.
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
