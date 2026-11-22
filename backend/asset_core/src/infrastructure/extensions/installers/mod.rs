use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};

use uuid::Uuid;

use crate::backend::domain::agents::{Distribution, MaterializedRuntime, Ownership};
use crate::backend::infrastructure::agent_market::error::LifecycleTaskPhase;

pub mod binary;
pub mod npx;

pub const MAX_BINARY_BYTES: u64 = 512 * 1024 * 1024;
pub const MAX_UNPACKED_BYTES: u64 = 1024 * 1024 * 1024;
pub const MAX_FILE_COUNT: usize = 20_000;

/// 安装/物化进度回调（当前进度, 总量）。
pub type ProgressSink = std::sync::Arc<dyn Fn(u64, Option<u64>) + Send + Sync>;

#[derive(Clone)]
pub struct InstallContext {
    pub staging_dir: PathBuf,
    pub installation_id: String,
    pub agent_version: String,
    pub cancellation: Option<std::sync::Arc<AtomicBool>>,
    pub timeout: Duration,
    pub phase_sink: Option<std::sync::Arc<dyn Fn(LifecycleTaskPhase) + Send + Sync>>,
    pub progress_sink: Option<ProgressSink>,
}

impl InstallContext {
    pub fn new(staging_dir: PathBuf, agent_version: impl Into<String>) -> Self {
        Self {
            staging_dir,
            installation_id: Uuid::new_v4().to_string(),
            agent_version: agent_version.into(),
            cancellation: None,
            timeout: Duration::from_secs(10 * 60),
            phase_sink: None,
            progress_sink: None,
        }
    }

    pub fn report_phase(&self, phase: LifecycleTaskPhase) {
        if let Some(sink) = self.phase_sink.as_ref() {
            sink(phase);
        }
    }

    pub fn report_progress(&self, current: u64, total: Option<u64>) {
        if let Some(sink) = self.progress_sink.as_ref() {
            sink(current, total);
        }
    }
}

pub trait Installer: Send + Sync {
    // Crate 内部私用抽象，调用方均在单运行时直接 await，无需额外手动脱糖为 boxed future。
    #[allow(async_fn_in_trait)]
    async fn materialize(
        &self,
        distribution: &Distribution,
        context: &InstallContext,
    ) -> Result<MaterializedRuntime, InstallError>;
}

#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum InstallError {
    #[error("{0}")]
    Unsupported(String),
    #[error("{0}")]
    RuntimeMissing(String),
    #[error("{0}")]
    Spawn(String),
    #[error("{0}")]
    Failed(String),
    #[error("installation was cancelled")]
    Cancelled,
    #[error("installation timed out")]
    Timeout,
    #[error("artifact integrity verification failed")]
    IntegrityMismatch,
    #[error("{0}")]
    ArchiveInvalid(String),
}

pub fn ensure_staging_root(path: &Path) -> Result<(), InstallError> {
    std::fs::create_dir_all(path).map_err(|error| InstallError::Failed(error.to_string()))
}

pub fn ensure_inside(root: &Path, candidate: &Path) -> Result<PathBuf, InstallError> {
    let root_path = root.to_path_buf();
    let root = root
        .canonicalize()
        .map_err(|error| InstallError::Failed(error.to_string()))?;
    let candidate = if candidate.exists() {
        candidate
            .canonicalize()
            .map_err(|error| InstallError::Failed(error.to_string()))?
    } else {
        let relative = candidate.strip_prefix(&root_path).map_err(|_| {
            InstallError::ArchiveInvalid("resolved path escapes staging root".to_string())
        })?;
        if relative
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
        {
            return Err(InstallError::ArchiveInvalid(
                "resolved path escapes staging root".to_string(),
            ));
        }
        root.join(relative)
    };
    if !candidate.starts_with(&root) {
        return Err(InstallError::ArchiveInvalid(
            "resolved path escapes staging root".to_string(),
        ));
    }
    Ok(candidate)
}

