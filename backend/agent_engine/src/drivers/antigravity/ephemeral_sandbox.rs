//! Atomic, removable disposable `GEMINI_HOME` sandbox for Antigravity probes and ephemeral turns.
//!
//! # Why this file exists (and how to remove it)
//!
//! Current Antigravity ACP builds do not advertise native `sessionCapabilities.delete`. Rather
//! than spoofing capability flags or patching JS conversation adapters, this single self-contained
//! module captures probe and one-shot sessions inside a throw-away `GEMINI_HOME` containing only
//! symlinks to existing credential/config files and empty local `brain/` and `conversations/`
//! directories. When the guard or session drops, the entire directory is deleted immediately.
//!
//! Once upstream Antigravity ships native `session/delete` / ephemeral sessions, remove this file,
//! delete its `mod ephemeral_sandbox;` declaration in `mod.rs`, and remove the three call sites in
//! `driver.rs`.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use agent_contracts::{
    DriverKind, EnsureThreadRequest, ForkThreadRequest, InterruptTurnRequest, ProviderCapabilities,
    ProviderError, ProviderEventStream, ProviderInstanceId, ProviderSession, ProviderSessionId,
    ProviderThreadBinding, ProviderThreadId, ProviderThreadSnapshot, RollbackThreadRequest,
    RuntimeRequestResponse, StartTurnRequest, SteerTurnRequest,
};
use async_trait::async_trait;

use super::{config::AntigravityAuthConfig, profile::AntigravityProfile};

static SANDBOX_SEQUENCE: AtomicU64 = AtomicU64::new(0);

const ROOT_CREDENTIAL_FILES: [&str; 3] = [
    "oauth_creds.json",
    "google_accounts.json",
    "jetski-standalone-oauth-token",
];

const ACP_CREDENTIAL_FILES: [&str; 3] =
    ["acp_token.json", "antigravity-oauth-token", "settings.json"];

fn io_error(action: &str, path: &Path, error: std::io::Error) -> ProviderError {
    ProviderError::RuntimeUnavailable {
        message: format!(
            "cannot {action} disposable Antigravity sandbox at {}: {error}",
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

fn link_existing_file(source: &Path, destination: &Path) -> Result<bool, ProviderError> {
    if !source.is_file() {
        return Ok(false);
    }
    symlink_file(source, destination).map_err(|error| io_error("symlink", destination, error))?;
    Ok(true)
}

fn write_private_settings(path: &Path, contents: &str) -> Result<(), ProviderError> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| io_error("write settings in", path, error))?;
    file.write_all(contents.as_bytes())
        .map_err(|error| io_error("flush settings in", path, error))?;
    Ok(())
}

/// RAII temporary `GEMINI_HOME` that traps Antigravity session writes and deletes them on `Drop`.
#[derive(Debug)]
pub struct DisposableAntigravitySandbox {
    root: PathBuf,
    acp_dir: PathBuf,
    runtime_temp: PathBuf,
}

impl DisposableAntigravitySandbox {
    /// Builds a disposable sandbox under `<cache_root>/disposable-profiles/antigravity-*`.
    pub fn prepare(
        real_profile: &AntigravityProfile,
        auth: &AntigravityAuthConfig,
    ) -> Result<Self, ProviderError> {
        Self::prepare_in(
            &crate::sandbox::app_cache_root().join("disposable-profiles"),
            real_profile,
            auth,
        )
    }

    /// Builds a disposable sandbox under an explicit parent directory (used by unit tests).
    pub fn prepare_in(
        base_dir: &Path,
        real_profile: &AntigravityProfile,
        auth: &AntigravityAuthConfig,
    ) -> Result<Self, ProviderError> {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let seq = SANDBOX_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let root = base_dir.join(format!("antigravity-{}-{seq}-{nanos}", std::process::id()));
        let acp_dir = root.join("antigravity-acp");
        let runtime_temp = root.join("runtime-tmp");

        create_private_dir(&root)?;
        let sandbox = Self {
            root,
            acp_dir,
            runtime_temp,
        };

        for rel in [
            "brain",
            "conversations",
            "antigravity-acp",
            "antigravity-acp/brain",
            "antigravity-acp/conversations",
            "runtime-tmp",
        ] {
            create_private_dir(&sandbox.root.join(rel))?;
        }

        for name in ROOT_CREDENTIAL_FILES {
            link_existing_file(
                &real_profile.gemini_home.join(name),
                &sandbox.root.join(name),
            )?;
        }

        let mut has_settings = false;
        for name in ACP_CREDENTIAL_FILES {
            let linked = link_existing_file(
                &real_profile.acp_directory.join(name),
                &sandbox.acp_dir.join(name),
            )?;
            if name == "settings.json" && linked {
                has_settings = true;
            }
        }
        if !has_settings {
            write_private_settings(
                &sandbox.acp_dir.join("settings.json"),
                &auth.profile_settings_json(),
            )?;
        }

        Ok(sandbox)
    }

    /// Returns the sandbox root handed to `agy acp` as `GEMINI_HOME` and `--gemini-dir`.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Projects this sandbox onto an [`AntigravityProfile`] for [`super::spawn::build_launch_plan`].
    pub fn profile(&self) -> AntigravityProfile {
        AntigravityProfile {
            gemini_home: self.root.clone(),
            acp_directory: self.acp_dir.clone(),
            token_path: self.acp_dir.join("acp_token.json"),
            cli_token_path: self.acp_dir.join("antigravity-oauth-token"),
            temp_directory: self.runtime_temp.clone(),
            settings_path: self.acp_dir.join("settings.json"),
        }
    }
}

impl Drop for DisposableAntigravitySandbox {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.root) {
            if error.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(
                    action = "antigravity.disposable_sandbox.cleanup_failed",
                    path = %self.root.display(),
                    error = %error,
                    "failed to remove disposable Antigravity sandbox"
                );
            }
        }
    }
}

/// Wrapper keeping a [`DisposableAntigravitySandbox`] alive until the inner session drops.
///
/// Field declaration order guarantees `inner` (transport, child process, and runtime lease) is
/// dropped before `_sandbox` deletes the directory tree.
pub struct SandboxedAntigravitySession {
    inner: Box<dyn ProviderSession>,
    _sandbox: DisposableAntigravitySandbox,
}

impl SandboxedAntigravitySession {
    pub fn new(inner: Box<dyn ProviderSession>, sandbox: DisposableAntigravitySandbox) -> Self {
        Self {
            inner,
            _sandbox: sandbox,
        }
    }
}

#[async_trait]
impl ProviderSession for SandboxedAntigravitySession {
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
