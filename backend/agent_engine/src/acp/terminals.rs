//! Client-hosted terminals for ACP agents.
//!
//! ACP agents may ask the client to run a command and stream its output instead of embedding the
//! command in the agent process. The registry owns those child processes, bounded output buffers,
//! and exit statuses so the protocol handlers stay thin.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_client_protocol::schema::v1::{
    CreateTerminalRequest, TerminalExitStatus, TerminalId, TerminalOutputResponse,
};
use agent_contracts::ProviderError;
use tokio::io::{AsyncReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{watch, Mutex as AsyncMutex};
use tokio::task::AbortHandle;

const DEFAULT_OUTPUT_LIMIT: usize = 1024 * 1024;

struct TerminalEntry {
    pid: u32,
    abort: AbortHandle,
    output: Arc<Mutex<Vec<u8>>>,
    truncated: Arc<AtomicBool>,
    exit: watch::Receiver<Option<TerminalExitStatus>>,
}

/// Registry of terminals created by the connected agent.
#[derive(Clone)]
pub struct ClientTerminalRegistry {
    inner: Arc<AsyncMutex<HashMap<String, TerminalEntry>>>,
    workspace_root: PathBuf,
    base_env: BTreeMap<String, String>,
}

impl ClientTerminalRegistry {
    /// Creates a registry scoped to `workspace_root` with a fully rebuilt child environment.
    pub fn new(workspace_root: PathBuf, base_env: BTreeMap<String, String>) -> Self {
        Self {
            inner: Arc::new(AsyncMutex::new(HashMap::new())),
            workspace_root,
            base_env,
        }
    }

    /// Spawns a terminal command and returns its protocol terminal ID.
    pub async fn create(
        &self,
        request: &CreateTerminalRequest,
    ) -> Result<TerminalId, ProviderError> {
        let cwd = match request.cwd.as_deref() {
            Some(cwd) => self.validate_cwd(cwd)?,
            None => self.workspace_root.clone(),
        };
        let mut command = Command::new(&request.command);
        command
            .args(&request.args)
            .current_dir(cwd)
            .env_clear()
            .envs(&self.base_env)
            .envs(request.env.iter().map(|entry| (&entry.name, &entry.value)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|error| ProviderError::Other {
            message: format!("failed to start terminal command: {error}"),
            retryable: false,
        })?;
        let pid = child.id().ok_or_else(|| ProviderError::Other {
            message: "terminal command has no PID".to_string(),
            retryable: false,
        })?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let terminal_id = format!("term-{}", uuid::Uuid::new_v4());
        let output = Arc::new(Mutex::new(Vec::new()));
        let truncated = Arc::new(AtomicBool::new(false));
        let limit = request
            .output_byte_limit
            .map(|limit| limit as usize)
            .unwrap_or(DEFAULT_OUTPUT_LIMIT)
            .max(1);

        if let Some(stdout) = stdout {
            spawn_reader(stdout, Arc::clone(&output), Arc::clone(&truncated), limit);
        }
        if let Some(stderr) = stderr {
            spawn_reader(stderr, Arc::clone(&output), Arc::clone(&truncated), limit);
        }

        let (exit_tx, exit_rx) = watch::channel(None);
        let supervisor = tokio::spawn(async move {
            let status = child.wait().await;
            let exit = status.ok().map(|status| {
                TerminalExitStatus::new()
                    .exit_code(status.code().and_then(|code| u32::try_from(code).ok()))
            });
            let _ = exit_tx.send(exit);
        });

        self.inner.lock().await.insert(
            terminal_id.clone(),
            TerminalEntry {
                pid,
                abort: supervisor.abort_handle(),
                output,
                truncated,
                exit: exit_rx,
            },
        );
        Ok(TerminalId::new(terminal_id))
    }

    /// Returns current output and exit status.
    pub async fn output(
        &self,
        terminal_id: &TerminalId,
    ) -> Result<TerminalOutputResponse, ProviderError> {
        let entries = self.inner.lock().await;
        let entry =
            entries
                .get(terminal_id.0.as_ref())
                .ok_or_else(|| ProviderError::Validation {
                    message: format!("unknown terminal id '{terminal_id}'"),
                })?;
        let bytes = entry
            .output
            .lock()
            .map(|output| output.clone())
            .unwrap_or_default();
        let exit_status = entry.exit.borrow().clone();
        Ok(TerminalOutputResponse::new(
            String::from_utf8_lossy(&bytes).into_owned(),
            entry.truncated.load(Ordering::Acquire),
        )
        .exit_status(exit_status))
    }

    /// Waits for the command to exit, returning its status.
    pub async fn wait(
        &self,
        terminal_id: &TerminalId,
    ) -> Result<TerminalExitStatus, ProviderError> {
        let mut exit = {
            let entries = self.inner.lock().await;
            entries
                .get(terminal_id.0.as_ref())
                .ok_or_else(|| ProviderError::Validation {
                    message: format!("unknown terminal id '{terminal_id}'"),
                })?
                .exit
                .clone()
        };
        loop {
            if let Some(status) = exit.borrow().clone() {
                return Ok(status);
            }
            if exit.changed().await.is_err() {
                return Ok(TerminalExitStatus::new());
            }
        }
    }

    /// Kills the command without removing it.
    pub async fn kill(&self, terminal_id: &TerminalId) -> Result<(), ProviderError> {
        let entries = self.inner.lock().await;
        let entry =
            entries
                .get(terminal_id.0.as_ref())
                .ok_or_else(|| ProviderError::Validation {
                    message: format!("unknown terminal id '{terminal_id}'"),
                })?;
        kill_pid(entry.pid);
        entry.abort.abort();
        Ok(())
    }

    /// Kills the command and forgets the terminal.
    pub async fn release(&self, terminal_id: &TerminalId) -> Result<(), ProviderError> {
        let entry = {
            let mut entries = self.inner.lock().await;
            entries.remove(terminal_id.0.as_ref())
        };
        if let Some(entry) = entry {
            kill_pid(entry.pid);
            entry.abort.abort();
        }
        Ok(())
    }

    /// Terminates every hosted terminal (session shutdown).
    pub async fn shutdown(&self) {
        let entries: Vec<TerminalEntry> = {
            let mut entries = self.inner.lock().await;
            entries.drain().map(|(_, entry)| entry).collect()
        };
        for entry in entries {
            kill_pid(entry.pid);
            entry.abort.abort();
        }
    }

    /// Waits briefly for a terminal to exit, used by tests and graceful shutdown.
    pub async fn wait_with_timeout(
        &self,
        terminal_id: &TerminalId,
        timeout: Duration,
    ) -> Option<TerminalExitStatus> {
        tokio::time::timeout(timeout, self.wait(terminal_id))
            .await
            .ok()
            .and_then(Result::ok)
    }

    fn validate_cwd(&self, cwd: &Path) -> Result<PathBuf, ProviderError> {
        if !cwd.is_absolute() {
            return Err(ProviderError::Validation {
                message: format!("terminal cwd must be absolute: {}", cwd.display()),
            });
        }
        let canonical = crate::primitives::canonicalize_workspace(cwd)?;
        if !canonical.starts_with(&self.workspace_root) {
            return Err(ProviderError::Validation {
                message: format!(
                    "terminal cwd '{}' escapes workspace '{}'",
                    canonical.display(),
                    self.workspace_root.display()
                ),
            });
        }
        Ok(canonical)
    }
}

fn spawn_reader<R>(reader: R, output: Arc<Mutex<Vec<u8>>>, truncated: Arc<AtomicBool>, limit: usize)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut reader = BufReader::new(reader);
        let mut chunk = [0_u8; 4096];
        loop {
            match reader.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    let Ok(mut buffer) = output.lock() else {
                        break;
                    };
                    buffer.extend_from_slice(&chunk[..read]);
                    if buffer.len() > limit {
                        let overflow = buffer.len() - limit;
                        buffer.drain(0..overflow);
                        truncated.store(true, Ordering::Release);
                    }
                }
            }
        }
    });
}

fn kill_pid(pid: u32) {
    #[cfg(unix)]
    {
        let _ = unsafe { libc::kill(pid as i32, libc::SIGKILL) };
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
    }
}

#[cfg(test)]
#[path = "terminals_tests.rs"]
mod tests;