pub fn is_cancelled(context: &InstallContext) -> bool {
    context
        .cancellation
        .as_ref()
        .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::SeqCst))
}

pub fn extract_error_summary(stderr: &str) -> Option<String> {
    let lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    for line in lines.iter().rev() {
        if line.contains("ERR!")
            || line.contains("error:")
            || line.contains("Error:")
            || line.contains("404")
            || line.contains("ETIMEDOUT")
        {
            let truncated = if line.len() > 200 { &line[..200] } else { line };
            return Some(truncated.to_string());
        }
    }
    let last = lines.last().unwrap();
    let truncated = if last.len() > 200 { &last[..200] } else { last };
    Some(truncated.to_string())
}

pub async fn run_host_command(
    command: &mut std::process::Command,
    context: &InstallContext,
    stdout_cap: usize,
    stderr_cap: usize,
) -> Result<crate::backend::infrastructure::host_process::HostCommandOutput, InstallError> {
    let cancellation_token = if let Some(flag) = context.cancellation.as_ref() {
        let token = tokio_util::sync::CancellationToken::new();
        if flag.load(std::sync::atomic::Ordering::Acquire) {
            token.cancel();
        }
        Some(token)
    } else {
        None
    };
    let program = PathBuf::from(command.get_program());
    let args: Vec<String> = command
        .get_args()
        .map(|a| a.to_string_lossy().to_string())
        .collect();
    let env: Vec<(String, String)> = command
        .get_envs()
        .filter_map(|(k, v)| {
            v.map(|val| {
                (
                    k.to_string_lossy().to_string(),
                    val.to_string_lossy().to_string(),
                )
            })
        })
        .collect();
    let working_dir = command.get_current_dir().map(PathBuf::from);

    let spec = crate::backend::infrastructure::host_process::HostCommandSpec {
        program,
        args,
        env,
        working_dir,
        stdin: crate::backend::infrastructure::host_process::HostInput::Null,
        timeout: context.timeout,
        stdout_limit: stdout_cap,
        stderr_limit: stderr_cap,
    };

    crate::backend::infrastructure::host_process::run_host_command_async(
        spec,
        cancellation_token.as_ref(),
    )
    .await
    .map_err(|error| match error {
        crate::backend::infrastructure::host_process::HostProcessError::Cancelled => {
            InstallError::Cancelled
        }
        crate::backend::infrastructure::host_process::HostProcessError::Timeout { .. } => {
            InstallError::Timeout
        }
        crate::backend::infrastructure::host_process::HostProcessError::MissingProgram {
            program,
        } => InstallError::Spawn(format!("program not found: {}", program.display())),
        crate::backend::infrastructure::host_process::HostProcessError::Spawn(reason)
        | crate::backend::infrastructure::host_process::HostProcessError::Output(reason)
        | crate::backend::infrastructure::host_process::HostProcessError::Cleanup(reason) => {
            InstallError::Spawn(reason)
        }
        crate::backend::infrastructure::host_process::HostProcessError::OutputLimitExceeded {
            ..
        } => InstallError::Spawn("process output exceeded configured limit".to_string()),
    })
}

pub fn runtime_from_local(
    context: &InstallContext,
    program: PathBuf,
    args: Vec<String>,
    integrity: Option<serde_json::Value>,
) -> Result<MaterializedRuntime, InstallError> {
    if is_cancelled(context) {
        return Err(InstallError::Cancelled);
    }
    let program = ensure_inside(&context.staging_dir, &program)?;
    if !program.is_file() {
        return Err(InstallError::ArchiveInvalid(
            "resolved program is not a regular file".to_string(),
        ));
    }
    Ok(MaterializedRuntime {
        installation_id: context.installation_id.clone(),
        ownership: Ownership::Managed,
        install_dir: Some(context.staging_dir.clone()),
        resolved_program: program,
        args,
        env: Vec::new(),
        integrity,
        version: context.agent_version.clone(),
    })
}
