//! Atomic, removable disposable `CODEBUDDY_CONFIG_DIR` sandbox for CodeBuddy probes and
//! ephemeral turns.
//!
//! # Why this file exists (and how to remove it)
//!
//! Current CodeBuddy ACP builds do not advertise native `sessionCapabilities.delete`. Rather than
//! spoofing capability flags or patching JS conversation adapters, this single self-contained
//! module redirects `CODEBUDDY_CONFIG_DIR` to a throw-away directory containing only symlinks to
//! the instance's own credential files (`auth.json`, `.credentials.json`) and an empty local
//! `projects/` directory. When the guard or session drops, the entire directory is wiped.
//!
//! Once upstream CodeBuddy ships native `session/delete` / ephemeral sessions, remove this file,
//! delete its `mod ephemeral_sandbox;` declaration in `mod.rs`, and remove the three call sites in
//! `mod.rs`.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use agent_contracts::{
    DriverKind, EnsureThreadRequest, ForkThreadRequest, InterruptTurnRequest, ProviderCapabilities,
    ProviderError, ProviderEventStream, ProviderInstanceConfig, ProviderInstanceId,
    ProviderSession, ProviderSessionId, ProviderThreadBinding, ProviderThreadId,
    ProviderThreadSnapshot, RollbackThreadRequest, RuntimeRequestResponse, StartTurnRequest,
    SteerTurnRequest,
};
use async_trait::async_trait;

use super::{
    env::{apply_codebuddy_environment, CONFIG_DIR_VAR},
    home::{resolve_codebuddy_home_layout, CodeBuddyHomeLayout, PRIVATE_ENTRY_NAMES},
};
use crate::drivers::generic_acp::driver::{DriverEnvironmentPolicy, GenericAcpDriver};
use crate::sandbox::SandboxLayout;

static SANDBOX_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn io_error(action: &str, path: &Path, error: std::io::Error) -> ProviderError {
    ProviderError::RuntimeUnavailable {
        message: format!(
            "cannot {action} disposable CodeBuddy sandbox at {}: {error}",
            path.display()
        ),
    }
}

fn create_private_dir(path: &Path) -> Result<(), ProviderError> {
    fs::create_dir_all(path).map_err(|error| io_error("create", path, error))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|error| io_error("chmod", path, error))?;
    }
    Ok(())
}

#[cfg(unix)]
fn symlink_file(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

#[cfg(windows)]
fn symlink_file(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}

/// RAII temporary `CODEBUDDY_CONFIG_DIR` that captures `projects/` writes and wipes them on `Drop`.
#[derive(Debug)]
pub struct DisposableCodeBuddySandbox {
    root: PathBuf,
}

impl DisposableCodeBuddySandbox {
    /// Builds a disposable sandbox under `<cache_root>/disposable-profiles/codebuddy-*`.
    pub fn prepare(real_layout: &CodeBuddyHomeLayout) -> Result<Self, ProviderError> {
        Self::prepare_in(
            &crate::sandbox::app_cache_root().join("disposable-profiles"),
            real_layout,
        )
    }

    /// Builds a disposable sandbox under an explicit parent directory (used by unit tests).
    pub fn prepare_in(
        base_dir: &Path,
        real_layout: &CodeBuddyHomeLayout,
    ) -> Result<Self, ProviderError> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let seq = SANDBOX_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let root = base_dir.join(format!("codebuddy-{}-{seq}-{nanos}", std::process::id()));

        create_private_dir(&root)?;
        let sandbox = Self { root };
        create_private_dir(&sandbox.root.join("projects"))?;

        // Link credentials strictly from the instance's own resolved config directory so managed
        // accounts never borrow credentials from the machine's native directory.
        let cred_source = real_layout.process_config_dir();
        for name in PRIVATE_ENTRY_NAMES {
            let source = cred_source.join(name);
            if source.is_file() {
                let target = sandbox.root.join(name);
                symlink_file(&source, &target)
                    .map_err(|error| io_error("symlink", &target, error))?;
            }
        }
        Ok(sandbox)
    }

    /// Directory passed to the child as `CODEBUDDY_CONFIG_DIR`.
    pub fn path(&self) -> &Path {
        &self.root
    }
}

impl Drop for DisposableCodeBuddySandbox {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.root) {
            if error.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(
                    action = "codebuddy.disposable_sandbox.cleanup_failed",
                    path = %self.root.display(),
                    error = %error,
                    "failed to remove disposable CodeBuddy sandbox"
                );
            }
        }
    }
}

