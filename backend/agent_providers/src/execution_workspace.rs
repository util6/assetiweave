//! Per-execution working directory policy for the production execution bridge.
//!
//! A provider session must never inherit the host process working directory. When
//! no explicit isolation dir is configured, each execution gets a uniquely named,
//! empty scratch dir under the managed cache anchor (`@cache/execution-scratch`).
//! The owner is responsible for calling [`ExecutionWorkspace::cleanup`]; the `Drop`
//! impl is only a best-effort safety net for paths that never reach it.

use std::path::{Path, PathBuf};

use agent_contracts::{AgentExecutionPortError, AgentExecutionResponse, PortablePath};

use crate::paths::PathAnchors;

/// Subdirectory under the host cache anchor that holds per-execution scratch dirs.
const SCRATCH_DIR_NAME: &str = "execution-scratch";

/// Working directory chosen for one execution plus, when this module created it,
/// the scratch dir it is responsible for removing.
pub(crate) struct ExecutionWorkspace {
    cwd: PathBuf,
    /// `Some` only when the bridge created the directory and owns its removal.
    scratch: Option<PathBuf>,
}

impl ExecutionWorkspace {
    /// Resolves the working directory for an execution.
    ///
    /// An explicit `isolated_dir` always wins and is used verbatim, so the user's
    /// intent is never overridden. Otherwise a fresh scratch dir is created under
    /// the managed cache anchor and the caller must clean it up when done.
    pub(crate) async fn resolve(
        anchors: &PathAnchors,
        isolated_dir: Option<&PortablePath>,
    ) -> Result<Self, AgentExecutionPortError> {
        if let Some(path) = anchors.expand_opt(isolated_dir) {
            return Ok(Self::explicit(path));
        }
        let root = anchors.cache.join(SCRATCH_DIR_NAME);
        Self::scratch(&root).await
    }

    /// Uses a caller-provided directory verbatim; never creates or deletes it.
    fn explicit(cwd: PathBuf) -> Self {
        Self { cwd, scratch: None }
    }

    /// Creates a uniquely named empty scratch dir under `root`.
    async fn scratch(root: &Path) -> Result<Self, AgentExecutionPortError> {
        let dir = root.join(format!("execution-{}", uuid::Uuid::new_v4()));
        tokio::fs::create_dir_all(&dir).await.map_err(|error| {
            scratch_error("failed to create execution scratch directory", &dir, error)
        })?;
        Ok(Self {
            cwd: dir.clone(),
            scratch: Some(dir),
        })
    }

    pub(crate) fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// Removes the scratch dir if this workspace owns one. A missing dir is treated
    /// as already clean; any other removal failure is surfaced to the caller.
    pub(crate) async fn cleanup(mut self) -> Result<(), AgentExecutionPortError> {
        let Some(dir) = self.scratch.take() else {
            return Ok(());
        };
        match tokio::fs::remove_dir_all(&dir).await {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(scratch_error(
                "failed to remove execution scratch directory",
                &dir,
                error,
            )),
        }
    }
}

impl Drop for ExecutionWorkspace {
    fn drop(&mut self) {
        let Some(dir) = self.scratch.take() else {
            return;
        };
        // Safety net for paths that never reach `cleanup` (panic, or a persistent
        // entry dropped without shutdown). Best-effort and non-blocking on the reactor.
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                if let Err(error) = tokio::fs::remove_dir_all(&dir).await {
                    tracing::warn!(%error, "failed to remove execution scratch directory");
                }
            });
        } else if let Err(error) = std::fs::remove_dir_all(&dir) {
            tracing::warn!(%error, "failed to remove execution scratch directory");
        }
    }
}

fn scratch_error(context: &str, dir: &Path, error: std::io::Error) -> AgentExecutionPortError {
    AgentExecutionPortError::ExecutionFailed {
        code: "execution_workspace_unavailable".to_string(),
        message: format!("{context} '{}': {error}", dir.display()),
        retryable: true,
    }
}

/// Combines an execution outcome with its scratch cleanup. The execution error takes
/// priority, but a cleanup failure on an otherwise successful run is surfaced rather
/// than masked so a leaked workspace is never reported as a clean success.
pub(crate) fn finish_with_cleanup(
    response: Result<AgentExecutionResponse, AgentExecutionPortError>,
    cleanup: Result<(), AgentExecutionPortError>,
) -> Result<AgentExecutionResponse, AgentExecutionPortError> {
    match (response, cleanup) {
        (Ok(response), Ok(())) => Ok(response),
        (Ok(_), Err(cleanup_error)) => Err(cleanup_error),
        (Err(error), Ok(())) => Err(error),
        (Err(error), Err(cleanup_error)) => {
            tracing::warn!(%cleanup_error, "execution scratch cleanup failed after an execution error");
            Err(error)
        }
    }
}
