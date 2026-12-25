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
    /// When `Some`, refreshed credential files that `agy` atomically replaced in the sandbox
    /// (turning the initial symlink into a real regular file) are synced back on teardown.
    /// Kept `None` for `NativePrimary` so the user's host `~/.gemini` is never mutated.
    sync_back_profile: Option<AntigravityProfile>,
}

fn has_credential_material(bytes: &[u8]) -> bool {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_slice::<serde_json::Value>(bytes)
    else {
        return false;
    };
    let non_empty = |value: Option<&serde_json::Value>| {
        value
            .and_then(serde_json::Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
    };
    if non_empty(map.get("refresh_token")) {
        return true;
    }
    map.get("token")
        .and_then(serde_json::Value::as_object)
        .is_some_and(|token| {
            non_empty(token.get("access_token")) || non_empty(token.get("refresh_token"))
        })
}

fn read_replaced_credential(sandbox_path: &Path) -> Option<Vec<u8>> {
    let metadata = fs::symlink_metadata(sandbox_path).ok()?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return None;
    }
    let bytes = fs::read(sandbox_path).ok()?;
    has_credential_material(&bytes).then_some(bytes)
}

fn write_private_credential_if_safe(target_path: &Path, bytes: &[u8]) -> Result<(), String> {
    if fs::symlink_metadata(target_path)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(format!(
            "refusing to overwrite symlinked credential file {}",
            target_path.display()
        ));
    }
    let parent = target_path
        .parent()
        .ok_or_else(|| format!("credential path has no parent: {}", target_path.display()))?;
    fs::create_dir_all(parent)
        .map_err(|error| format!("create parent {}: {error}", parent.display()))?;
    let stem = target_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "credential".to_string());
    let temp_path = parent.join(format!("{stem}.{}.tmp", uuid::Uuid::new_v4()));
    {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temp_path)
            .map_err(|error| format!("open temp {}: {error}", temp_path.display()))?;
        file.write_all(bytes)
            .map_err(|error| format!("write temp {}: {error}", temp_path.display()))?;
        file.sync_all()
            .map_err(|error| format!("flush temp {}: {error}", temp_path.display()))?;
    }
    if let Err(error) = fs::rename(&temp_path, target_path) {
        let _ = fs::remove_file(&temp_path);
        return Err(format!("publish {}: {error}", target_path.display()));
    }
    Ok(())
}

impl DisposableAntigravitySandbox {
    /// Builds a disposable sandbox under `<cache_root>/disposable-profiles/antigravity-*`.
    pub fn prepare(
        real_profile: &AntigravityProfile,
        auth: &AntigravityAuthConfig,
        persist_refreshed_tokens: bool,
    ) -> Result<Self, ProviderError> {
        Self::prepare_in(
            &crate::sandbox::app_cache_root().join("disposable-profiles"),
            real_profile,
            auth,
            persist_refreshed_tokens,
        )
    }

    /// Builds a disposable sandbox under an explicit parent directory (used by unit tests).
    pub fn prepare_in(
        base_dir: &Path,
        real_profile: &AntigravityProfile,
        auth: &AntigravityAuthConfig,
        persist_refreshed_tokens: bool,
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
            sync_back_profile: persist_refreshed_tokens.then(|| real_profile.clone()),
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

    /// Persists credential files that `agy` atomically replaced inside this sandbox back into
    /// the owning `AuthOverlay` profile. No-op for `NativePrimary` (`sync_back_profile == None`).
    pub fn sync_refreshed_credentials(&self) {
        let Some(target) = self.sync_back_profile.as_ref() else {
            return;
        };
        let target_standalone = target.gemini_home.join("jetski-standalone-oauth-token");
        let mut synced_cli_bytes: Option<Vec<u8>> = None;
        let mut standalone_replaced = false;

        for (sandbox_path, target_path, kind) in [
            (
                self.acp_dir.join("antigravity-oauth-token"),
                target.cli_token_path.as_path(),
                "cli",
            ),
            (
                self.acp_dir.join("acp_token.json"),
                target.token_path.as_path(),
                "acp",
            ),
            (
                self.root.join("jetski-standalone-oauth-token"),
                target_standalone.as_path(),
                "standalone",
            ),
        ] {
            let Some(bytes) = read_replaced_credential(&sandbox_path) else {
                continue;
            };
            match write_private_credential_if_safe(target_path, &bytes) {
                Ok(()) => {
                    if kind == "cli" {
                        synced_cli_bytes = Some(bytes);
                    } else if kind == "standalone" {
                        standalone_replaced = true;
                    }
                }
                Err(error) => {
                    tracing::warn!(
                        action = "antigravity.disposable_sandbox.credential_sync_failed",
                        path = %target_path.display(),
                        error = %error,
                        "failed to persist refreshed Antigravity credential back to overlay"
                    );
                }
            }
        }

        if let Some(cli_bytes) = synced_cli_bytes {
            if !standalone_replaced {
                if let Err(error) = write_private_credential_if_safe(&target_standalone, &cli_bytes)
                {
                    tracing::warn!(
                        action = "antigravity.disposable_sandbox.standalone_mirror_failed",
                        path = %target_standalone.display(),
                        error = %error,
                        "failed to mirror refreshed Antigravity CLI credential to standalone token"
                    );
                }
            }
        }
    }
}

impl Drop for DisposableAntigravitySandbox {
    fn drop(&mut self) {
        self.sync_refreshed_credentials();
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