struct DisposableCodeBuddyEnvironmentPolicy {
    host_home: PathBuf,
    sandbox_dir: PathBuf,
}

impl DriverEnvironmentPolicy for DisposableCodeBuddyEnvironmentPolicy {
    fn apply(&self, env: &mut BTreeMap<String, String>, config: &ProviderInstanceConfig) {
        let layout = resolve_codebuddy_home_layout(config, &self.host_home);
        apply_codebuddy_environment(env, config, &layout);
        env.insert(
            CONFIG_DIR_VAR.to_string(),
            self.sandbox_dir.to_string_lossy().into_owned(),
        );
    }
}

/// Builds a disposable-sandbox-scoped [`GenericAcpDriver`] without altering `GenericAcpDriver`.
pub(super) fn disposable_codebuddy_inner(
    app_data_root: &Path,
    host_home: &Path,
    sandbox_dir: &Path,
) -> GenericAcpDriver {
    GenericAcpDriver::new(app_data_root)
        .with_driver_kind(DriverKind::CodeBuddy)
        .with_sandbox_layout(SandboxLayout::AuthOverlay, None)
        .with_environment_policy(Arc::new(DisposableCodeBuddyEnvironmentPolicy {
            host_home: host_home.to_path_buf(),
            sandbox_dir: sandbox_dir.to_path_buf(),
        }))
}

/// Wrapper keeping a [`DisposableCodeBuddySandbox`] alive until the inner session drops.
///
/// Field declaration order guarantees `inner` drops before `_sandbox` deletes the directory tree.
pub struct SandboxedCodeBuddySession {
    inner: Box<dyn ProviderSession>,
    _sandbox: DisposableCodeBuddySandbox,
}

impl SandboxedCodeBuddySession {
    pub fn new(inner: Box<dyn ProviderSession>, sandbox: DisposableCodeBuddySandbox) -> Self {
        Self {
            inner,
            _sandbox: sandbox,
        }
    }
}

#[async_trait]
impl ProviderSession for SandboxedCodeBuddySession {
    fn instance_id(&self) -> &ProviderInstanceId {
        self.inner.instance_id()
    }

    fn driver_kind(&self) -> DriverKind {
        self.inner.driver_kind()
    }

    fn provider_session_id(&self) -> &ProviderSessionId {
        self.inner.provider_session_id()
    }

    fn capabilities(&self) -> &ProviderCapabilities {
        self.inner.capabilities()
    }

    fn subscribe_events(&self) -> ProviderEventStream {
        self.inner.subscribe_events()
    }

    async fn ensure_thread(
        &self,
        input: EnsureThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        self.inner.ensure_thread(input).await
    }

    async fn start_turn(&self, input: StartTurnRequest) -> Result<(), ProviderError> {
        self.inner.start_turn(input).await
    }

    async fn steer_turn(&self, input: SteerTurnRequest) -> Result<(), ProviderError> {
        self.inner.steer_turn(input).await
    }

    async fn interrupt_turn(&self, input: InterruptTurnRequest) -> Result<(), ProviderError> {
        self.inner.interrupt_turn(input).await
    }

    async fn respond_runtime_request(
        &self,
        input: RuntimeRequestResponse,
    ) -> Result<(), ProviderError> {
        self.inner.respond_runtime_request(input).await
    }

    async fn rollback_thread(
        &self,
        input: RollbackThreadRequest,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        self.inner.rollback_thread(input).await
    }

    async fn fork_thread(
        &self,
        input: ForkThreadRequest,
    ) -> Result<ProviderThreadBinding, ProviderError> {
        self.inner.fork_thread(input).await
    }

    async fn read_thread_snapshot(
        &self,
        provider_thread_id: &ProviderThreadId,
    ) -> Result<ProviderThreadSnapshot, ProviderError> {
        self.inner.read_thread_snapshot(provider_thread_id).await
    }

    async fn has_pending_background_work(
        &self,
        provider_thread_id: &ProviderThreadId,
    ) -> Result<bool, ProviderError> {
        self.inner
            .has_pending_background_work(provider_thread_id)
            .await
    }

    async fn delete_session(&self) -> Result<bool, ProviderError> {
        self.inner.delete_session().await
    }

    async fn wait_for_process_exit(&self, timeout: Duration) -> bool {
        self.inner.wait_for_process_exit(timeout).await
    }

    async fn close(&self) -> Result<(), ProviderError> {
        self.inner.close().await
    }
}

#[cfg(test)]
#[path = "ephemeral_sandbox_tests.rs"]
mod tests;
